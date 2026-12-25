//! Local listening state, bound to the verified iBroadcast account.
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::{Instant, SystemTime},
};

use serde::{Deserialize, Serialize};
use tagcast_player::{
    CancellationToken,
    account::{data_dir, write_private},
};

use super::queue::SavedQueue;

pub const HISTORY_LIMIT: usize = 250;
/// Albums to remember a day for. The whole file has to stay under a megabyte.
const HEARD_LIMIT: usize = 5_000;
/// After this many days an album was not heard in a while.
const A_WHILE: u32 = 30;

/// The day an album was last heard, and the song to go on with if it was left
/// halfway.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Heard {
    album: u64,
    /// Days since 1970.
    day: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    left_at: Option<u64>,
}

/// Where a song that was just heard stands in its album.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// The album plays in order and has reached this song.
    Underway(u64),
    /// The album starts again or has reached its last song.
    Complete,
    /// The song plays by itself, such as in a shuffled queue.
    Loose,
}

impl Step {
    /// `tracks` is the album in order and `next` what the queue plays after `track`.
    pub fn of(track: u64, tracks: &[u64], next: Option<u64>) -> Self {
        let Some(position) = tracks.iter().position(|&id| id == track) else {
            return Self::Loose;
        };
        let following = tracks.get(position + 1).copied();
        match (position, following) {
            (0, None) => Self::Loose,
            (_, None) => Self::Complete,
            _ if next != following => Self::Loose,
            (0, _) => Self::Complete,
            _ => Self::Underway(track),
        }
    }
}

