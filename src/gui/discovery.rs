//! Read-only discovery and background information requested from a detail page.
use std::{
    fs::{self, File},
    io::{Read, Write},
    sync::{Mutex, mpsc},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use eframe::egui::{self, Ui};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tagcast_player::{
    CancellationToken,
    account::{Http, data_dir, fold, write_private},
};

use super::{
    Action,
    artwork::Artwork,
    catalog::{ArtistRole, Catalog},
    theme::{self, Size, regular, strong},
    views::artist::suggestions,
};

type Lookup<T> = Result<T, &'static str>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Subject {
    Artist(String),
    Album(String, String),
}

impl Subject {
    fn title(&self) -> &str {
        match self {
            Self::Artist(name) | Self::Album(_, name) => name,
        }
    }
}

fn key_path() -> Lookup<std::path::PathBuf> {
    Ok(data_dir()
        .ok_or("Could not locate app data")?
        .join("lastfm-key"))
}

fn validate_key(value: &str) -> Lookup<&str> {
    let key = value.trim();
    if key.len() == 32 && key.bytes().all(|c| c.is_ascii_hexdigit()) {
        Ok(key)
    } else {
        Err("Enter the 32-character Last.fm API key")
    }
}

fn read_key(path: &std::path::Path) -> Lookup<String> {
    let mut value = String::new();
    File::open(path)
        .and_then(|f| f.take(65).read_to_string(&mut value))
        .map_err(|_| "Add a Last.fm API key in Settings → Discovery.")?;
    validate_key(&value).map(str::to_owned)
}

pub(super) fn has_key() -> bool {
    key_path().and_then(|path| read_key(&path)).is_ok()
}

pub(super) fn save_key(value: &str) -> Lookup<()> {
    let path = key_path()?;
    if value.is_empty() {
        return match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err("Could not remove the Last.fm key"),
        };
    }
    let key = validate_key(value)?;
    write_private(&path, |f| f.write_all(key.as_bytes()))
        .map_err(|_| "Could not save the Last.fm key")
}

const BUSY: &str = "The music data service is busy. Try again later.";
struct ProviderPacing {
    next: Mutex<Option<Instant>>,
    interval: Duration,
}
impl ProviderPacing {
    const fn new(seconds: u64) -> Self {
        Self {
            next: Mutex::new(None),
            interval: Duration::from_secs(seconds),
        }
    }

    fn wait(&self, http: &Http, stop: &CancellationToken) -> Lookup<()> {
        let delay = {
            let mut next = self.next.lock().map_err(|_| BUSY)?;
            let now = Instant::now();
            let start = next.unwrap_or(now).max(now);
            let delay = start.duration_since(now);
            if delay > self.interval {
                return Err(BUSY);
            }
            *next = Some(start + self.interval);
            delay
        };
        http.run(stop, async {
            tokio::time::sleep(delay).await;
            Ok(())
        })
        .map_err(|_| "Lookup cancelled")
    }

    fn back_off(&self, seconds: u64) {
        if let Ok(mut next) = self.next.lock() {
            let until = Instant::now() + Duration::from_secs(seconds.clamp(1, 86400));
            *next = Some(next.unwrap_or(until).max(until));
        }
    }
}

static LASTFM_PACING: ProviderPacing = ProviderPacing::new(1);
static AUDIODB_PACING: ProviderPacing = ProviderPacing::new(2);

fn read_json(
    http: &Http,
    stop: &CancellationToken,
    url: &str,
    params: &[(&str, &str)],
    pacing: &ProviderPacing,
) -> Lookup<(u16, Value)> {
    pacing.wait(http, stop)?;
    let request = http
        .client
        .get(url)
        .query(params)
        .timeout(Duration::from_secs(12));
    let response = http
        .send(stop, request)
        .map_err(|_| "Could not reach the music data service")?;
    let status = response.status().as_u16();
    if status == 429 || status == 503 {
        let retry = response
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok()?.parse().ok())
            .unwrap_or(60);
        pacing.back_off(retry);
        return Err(BUSY);
    }
    let bytes = http
        .body(stop, response, 1024 * 1024, 12)
        .map_err(|_| "Could not read the music data response")?;
    Ok((
        status,
        serde_json::from_slice(&bytes)
            .map_err(|_| "The music data service returned an unreadable response")?,
    ))
}

