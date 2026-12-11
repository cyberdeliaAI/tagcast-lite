//! A continuous mix from the albums selected on the Similar tab.

use std::{collections::HashSet, sync::Arc};

use tagcast_player::account::Track;

pub(super) struct Radio {
    albums: Vec<Vec<Arc<Track>>>,
    remaining: Vec<Vec<Arc<Track>>>,
    last: Option<u64>,
}

impl Radio {
    pub fn new(mut albums: Vec<Vec<Arc<Track>>>) -> Option<Self> {
        let mut seen = HashSet::new();
        for album in &mut albums {
            album.retain(|track| seen.insert(track.id));
        }
        albums.retain(|album| !album.is_empty());
        (albums.len() > 1).then_some(Self {
            albums,
            remaining: Vec::new(),
            last: None,
        })
    }

    pub fn batch(&mut self) -> Vec<Arc<Track>> {
        if self.remaining.iter().all(Vec::is_empty) {
            self.remaining.clone_from(&self.albums);
            for pool in &mut self.remaining {
                fastrand::shuffle(pool);
            }
            // Avoid an immediate repeat across cycles, including a one-song seed album.
            let first = &mut self.remaining[0];
            if first.last().map(|track| track.id) == self.last {
                if first.len() == 1 {
                    self.remaining.rotate_left(1);
                } else {
                    let last = first.len() - 1;
                    first.swap(0, last);
                }
            }
        }
        let mut tracks = Vec::with_capacity(self.remaining.len() * 4);
        for _ in 0..4 {
            tracks.extend(self.remaining.iter_mut().filter_map(Vec::pop));
        }
        self.last = tracks.last().map(|track| track.id);
        tracks
    }
}
