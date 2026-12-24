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