fn lastfm_names(data: &Value, status: u16, artist: &str) -> Lookup<Vec<String>> {
    let error = data["error"]
        .as_i64()
        .or_else(|| data["error"].as_str()?.parse().ok());
    match error {
        Some(33) => return Err("Last.fm requires Pro on the account that owns this API key."),
        Some(10 | 26) => return Err("Last.fm refused this API key. Check Settings → Discovery."),
        Some(29) => return Err("Last.fm is busy. Try again later."),
        Some(6) => return Err("Last.fm could not identify this artist."),
        Some(_) => return Err("Last.fm could not complete this lookup."),
        None => (),
    }
    if status != 200 {
        return Err("Last.fm refused the request. Check Settings → Discovery.");
    }
    let result = &data["similarartists"];
    if result["@attr"]["artist"]
        .as_str()
        .is_none_or(|a| fold(a.trim()) != fold(artist.trim()))
    {
        return Err("Last.fm could not identify this artist exactly.");
    }
    let mut names = Vec::new();
    for row in result["artist"]
        .as_array()
        .ok_or("Last.fm returned an unexpected artist list")?
        .iter()
        .take(100)
    {
        let Some(name) = row["name"]
            .as_str()
            .map(str::trim)
            .filter(|n| !n.is_empty() && n.len() <= 512)
        else {
            continue;
        };
        let score = row["match"]
            .as_f64()
            .or_else(|| row["match"].as_str()?.parse::<f64>().ok());
        if let Some(score) = score.filter(|s| *s > 0.0 && *s <= 1.0) {
            names.push((score, name));
        }
    }
    names.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut seen = std::collections::HashSet::from([fold(artist.trim())]);
    Ok(names
        .into_iter()
        .filter(|(_, name)| seen.insert(fold(name)))
        .map(|(_, name)| name.to_owned())
        .collect())
}

fn similar(stop: &CancellationToken, artist: &str) -> Lookup<Vec<String>> {
    let key = read_key(&key_path()?)?;
    let http = Http::new().map_err(|_| "Could not start Last.fm lookup")?;
    let (status, data) = read_json(
        &http,
        stop,
        "https://ws.audioscrobbler.com/2.0/",
        &[
            ("method", "artist.getSimilar"),
            ("artist", artist),
            ("autocorrect", "0"),
            ("limit", "100"),
            ("format", "json"),
            ("api_key", key.as_str()),
        ],
        &LASTFM_PACING,
    )?;
    if data["error"] == 29 || data["error"] == "29" {
        LASTFM_PACING.back_off(60);
    }
    lastfm_names(&data, status, artist)
}

#[derive(Clone, Serialize, Deserialize)]
struct Note {
    text: String,
    id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    matched_title: Option<String>,
}

/// Strip only a final remaster label. Live, remix and other edition names
/// describe a different recording or release and stay part of the title.
fn without_remaster(title: &str) -> Option<&str> {
    let title = title.trim_end();
    let (base, label) = title
        .strip_suffix(')')
        .and_then(|title| title.rsplit_once('('))
        .or_else(|| {
            title
                .strip_suffix(']')
                .and_then(|title| title.rsplit_once('['))
        })
        .or_else(|| {
            [" - ", " – ", " — "]
                .iter()
                .filter_map(|separator| title.rsplit_once(separator))
                .max_by_key(|(base, _)| base.len())
        })?;
    let base = base.trim_end();
    let mut remaster = false;
    for word in label
        .split(|c: char| c.is_whitespace() || c == ',' || c == '-')
        .filter(|word| !word.is_empty())
    {
        match word.to_ascii_lowercase().as_str() {
            "remaster" | "remastered" => remaster = true,
            "digitally" | "digital" | "edition" | "version" => {}
            year if year.len() == 4 && year.bytes().all(|byte| byte.is_ascii_digit()) => {}
            _ => return None,
        }
    }
    (remaster && !base.is_empty()).then_some(base)
}

