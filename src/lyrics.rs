//! Song lyrics from LRCLIB (lrclib.net). Lookups only happen when the
//! listener has turned lyrics on, and send the title, artist, album and
//! length of the song playing; never account details or audio. Results are
//! kept on this computer so a song is looked up once.

use std::{
    fs::File,
    io::BufReader,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use reqwest::header::{ACCEPT, USER_AGENT};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{
    CancellationToken, Failure,
    account::{Http, data_dir, fold, write_private},
};

const API: &str = "https://lrclib.net/api/";
const AGENT: &str = concat!(
    "Tagcast-Lite/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/cyberdeliaAI/tagcast-lite)"
);
const MAX_RESPONSE: usize = 512 * 1024;
const MAX_LINES: usize = 2000;
const MAX_TEXT: usize = 50_000;
/// A song without lyrics is looked up again after a week.
const MISSING_FOR: u64 = 7 * 24 * 60 * 60;
/// Lengths may differ this much between iBroadcast and LRCLIB.
const LENGTH_SLACK: f64 = 2.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub start: f64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Lyrics {
    /// Lines with start times, sorted.
    Synced(Vec<Line>),
    Plain(Vec<String>),
    Instrumental,
    Missing,
}

impl Lyrics {
    pub fn synced(&self) -> bool {
        matches!(self, Self::Synced(_))
    }
}

/// The line playing at `position`: the last one that starts at or before it.
pub fn current_line(lines: &[Line], position: f64) -> Option<usize> {
    lines
        .partition_point(|line| line.start <= position)
        .checked_sub(1)
}

/// What a lookup sends to LRCLIB.
#[derive(Clone, Debug, PartialEq)]
pub struct Query {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// The length in seconds, or 0 when unknown.
    pub seconds: f64,
}

impl Query {
    /// The same song with edition notes and featured artists left out, and
    /// without the album, for when the exact lookup finds nothing.
    pub fn wider(&self) -> Self {
        Self {
            title: plain_title(&self.title),
            artist: primary_artist(&self.artist),
            album: String::new(),
            seconds: self.seconds,
        }
    }

    fn key(&self) -> String {
        let digest = Sha256::digest(format!(
            "{}\n{}\n{}\n{}",
            fold(&self.title),
            fold(&self.artist),
            fold(&self.album),
            self.seconds.round() as u64
        ));
        digest.iter().take(12).map(|b| format!("{b:02x}")).collect()
    }
}

/// A title without trailing bracketed notes or a " - …" part.
fn plain_title(title: &str) -> String {
    let mut rest = title.trim();
    loop {
        let open = match rest.chars().last() {
            Some(')') => '(',
            Some(']') => '[',
            _ => break,
        };
        match rest.rfind(open) {
            Some(at) if !rest[..at].trim().is_empty() => rest = rest[..at].trim_end(),
            _ => break,
        }
    }
    if let Some(dash) = rest.find(" - ")
        && !rest[..dash].trim().is_empty()
    {
        rest = &rest[..dash];
    }
    rest.trim().to_owned()
}

/// The first credited artist of "A feat. B" or "A, B & C".
fn primary_artist(artist: &str) -> String {
    let lower = artist.to_lowercase();
    let mut end = artist.len();
    for separator in [
        ",",
        ";",
        " & ",
        " / ",
        " x ",
        " feat. ",
        " feat ",
        " ft. ",
        " featuring ",
        " with ",
        " and ",
    ] {
        if let Some(at) = lower.find(separator)
            && at > 0
        {
            end = end.min(at);
        }
    }
    artist[..end].trim().to_owned()
}

/// Parses LRC text. Lines without a time are skipped; a line with several
/// times appears once for each.
pub fn parse_lrc(text: &str, duration: f64) -> Option<Vec<Line>> {
    let mut offset = 0.0;
    let mut lines = Vec::new();
    for raw in text.lines() {
        let raw = raw.trim();
        if let Some(value) = raw
            .strip_prefix("[offset:")
            .and_then(|rest| rest.strip_suffix(']'))
        {
            offset = value.trim().parse::<f64>().unwrap_or(0.0) / 1000.0;
            continue;
        }
        let mut rest = raw;
        let mut starts = Vec::new();
        while let Some(inside) = rest.strip_prefix('[') {
            let Some(end) = inside.find(']') else { break };
            let Some(start) = parse_time(&inside[..end]) else {
                break;
            };
            starts.push(start);
            rest = &inside[end + 1..];
        }
        if starts.is_empty() {
            continue;
        }
        let text = strip_word_times(rest).trim().to_owned();
        for start in starts {
            lines.push(Line {
                start: (start - offset).max(0.0),
                text: text.clone(),
            });
        }
    }
    let size: usize = lines.iter().map(|line| line.text.len()).sum();
    if lines.is_empty() || lines.len() > MAX_LINES || size > MAX_TEXT {
        return None;
    }
    lines.sort_by(|a, b| a.start.total_cmp(&b.start));
    if duration > 0.0
        && lines
            .iter()
            .any(|line| line.start > duration + LENGTH_SLACK)
    {
        return None;
    }
    Some(lines)
}

/// "mm:ss", "mm:ss.xx" or "mm:ss:xx" in seconds.
fn parse_time(stamp: &str) -> Option<f64> {
    let mut parts = stamp.split(':');
    let minutes = parts.next()?;
    let seconds = parts.next()?;
    let fraction = parts.next();
    if parts.next().is_some()
        || minutes.is_empty()
        || minutes.len() > 3
        || !minutes.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let seconds = match fraction {
        Some(fraction) => format!("{seconds}.{fraction}"),
        None => seconds.to_owned(),
    };
    let whole = seconds.split('.').next()?;
    if whole.len() != 2 || !seconds.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    let seconds: f64 = seconds.parse().ok()?;
    (seconds < 60.0).then(|| minutes.parse::<f64>().unwrap_or(0.0) * 60.0 + seconds)
}

/// Removes word times such as "<00:12.30>" from enhanced LRC.
fn strip_word_times(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        match rest[open..].find('>') {
            Some(close) if parse_time(&rest[open + 1..open + close]).is_some() => {
                rest = &rest[open + close + 1..];
            }
            _ => {
                out.push('<');
                rest = &rest[open + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Turns one LRCLIB record into lyrics.
fn from_record(record: &Value, duration: f64) -> Lyrics {
    if record["instrumental"].as_bool() == Some(true) {
        return Lyrics::Instrumental;
    }
    if let Some(lines) = record["syncedLyrics"]
        .as_str()
        .and_then(|text| parse_lrc(text, duration))
    {
        return Lyrics::Synced(lines);
    }
    match record["plainLyrics"].as_str() {
        Some(text) if !text.trim().is_empty() && text.len() <= MAX_TEXT => Lyrics::Plain(
            text.lines()
                .map(|line| line.trim().to_owned())
                .take(MAX_LINES)
                .collect(),
        ),
        _ => Lyrics::Missing,
    }
}

/// Whether an LRCLIB record is this song: the same title and artist, and
/// a length within a couple of seconds when both are known.
fn same_song(record: &Value, query: &Query) -> bool {
    let (Some(title), Some(artist)) = (record["trackName"].as_str(), record["artistName"].as_str())
    else {
        return false;
    };
    let titles = [name_key(title), name_key(&plain_title(title))];
    let wanted = [name_key(&query.title), name_key(&plain_title(&query.title))];
    let title_matches = titles.iter().any(|t| !t.is_empty() && wanted.contains(t));
    let (artist, wanted_artist) = (name_key(artist), name_key(&query.artist));
    let artist_matches = !wanted_artist.is_empty()
        && (artist.contains(&wanted_artist) || wanted_artist.contains(&artist));
    let length = record["duration"].as_f64().unwrap_or(0.0);
    let length_matches =
        query.seconds <= 0.0 || length <= 0.0 || (length - query.seconds).abs() <= LENGTH_SLACK;
    title_matches && artist_matches && length_matches
}

/// Letters and digits only, folded, so quotes and punctuation don't matter.
fn name_key(text: &str) -> String {
    fold(text).chars().filter(|c| c.is_alphanumeric()).collect()
}

fn read(
    http: &Http,
    stop: &CancellationToken,
    path: &str,
    params: &[(&str, String)],
) -> Result<Option<Value>, Failure> {
    let request = http
        .client
        .get(format!("{API}{path}"))
        .query(params)
        .header(USER_AGENT, AGENT)
        .header(ACCEPT, "application/json");
    let response = http.send(stop, request)?;
    let status = response.status().as_u16();
    if status == 404 {
        return Ok(None);
    }
    if status != 200 {
        return Err(Failure::Http(status));
    }
    let body = http.body(stop, response, MAX_RESPONSE, 15)?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|_| Failure::Invalid("LRCLIB sent something unexpected"))
}

/// Looks the song up: a search first, keeping records that are this song,
/// then the exact lookup with album and length.
pub fn fetch(http: &Http, stop: &CancellationToken, query: &Query) -> Result<Lyrics, Failure> {
    lookup(query, |path, params| read(http, stop, path, params))
}

fn lookup(
    query: &Query,
    mut read: impl FnMut(&str, &[(&str, String)]) -> Result<Option<Value>, Failure>,
) -> Result<Lyrics, Failure> {
    let search = [
        ("track_name", query.title.clone()),
        ("artist_name", query.artist.clone()),
    ];
    let (mut candidates, search_too_large): (Vec<Value>, bool) = match read("search", &search) {
        Ok(Some(Value::Array(hits))) => (
            hits.into_iter()
                .take(100)
                .filter(|hit| same_song(hit, query))
                .collect(),
            false,
        ),
        Ok(_) => (Vec::new(), false),
        Err(Failure::ResponseTooLarge) => (Vec::new(), true),
        Err(error) => return Err(error),
    };
    // Without a known length, only a single match can be trusted.
    if query.seconds <= 0.0 && candidates.len() > 1 {
        candidates.clear();
    }
    candidates.sort_by(|a, b| {
        let gap = |hit: &Value| (hit["duration"].as_f64().unwrap_or(0.0) - query.seconds).abs();
        let unsynced = |hit: &Value| hit["syncedLyrics"].as_str().is_none();
        gap(a)
            .total_cmp(&gap(b))
            .then(unsynced(a).cmp(&unsynced(b)))
    });
    for hit in &candidates {
        let lyrics = from_record(hit, query.seconds);
        if lyrics != Lyrics::Missing {
            return Ok(lyrics);
        }
    }
    let lyrics = if query.album.is_empty() || query.seconds <= 0.0 {
        Lyrics::Missing
    } else {
        let exact = [
            ("track_name", query.title.clone()),
            ("artist_name", query.artist.clone()),
            ("album_name", query.album.clone()),
            ("duration", (query.seconds.round() as u64).to_string()),
        ];
        match read("get", &exact)? {
            Some(record) if same_song(&record, query) => from_record(&record, query.seconds),
            _ => Lyrics::Missing,
        }
    };
    // A discarded search cannot establish a miss for the lyrics cache.
    if search_too_large && lyrics == Lyrics::Missing {
        return Err(Failure::ResponseTooLarge);
    }
    Ok(lyrics)
}

#[derive(Serialize, Deserialize)]
struct Cached {
    saved: u64,
    lyrics: Lyrics,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

fn cache_path(query: &Query) -> Option<PathBuf> {
    Some(
        data_dir()?
            .join("lyrics")
            .join(format!("{}.json", query.key())),
    )
}

/// Lyrics found earlier on this computer. A miss is forgotten after a week.
pub fn cached(query: &Query) -> Option<Lyrics> {
    let file = File::open(cache_path(query)?).ok()?;
    if file.metadata().ok()?.len() > MAX_RESPONSE as u64 {
        return None;
    }
    let cached: Cached = serde_json::from_reader(BufReader::new(file)).ok()?;
    (cached.lyrics != Lyrics::Missing || now().saturating_sub(cached.saved) < MISSING_FOR)
        .then_some(cached.lyrics)
}

pub fn store(query: &Query, lyrics: &Lyrics) {
    let Some(path) = cache_path(query) else {
        return;
    };
    if let Some(folder) = path.parent()
        && std::fs::create_dir_all(folder).is_err()
    {
        return;
    }
    let cached = Cached {
        saved: now(),
        lyrics: lyrics.clone(),
    };
    let _ = write_private(&path, |file| {
        serde_json::to_writer(file, &cached).map_err(std::io::Error::other)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lrc_lines_are_timed_sorted_and_shifted_by_the_offset() {
        let text = "[ar:Someone]\n[offset:500]\n[00:12.50]Second\n[00:02.00][00:20.00]Chorus\n\
                    Untimed\n[00:05:25]<00:05.25>Word <00:06.00>by word\n[00:30.00]";
        let lines = parse_lrc(text, 40.0).unwrap();
        let shown: Vec<_> = lines
            .iter()
            .map(|line| (line.start, line.text.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                (1.5, "Chorus"),
                (4.75, "Word by word"),
                (12.0, "Second"),
                (19.5, "Chorus"),
                (29.5, ""),
            ]
        );
        assert_eq!(current_line(&lines, 0.5), None);
        assert_eq!(current_line(&lines, 12.0), Some(2));
        assert_eq!(current_line(&lines, 100.0), Some(4));
        assert!(parse_lrc("[05:00.00]Too late", 60.0).is_none());
        assert!(parse_lrc("No times here", 60.0).is_none());
    }

    #[test]
    fn records_turn_into_synced_plain_or_instrumental_lyrics() {
        let synced = json!({"syncedLyrics": "[00:01.00]Hello", "plainLyrics": "Hello"});
        assert!(from_record(&synced, 100.0).synced());
        let plain = json!({"syncedLyrics": null, "plainLyrics": "One\nTwo"});
        assert_eq!(
            from_record(&plain, 100.0),
            Lyrics::Plain(vec!["One".into(), "Two".into()])
        );
        let instrumental = json!({"instrumental": true, "syncedLyrics": null});
        assert_eq!(from_record(&instrumental, 100.0), Lyrics::Instrumental);
        assert_eq!(from_record(&json!({}), 100.0), Lyrics::Missing);
    }

    #[test]
    fn oversized_search_uses_the_bounded_exact_lookup() {
        let query = Query {
            title: "Example song".into(),
            artist: "Example artist".into(),
            album: "Example album".into(),
            seconds: 123.4,
        };
        let mut requests = Vec::new();
        let lyrics = lookup(&query, |path, params| {
            requests.push(path.to_owned());
            match path {
                "search" => Err(Failure::ResponseTooLarge),
                "get" => {
                    assert_eq!(
                        params,
                        [
                            ("track_name", query.title.clone()),
                            ("artist_name", query.artist.clone()),
                            ("album_name", query.album.clone()),
                            ("duration", "123".into()),
                        ],
                    );
                    Ok(Some(json!({
                        "trackName": query.title,
                        "artistName": query.artist,
                        "duration": query.seconds,
                        "syncedLyrics": "[00:01.00]Test line",
                    })))
                }
                _ => panic!("Unexpected LRCLIB path: {path}"),
            }
        });
        assert_eq!(requests, ["search", "get"]);
        assert!(lyrics.unwrap().synced());
    }

    #[test]
    fn oversized_search_without_exact_lyrics_remains_an_error() {
        let mut query = Query {
            title: "Example song".into(),
            artist: "Example artist".into(),
            album: "Example album".into(),
            seconds: 123.0,
        };
        assert_eq!(
            lookup(&query, |path, _| match path {
                "search" => Err(Failure::ResponseTooLarge),
                "get" => Ok(None),
                _ => panic!("Unexpected LRCLIB path: {path}"),
            }),
            Err(Failure::ResponseTooLarge),
        );
        query.album.clear();
        assert_eq!(
            lookup(&query, |path, _| {
                assert_eq!(path, "search");
                Err(Failure::ResponseTooLarge)
            }),
            Err(Failure::ResponseTooLarge),
        );
    }

    #[test]
    fn matches_need_the_same_song_and_length() {
        let query = Query {
            title: "Heroes (2017 Remaster)".into(),
            artist: "David Bowie".into(),
            album: "Heroes".into(),
            seconds: 371.0,
        };
        let hit = |title: &str, artist: &str, duration: f64| json!({"trackName": title, "artistName": artist, "duration": duration});
        assert!(same_song(&hit("Heroes", "David Bowie", 372.0), &query));
        assert!(same_song(
            &hit("\"Heroes\" (\"Heroes\")", "David Bowie", 371.0),
            &query
        ));
        assert!(!same_song(&hit("Heroes", "David Bowie", 380.0), &query));
        assert!(!same_song(&hit("Helden", "David Bowie", 371.0), &query));
        let wider = Query {
            artist: "Bowie feat. Someone".into(),
            ..query
        }
        .wider();
        assert_eq!(wider.title, "Heroes");
        assert_eq!(wider.artist, "Bowie");
        assert!(wider.album.is_empty());
    }
}