pub fn today() -> u32 {
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    since.map_or(0, |time| (time.as_secs() / 86_400) as u32)
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Listening {
    pub queue: Option<SavedQueue>,
    pub recent: Vec<u64>,
    pub report_plays: bool,
    pub albums: Vec<u64>,
    pub artists: Vec<String>,
    /// Songs starred in the player bar, kept on this computer only.
    pub tracks: Vec<u64>,
    pub mixes: Vec<super::mixes::Mix>,
    /// Most recently heard first.
    heard: Vec<Heard>,
}

impl Listening {
    pub fn load(owner: &str) -> Self {
        path(owner).map_or_else(Self::default, |path| Self::read(&path))
    }

    fn read(path: &Path) -> Self {
        const MAX_BYTES: u64 = 1_048_576;
        let read = || -> io::Result<Self> {
            let mut bytes = Vec::new();
            File::open(path)?
                .take(MAX_BYTES + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX_BYTES {
                return Err(io::Error::other("Listening file is too large"));
            }
            Ok(serde_json::from_slice(&bytes)?)
        };
        let mut data = read().unwrap_or_else(|error| {
            if error.kind() != io::ErrorKind::NotFound {
                // The next save replaces this file. Another version of the app
                // may still read these favourites and mixes, so keep them.
                let _ = fs::rename(path, path.with_extension("unreadable.json"));
                eprintln!("Listening data could not be read and was set aside: {error}");
            }
            Self::default()
        });
        data.recent.truncate(HISTORY_LIMIT);
        data.artists.truncate(10_000);
        data.albums.truncate(10_000);
        data.tracks.truncate(10_000);
        data.heard.truncate(HEARD_LIMIT);
        data
    }

    pub fn record(&mut self, track: u64) -> bool {
        if self.recent.first() == Some(&track) {
            return false;
        }
        self.recent.retain(|id| *id != track);
        self.recent.insert(0, track);
        self.recent.truncate(HISTORY_LIMIT);
        true
    }

    pub fn heard_album(&mut self, album: u64, day: u32, step: Step) {
        let old = self.heard.iter().position(|heard| heard.album == album);
        let old = old.map(|index| self.heard.remove(index));
        let left_at = match step {
            Step::Underway(track) => Some(track),
            Step::Complete => None,
            Step::Loose => old.and_then(|heard| heard.left_at),
        };
        let heard = Heard {
            album,
            day,
            left_at,
        };
        self.heard.insert(0, heard);
        self.heard.truncate(HEARD_LIMIT);
    }

    /// The songs to go on with in albums that were left halfway, latest first.
    pub fn left_halfway(&self, today: u32) -> impl Iterator<Item = u64> {
        self.heard
            .iter()
            .filter(move |heard| today.saturating_sub(heard.day) < A_WHILE)
            .filter_map(|heard| heard.left_at)
    }

    /// Albums that were not heard in a while with the number of days, longest
    /// ago first.
    pub fn long_ago(&self, today: u32) -> impl Iterator<Item = (u64, u32)> {
        self.heard
            .iter()
            .rev()
            .map(move |heard| (heard.album, today.saturating_sub(heard.day)))
            .filter(|(_, days)| *days >= A_WHILE)
    }

    pub fn toggle_album(&mut self, album: u64) {
        if let Some(index) = self.albums.iter().position(|id| *id == album) {
            self.albums.remove(index);
        } else if self.albums.len() < 10_000 {
            self.albums.push(album);
        }
    }

    pub fn toggle_track(&mut self, track: u64) {
        if let Some(index) = self.tracks.iter().position(|id| *id == track) {
            self.tracks.remove(index);
        } else if self.tracks.len() < 10_000 {
            self.tracks.push(track);
        }
    }
}

/// One event per actual play, even when the audio is reopened at the same position.
#[derive(Default)]
pub(super) struct PlayReporter {
    current: Option<Play>,
    pub stop: CancellationToken,
    pub warned: bool,
}

struct Play {
    key: u64,
    started: SystemTime,
    progress: f64,
    sampled: f64,
    attempted: bool,
}

impl PlayReporter {
    pub fn new_play(&mut self) {
        self.current = None;
    }

    pub fn cancel(&mut self) {
        self.stop.cancel();
        self.stop = CancellationToken::new();
        self.warned = false;
    }

    pub fn restart_output(&mut self) {
        if let Some(play) = &mut self.current {
            play.sampled = 0.0;
        }
    }

    pub fn set_enabled(&mut self, key: u64, listened: f64) {
        self.cancel();
        let attempted = self
            .current
            .as_ref()
            .is_some_and(|play| play.key == key && play.attempted);
        self.current = Some(Play {
            key,
            started: SystemTime::now(),
            progress: 0.0,
            sampled: listened,
            attempted,
        });
    }

    pub fn sample(&mut self, key: u64, listened: f64, first_audio: Instant) -> Option<SystemTime> {
        if self.current.as_ref().is_none_or(|play| play.key != key) {
            let now = SystemTime::now();
            let started = now.checked_sub(first_audio.elapsed()).unwrap_or(now);
            self.current = Some(Play {
                key,
                started,
                progress: 0.0,
                sampled: 0.0,
                attempted: false,
            });
        }
        let play = self.current.as_mut().unwrap();
        play.progress += (listened - play.sampled).max(0.0);
        play.sampled = listened;
        if play.progress > 10.0 && !play.attempted {
            play.attempted = true;
            return Some(play.started);
        }
        None
    }
}

fn path(owner: &str) -> Option<PathBuf> {
    let id = owner.parse::<u64>().ok().filter(|id| *id != 0)?;
    Some(data_dir()?.join(format!("listening-{id}.json")))
}

pub struct Writer {
    send: Option<mpsc::Sender<(PathBuf, Listening)>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Writer {
    pub fn new() -> Self {
        let (send, receive) = mpsc::channel::<(PathBuf, Listening)>();
        let worker = thread::Builder::new()
            .name("listening-storage".into())
            .spawn(move || {
                while let Ok((path, data)) = receive.recv() {
                    let _ = write_private(&path, |file| {
                        serde_json::to_writer(file, &data).map_err(std::io::Error::other)
                    });
                }
            })
            .ok();
        Self {
            send: Some(send),
            worker,
        }
    }

    pub fn save(&self, owner: &str, data: Listening) {
        if let (Some(path), Some(send)) = (path(owner), &self.send) {
            let _ = send.send((path, data));
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.send.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_listening_data_is_set_aside_instead_of_overwritten() {
        let folder = std::env::temp_dir().join(format!(
            "tagcast-listening-{}-{}",
            std::process::id(),
            fastrand::u64(..)
        ));
        fs::create_dir(&folder).unwrap();
        let file = folder.join("listening-1.json");
        assert!(Listening::read(&file).tracks.is_empty());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);

        fs::write(&file, r#"{"tracks":[4,2]}"#).unwrap();
        assert_eq!(Listening::read(&file).tracks, [4, 2]);
        assert!(file.exists());

        let newer = r#"{"tracks":[4,2],"mixes":"another format"}"#;
        fs::write(&file, newer).unwrap();
        assert!(Listening::read(&file).tracks.is_empty());
        assert!(!file.exists());
        let kept = fs::read_to_string(folder.join("listening-1.unreadable.json"));
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(kept.unwrap(), newer);
    }

    #[test]
    fn an_album_left_halfway_is_remembered_until_it_ends_or_starts_again() {
        let album = [1, 2, 3, 4];
        assert_eq!(Step::of(1, &album, Some(2)), Step::Complete);
        assert_eq!(Step::of(2, &album, Some(3)), Step::Underway(2));
        assert_eq!(Step::of(4, &album, Some(9)), Step::Complete);
        assert_eq!(Step::of(2, &album, Some(4)), Step::Loose);
        assert_eq!(Step::of(3, &album, None), Step::Loose);
        assert_eq!(Step::of(7, &[7], None), Step::Loose);

        let mut data = Listening::default();
        let left = |data: &Listening, day| data.left_halfway(day).collect::<Vec<_>>();
        data.heard_album(10, 100, Step::Underway(2));
        data.heard_album(20, 101, Step::Underway(22));
        assert_eq!(left(&data, 101), [22, 2]);
        // One of its songs in a shuffled queue does not move the bookmark.
        data.heard_album(10, 102, Step::Loose);
        assert_eq!(left(&data, 102), [2, 22]);
        data.heard_album(10, 102, Step::Complete);
        assert_eq!(left(&data, 102), [22]);
        assert!(left(&data, 101 + A_WHILE).is_empty());
    }

    #[test]
    fn albums_come_back_when_they_were_not_heard_in_a_while() {
        let mut data = Listening::default();
        data.heard_album(10, 100, Step::Loose);
        data.heard_album(20, 110, Step::Loose);
        data.heard_album(30, 139, Step::Loose);
        let ago = |data: &Listening| data.long_ago(140).collect::<Vec<_>>();
        assert_eq!(ago(&data), [(10, 40), (20, 30)]);
        data.heard_album(10, 140, Step::Loose);
        assert_eq!(ago(&data), [(20, 30)]);
        let saved = serde_json::to_string(&data).unwrap();
        assert_eq!(ago(&serde_json::from_str(&saved).unwrap()), [(20, 30)]);
        // A clock that was set back does not empty or fill the shelf.
        assert_eq!(data.long_ago(0).count(), 0);
    }

    #[test]
    fn reporting_counts_audio_across_output_changes_once_per_play() {
        let mut reporter = PlayReporter::default();
        let started = Instant::now();
        assert_eq!(reporter.sample(1, 5.0, started), None);
        reporter.restart_output();
        assert_eq!(reporter.sample(1, 5.0, started), None);
        assert!(reporter.sample(1, 5.1, started).is_some());
        assert_eq!(reporter.sample(1, 100.0, started), None);
        reporter.set_enabled(1, 100.0);
        assert_eq!(reporter.sample(1, 111.0, started), None);

        reporter.new_play();
        assert!(reporter.sample(1, 11.0, started).is_some());
        assert_eq!(reporter.sample(2, 10.0, started), None);
        assert!(reporter.sample(2, 10.1, started).is_some());
    }

    #[test]
    fn enabling_mid_track_only_counts_later_audio() {
        let mut reporter = PlayReporter::default();
        let started = Instant::now();
        let pending = reporter.stop.clone();
        reporter.set_enabled(1, 100.0);
        assert!(pending.is_cancelled());
        assert_eq!(reporter.sample(1, 110.0, started), None);
        assert!(reporter.sample(1, 111.0, started).is_some());
    }
}