fn remaster_fallback(subject: &Subject) -> Option<Subject> {
    let Subject::Album(artist, title) = subject else {
        return None;
    };
    Some(Subject::Album(
        artist.clone(),
        without_remaster(title)?.to_owned(),
    ))
}

fn lookup_note(
    subject: &Subject,
    fallback: Option<&Subject>,
    mut query: impl FnMut(&Subject) -> Lookup<Option<Note>>,
) -> Lookup<Option<Note>> {
    match (query(subject)?, fallback) {
        (None, Some(fallback)) => {
            let Some(mut note) = query(fallback)? else {
                return Ok(None);
            };
            note.matched_title = Some(fallback.title().to_owned());
            Ok(Some(note))
        }
        (note, _) => Ok(note),
    }
}

fn note_from(data: &Value, subject: &Subject) -> Lookup<Option<Note>> {
    let (list, artist, title, field, id_field) = match subject {
        Subject::Artist(artist) => ("artists", artist, None, "strBiography", "idArtist"),
        Subject::Album(artist, title) => {
            ("album", artist, Some(title), "strDescription", "idAlbum")
        }
    };
    let rows = data.get(list).ok_or("Unexpected TheAudioDB response")?;
    if rows.is_null() {
        return Ok(None);
    }
    let same = |value: &Value, name: &str| {
        value
            .as_str()
            .is_some_and(|s| fold(s.trim()) == fold(name.trim()))
    };
    let mut matches = rows
        .as_array()
        .ok_or("Unexpected TheAudioDB response")?
        .iter()
        .filter(|row| {
            same(&row["strArtist"], artist) && title.is_none_or(|t| same(&row["strAlbum"], t))
        });
    let Some(row) = matches.next() else {
        return Ok(None);
    };
    if matches.next().is_some() {
        return Err("TheAudioDB found more than one exact match.");
    }
    let english = format!("{field}EN");
    let Some(text) = [english.as_str(), field]
        .iter()
        .filter_map(|&f| row[f].as_str())
        .map(str::trim)
        .find(|s| !s.is_empty())
    else {
        return Ok(None);
    };
    let id = row[id_field]
        .as_str()
        .and_then(|i| i.parse::<u64>().ok())
        .or_else(|| row[id_field].as_u64())
        .ok_or("Missing TheAudioDB source ID")?;
    Ok(Some(Note {
        text: text.chars().take(32_000).collect(),
        id,
        matched_title: None,
    }))
}

#[derive(Serialize, Deserialize)]
struct Entry {
    subject: Subject,
    time: u64,
    note: Option<Note>,
    #[serde(default)]
    remaster_checked: bool,
}

impl Entry {
    fn is_fresh(&self, now: u64, has_fallback: bool) -> bool {
        if self.note.is_none() && has_fallback && !self.remaster_checked {
            // An earlier version cached the miss after the first query alone.
            return false;
        }
        let ttl = if self.note.is_some() {
            30 * 86400
        } else {
            86400
        };
        self.time <= now && now - self.time < ttl
    }
}

static CACHE_LOCK: Mutex<()> = Mutex::new(());
fn cached_notes(path: &std::path::Path) -> Vec<Entry> {
    File::open(path)
        .ok()
        .filter(|f| f.metadata().is_ok_and(|m| m.len() <= 10_000_000))
        .and_then(|f| serde_json::from_reader(f).ok())
        .unwrap_or_default()
}

fn background(stop: &CancellationToken, subject: &Subject) -> Lookup<Option<Note>> {
    let path = data_dir().map(|p| p.join("theaudiodb-text.json"));
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let fallback = remaster_fallback(subject);
    if let Some(path) = &path
        && let Some(entry) = cached_notes(path)
            .into_iter()
            .find(|e| &e.subject == subject && e.is_fresh(now, fallback.is_some()))
    {
        return Ok(entry.note);
    }
    let http = Http::new().map_err(|_| "Could not start TheAudioDB lookup")?;
    let note = lookup_note(subject, fallback.as_ref(), |query| {
        if stop.is_cancelled() {
            return Err("Lookup cancelled");
        }
        let (url, params) = match query {
            Subject::Artist(a) => (
                "https://www.theaudiodb.com/api/v1/json/123/search.php",
                vec![("s", a.as_str())],
            ),
            Subject::Album(a, t) => (
                "https://www.theaudiodb.com/api/v1/json/123/searchalbum.php",
                vec![("s", a.as_str()), ("a", t.as_str())],
            ),
        };
        let (status, data) = read_json(&http, stop, url, &params, &AUDIODB_PACING)?;
        if status != 200 {
            return Err("TheAudioDB could not complete this lookup.");
        }
        note_from(&data, query)
    })?;
    if let Some(path) = path
        && let Ok(_lock) = CACHE_LOCK.lock()
        && !stop.is_cancelled()
    {
        let mut entries = cached_notes(&path);
        entries.retain(|e| &e.subject != subject);
        entries.push(Entry {
            subject: subject.clone(),
            time: now,
            note: note.clone(),
            remaster_checked: fallback.is_some(),
        });
        let excess = entries.len().saturating_sub(64);
        entries.drain(..excess);
        let _ = write_private(&path, |f| {
            serde_json::to_writer(f, &entries).map_err(std::io::Error::other)
        });
    }
    Ok(note)
}

struct Job<T> {
    cancel: CancellationToken,
    result: mpsc::Receiver<Lookup<T>>,
}
impl<T: Send + 'static> Job<T> {
    fn start(
        ctx: &egui::Context,
        work: impl FnOnce(&CancellationToken) -> Lookup<T> + Send + 'static,
    ) -> Self {
        let cancel = CancellationToken::new();
        let (send, result) = mpsc::channel();
        let stop = cancel.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = send.send(work(&stop));
            ctx.request_repaint();
        });
        Self { cancel, result }
    }
    fn poll(&self) -> Option<Lookup<T>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("The lookup stopped. Try again.")),
            Err(mpsc::TryRecvError::Empty) => None,
        }
    }
}
impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

#[derive(Default)]
pub(super) struct Panel {
    artist: Option<(ArtistRole, String)>,
    local: Vec<(usize, String)>,
    remote: Option<Lookup<Vec<(usize, String)>>>,
    lastfm_available: bool,
    use_lastfm: bool,
    similar_job: Option<Job<Vec<String>>>,
    subject: Option<Subject>,
    note: Option<Lookup<Option<Note>>>,
    note_job: Option<Job<Option<Note>>>,
}
/// Keep the entire section scrollable on short windows, including its heading and attribution.
fn profile_section(
    ui: &mut Ui,
    salt: impl egui::AsIdSalt,
    title: &str,
    body: impl FnOnce(&mut Ui),
) {
    let colors = theme::colors(ui.ctx());
    egui::ScrollArea::vertical()
        .id_salt(salt)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            egui::Frame::new()
                .fill(colors.surface)
                .stroke(egui::Stroke::new(1.0, colors.line))
                .inner_margin(16)
                .corner_radius(10)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        egui::RichText::new(title)
                            .font(strong(Size::LEAD))
                            .color(colors.text),
                    );
                    ui.add_space(6.0);
                    body(ui);
                });
        });
}

impl Panel {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn leave(&mut self) {
        if self.similar_job.take().is_some() {
            self.use_lastfm = false;
        }
        self.note_job = None;
    }

    pub fn discover(
        &mut self,
        ui: &mut Ui,
        catalog: &Catalog,
        art: &mut Artwork,
        role: ArtistRole,
        key: &str,
        actions: &mut Vec<Action>,
    ) {
        let Some(artist) = catalog.artist_by_key(key, role) else {
            ui.label("Artist no longer in library");
            return;
        };
        if !self
            .artist
            .as_ref()
            .is_some_and(|(r, k)| *r == role && k == key)
        {
            self.reset();
            self.artist = Some((role, key.to_owned()));
            self.local = catalog.local_discovery(key, role);
            self.lastfm_available = has_key();
        }
        if let Some(result) = self.similar_job.as_ref().and_then(Job::poll) {
            self.remote =
                Some(result.map(|names| catalog.similar_artist_albums(key, role, &names)));
            self.similar_job = None;
        }
        profile_section(ui, ("similar", key), "Similar in your library", |ui| {
            ui.horizontal_wrapped(|ui| {
                self.source_picker(ui, &artist.name);
                if ui
                    .add_enabled(
                        self.similar_job.is_none(),
                        egui::Button::new("Refresh suggestions").frame(false),
                    )
                    .clicked()
                {
                    if self.use_lastfm {
                        self.start_similar(ui.ctx(), &artist.name);
                    } else {
                        self.local = catalog.local_discovery(key, role);
                    }
                }
            });
            ui.add_space(6.0);
            let rows = if self.use_lastfm {
                match &self.remote {
                    None => {
                        ui.spinner();
                        return;
                    }
                    Some(Err(e)) => {
                        ui.label(*e);
                        if ui.button("Discovery settings").clicked() {
                            actions.push(Action::OpenDiscoverySettings);
                        }
                        return;
                    }
                    Some(Ok(rows)) if rows.is_empty() => {
                        ui.label("Last.fm found no matching albums in your library. Showing shared genres.");
                        &self.local
                    }
                    Some(Ok(rows)) => {
                        ui.hyperlink_to("Similar artists from Last.fm", "https://www.last.fm/");
                        rows
                    }
                }
            } else {
                ui.weak("Albums by other artists who share genres with this artist. Ratings break ties.");
                &self.local
            };
            ui.add_space(8.0);
            if rows.is_empty() {
                ui.label("No matching albums in your library.");
            } else {
                suggestions(ui, catalog, art, rows, actions);
            }
        });
    }

    fn start_similar(&mut self, ctx: &egui::Context, artist: &str) {
        self.remote = None;
        let name = artist.to_owned();
        self.similar_job = Some(Job::start(ctx, move |stop| similar(stop, &name)));
    }

    fn source_picker(&mut self, ui: &mut Ui, artist: &str) {
        if !self.lastfm_available {
            ui.weak("Shared genres");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(!self.use_lastfm, "Shared genres")
                .clicked()
            {
                self.use_lastfm = false;
                self.similar_job = None;
            }
            if ui
                .selectable_label(self.use_lastfm, "Last.fm Pro")
                .on_hover_text("Look up this artist on Last.fm")
                .clicked()
            {
                self.use_lastfm = true;
                if self.similar_job.is_none() && !matches!(self.remote, Some(Ok(_))) {
                    self.start_similar(ui.ctx(), artist);
                }
            }
        });
    }

    pub fn background(
        &mut self,
        ui: &mut Ui,
        subject: &Subject,
        enabled: bool,
        actions: &mut Vec<Action>,
    ) {
        let heading = match subject {
            Subject::Artist(_) => "About this artist",
            Subject::Album(..) => subject.title(),
        };
        profile_section(ui, ("background", subject.title()), heading, |ui| {
            if !enabled {
                ui.label("Enable TheAudioDB in Discovery settings to read background information.");
                if ui.button("Discovery settings").clicked() {
                    actions.push(Action::OpenDiscoverySettings);
                }
                return;
            }
            if self.subject.as_ref() != Some(subject) {
                self.note_job = None;
                self.note = None;
                self.subject = Some(subject.clone());
            }
            if self.note.is_none() && self.note_job.is_none() {
                let target = subject.clone();
                self.note_job = Some(Job::start(ui.ctx(), move |stop| background(stop, &target)));
            }
            if let Some(result) = self.note_job.as_ref().and_then(Job::poll) {
                self.note = Some(result);
                self.note_job = None;
            }
            match &self.note {
                None => {
                    ui.spinner();
                }
                Some(Ok(None)) => {
                    ui.label("No matching English background text found on TheAudioDB.");
                }
                Some(Err(error)) => {
                    ui.label(*error);
                    if ui.button("Try again").clicked() {
                        self.note = None;
                    }
                }
                Some(Ok(Some(note))) => {
                    let category = match subject {
                        Subject::Artist(_) => "artist",
                        Subject::Album(..) => "album",
                    };
                    let colors = theme::colors(ui.ctx());
                    ui.vertical(|ui| {
                        ui.set_max_width(ui.available_width().min(680.0));
                        ui.label(
                            egui::RichText::new(&note.text)
                                .font(regular(Size::BODY))
                                .line_height(Some(20.0)),
                        );
                        ui.add_space(10.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.hyperlink_to(
                                "TheAudioDB ↗",
                                format!("https://www.theaudiodb.com/{category}/{}", note.id),
                            );
                            ui.label(
                                egui::RichText::new("English")
                                    .font(regular(Size::SMALL))
                                    .color(colors.muted),
                            );
                            if let Some(title) = &note.matched_title {
                                ui.label(
                                    egui::RichText::new(format!("Album match: {title}"))
                                        .font(regular(Size::SMALL))
                                        .color(colors.muted),
                                );
                            }
                        });
                    });
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_saved_key_enables_the_lastfm_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lastfm-key");
        for (contents, expected) in [
            (None, false),
            (Some("  "), false),
            (Some("invalid"), false),
            (Some("0123456789abcdef0123456789abcdef"), true),
        ] {
            if let Some(text) = contents {
                fs::write(&path, text).unwrap();
            }
            let mut panel = Panel {
                lastfm_available: read_key(&path).is_ok(),
                ..Default::default()
            };
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let mut output = ctx.run_ui(Default::default(), |ui| panel.source_picker(ui, "Artist"));
            output.textures_delta.clear();
            let labels: Vec<_> = output
                .platform_output
                .accesskit_update
                .unwrap()
                .nodes
                .into_iter()
                .filter_map(|(_, n)| n.label().or(n.value()).map(str::to_owned))
                .collect();
            assert!(labels.iter().any(|label| label == "Shared genres"));
            assert_eq!(labels.iter().any(|label| label == "Last.fm Pro"), expected);
            assert!(!panel.use_lastfm && panel.similar_job.is_none());
        }
    }

    #[test]
    fn similar_artists_require_the_requested_identity_and_valid_matches() {
        let data = json!({"similarartists": {
            "@attr": {"artist":"Björk"},
            "artist":[{"name":"Portishead","match":0.7}, {"name":"Tricky","match":"1"},
                      {"name":"TRICKY","match":0.8}, {"name":"Invalid","match":"NaN"}]
        }});
        assert_eq!(
            lastfm_names(&data, 200, "Björk").unwrap(),
            ["Tricky", "Portishead"]
        );
        assert!(lastfm_names(&data, 200, "Someone else").is_err());
    }

    #[test]
    fn pro_and_key_errors_survive_a_refused_http_request() {
        for code in [json!(33), json!("33")] {
            assert!(
                lastfm_names(&json!({"error":code}), 403, "Artist")
                    .unwrap_err()
                    .contains("Pro")
            );
        }
        assert!(
            lastfm_names(&json!({"error":10}), 403, "Artist")
                .unwrap_err()
                .contains("API key")
        );
    }

    #[test]
    fn background_requires_one_matching_artist_and_release() {
        let subject = Subject::Album("Björk".into(), "Debut".into());
        let correct = json!({"idAlbum":"20","strArtist":"Björk","strAlbum":"Debut","strDescription":" Album notes "});
        let wrong_artist = json!({"idAlbum":"2","strArtist":"Other artist","strAlbum":"Debut","strDescription":"Wrong"});
        let different_edition = json!({"idAlbum":"3","strArtist":"Björk","strAlbum":"Debut (Live)","strDescription":"Wrong"});
        let mixed =
            json!({"album":[wrong_artist.clone(),different_edition.clone(),correct.clone()]});
        let note = note_from(&mixed, &subject).unwrap().unwrap();
        assert_eq!((note.id, note.text.as_str()), (20, "Album notes"));
        assert!(note_from(&json!({"album":[correct.clone(), correct]}), &subject).is_err());
        assert!(
            note_from(
                &json!({"album":[wrong_artist, different_edition]}),
                &subject
            )
            .unwrap()
            .is_none()
        );
        assert!(
            note_from(&json!({"album":null}), &subject)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn only_a_trailing_remaster_label_is_removed_from_an_album_title() {
        for (title, expected) in [
            (
                "The Lexicon of Love (Digitally Remastered)",
                Some("The Lexicon of Love"),
            ),
            ("Album [2009 Digital Remaster]", Some("Album")),
            ("Album – Remastered, 2011", Some("Album")),
            ("Album II - 2017 Remastered Version", Some("Album II")),
            ("Album (Live) (2010 Remaster)", Some("Album (Live)")),
            ("Album (Live Remastered)", None),
            ("Album (Remastered Remix)", None),
            ("Album (Deluxe Edition)", None),
            ("Album (Remaster) II", None),
            ("Remastered", None),
            ("(2010 Remaster)", None),
        ] {
            assert_eq!(without_remaster(title), expected, "{title}");
        }
    }

    #[test]
    fn background_tries_the_original_title_first_and_falls_back_only_on_a_miss() {
        let subject = Subject::Album("ABC".into(), "Album (Digitally Remastered)".into());
        let fallback = remaster_fallback(&subject).unwrap();
        let base_row = json!({"album":[
            {"idAlbum":"1","strArtist":"Other artist","strAlbum":"Album","strDescriptionEN":"Other"},
            {"idAlbum":"2","strArtist":"ABC","strAlbum":"Album II","strDescriptionEN":"Sequel"},
            {"idAlbum":"3","strArtist":"ABC","strAlbum":"Album","strDescriptionEN":"Original"}
        ]});
        let full_row = json!({"album":[
            {"idAlbum":"4","strArtist":"ABC","strAlbum":"Album (Digitally Remastered)","strDescriptionEN":"Remaster"}
        ]});
        let miss = json!({"album":null});
        for (first_response, id, matched_title) in [(&full_row, 4, None), (&miss, 3, Some("Album"))]
        {
            let mut tried = Vec::new();
            let note = lookup_note(&subject, Some(&fallback), |query| {
                tried.push(query.clone());
                let response = if query == &subject {
                    first_response
                } else {
                    &base_row
                };
                note_from(response, query)
            })
            .unwrap()
            .unwrap();
            assert_eq!(note.id, id);
            assert_eq!(note.matched_title.as_deref(), matched_title);
            assert_eq!(tried.first(), Some(&subject));
            assert_eq!(tried.get(1), matched_title.map(|_| &fallback));
        }

        let error = lookup_note(&subject, Some(&fallback), |query| {
            assert_eq!(query, &subject);
            Err("Provider unavailable")
        });
        assert!(matches!(error, Err("Provider unavailable")));
    }

    #[test]
    fn older_remaster_misses_are_retried_without_expiring_other_cached_results() {
        let mut entry: Entry = serde_json::from_value(json!({
            "subject":{"Album":["ABC","Album (2010 Remaster)"]},
            "time":1,
            "note":null
        }))
        .unwrap();
        assert!(!entry.is_fresh(2, true));
        assert!(entry.is_fresh(2, false));
        entry.remaster_checked = true;
        assert!(entry.is_fresh(2, true));
        assert!(!entry.is_fresh(86401, true));
    }

    #[test]
    fn biography_reads_the_english_text_and_keeps_its_source() {
        let row = json!({"idArtist":"12", "strArtist":"The Cure", "strBiography":"Biography text", "strBiographyNL":"Dutch"});
        let subject = Subject::Artist("The Cure".into());
        let note = note_from(&json!({"artists":[row]}), &subject)
            .unwrap()
            .unwrap();
        assert_eq!(note.id, 12);
        assert_eq!(note.text, "Biography text");
    }
}
