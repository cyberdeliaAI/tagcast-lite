//! The songs picked in a list, to play, queue or add to a playlist together.

use std::collections::HashSet;

use eframe::egui::{self, Margin, Modifiers, RichText, Ui};

use super::{
    catalog::count,
    playlist_edit::ADD_TO_PLAYLIST,
    theme::{self, Icon, Size, strong},
};

/// How a click changes what is picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pick {
    /// Only this row.
    Only,
    /// This row as well, or no longer.
    Toggle,
    /// Every row from the last pick up to this one.
    Through,
}

impl Pick {
    pub fn with(modifiers: Modifiers) -> Self {
        if modifiers.shift {
            Self::Through
        } else if modifiers.command {
            Self::Toggle
        } else {
            Self::Only
        }
    }
}

/// What to do with all picked songs at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Together {
    Play,
    Next,
    Enqueue,
    AddToPlaylist,
    /// Only on the Queue page.
    Remove,
    Clear,
}

impl Together {
    fn offered(queue: bool, playlists: bool) -> impl Iterator<Item = Self> {
        [
            (Self::Play, !queue),
            (Self::Next, true),
            (Self::Enqueue, true),
            (Self::AddToPlaylist, playlists),
            (Self::Remove, queue),
        ]
        .into_iter()
        .filter_map(|(choice, offered)| offered.then_some(choice))
    }

    fn label(self) -> &'static str {
        match self {
            Self::Play => "Play",
            Self::Next => "Play next",
            Self::Enqueue => "Add to queue",
            Self::AddToPlaylist => ADD_TO_PLAYLIST,
            Self::Remove => "Remove from queue",
            Self::Clear => "Clear selection",
        }
    }

    /// Names the number of songs, for a menu that opens on one of them.
    fn menu_label(self, songs: usize) -> String {
        let songs = count(songs, "song", "songs");
        match self {
            Self::Play => format!("Play {songs}"),
            Self::Next => format!("Play {songs} next"),
            Self::Enqueue => format!("Add {songs} to queue"),
            Self::AddToPlaylist => format!("Add {songs} to playlist…"),
            Self::Remove => format!("Remove {songs} from queue"),
            Self::Clear => self.label().into(),
        }
    }
}

/// A list of songs as it is shown.
pub(super) struct Listed<'a, K> {
    pub len: usize,
    /// The rows that a search in the list leaves, while there is one.
    pub found: Option<&'a [usize]>,
    /// What a row is known by: its track id, or its entry id on the Queue page.
    pub key: K,
}

impl<K: Fn(usize) -> u64> Listed<'_, K> {
    fn rows(&self) -> impl Iterator<Item = usize> {
        (0..self.found.map_or(self.len, <[usize]>::len))
            .map(|place| self.found.map_or(place, |found| found[place]))
    }
}

#[derive(Clone, Default)]
pub(super) struct Picked {
    keys: HashSet<u64>,
    /// What stays picked while Shift makes a range longer or shorter.
    base: HashSet<u64>,
    /// The row and key where a range starts.
    anchor: Option<(usize, u64)>,
    /// How many picked songs the list showed in the last frame.
    shown: usize,
    /// The same for this frame, once the list is drawn.
    counted: usize,
    all: bool,
}

impl Picked {
    pub fn contains(&self, key: u64) -> bool {
        self.keys.contains(&key)
    }

    /// The number of picked songs in the list, if there is more than one.
    pub fn several(&self) -> Option<usize> {
        (self.shown > 1).then_some(self.shown)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Another page opens. It may show the same song, but several picked songs
    /// belong to the list they were picked in.
    pub fn leave(&mut self) {
        if self.keys.len() > 1 {
            self.clear();
        }
    }

    /// Call before a page is drawn.
    pub fn next_frame(&mut self) {
        self.shown = std::mem::take(&mut self.counted);
        self.all = false;
    }

    /// Whether the next frame looks different from this one.
    pub fn changed(&self) -> bool {
        self.shown != self.counted
    }

    /// Picks everything in the list that is drawn next.
    pub fn pick_all(&mut self) {
        self.all = true;
    }

    pub fn pick<K: Fn(usize) -> u64>(&mut self, how: Pick, row: usize, list: &Listed<K>) {
        let key = (list.key)(row);
        match how {
            Pick::Only => {
                self.base.clear();
                self.keys.clear();
                self.keys.insert(key);
            }
            Pick::Toggle => {
                if !self.keys.remove(&key) {
                    self.keys.insert(key);
                }
                self.base.clone_from(&self.keys);
            }
            Pick::Through => {
                let rows: Vec<usize> = list.rows().collect();
                let to = rows.iter().position(|other| *other == row);
                // The list may have been sorted or searched since the last pick.
                let from = self.anchor.and_then(|(row, key)| {
                    let starts = |other: usize| (list.key)(other) == key;
                    rows.iter()
                        .position(|other| *other == row && starts(*other))
                        .or_else(|| rows.iter().position(|other| starts(*other)))
                });
                let (Some(from), Some(to)) = (from, to) else {
                    return self.pick(Pick::Only, row, list);
                };
                self.keys.clone_from(&self.base);
                let range = &rows[from.min(to)..=from.max(to)];
                self.keys.extend(range.iter().map(|row| (list.key)(*row)));
                return;
            }
        }
        self.anchor = Some((row, key));
    }

    /// The picked rows that the list shows, in its order. A song that is in the
    /// list twice counts once.
    pub fn rows<K: Fn(usize) -> u64>(&self, list: &Listed<K>) -> Vec<usize> {
        let mut left = self.keys.clone();
        let mut rows = Vec::with_capacity(left.len());
        for row in list.rows() {
            if left.is_empty() {
                break;
            }
            if left.remove(&(list.key)(row)) {
                rows.push(row);
            }
        }
        rows
    }

    /// Call after a list is drawn and its clicks are handled.
    pub fn settle<K: Fn(usize) -> u64>(&mut self, list: &Listed<K>) {
        if std::mem::take(&mut self.all) {
            self.clear();
            self.keys.extend(list.rows().map(&list.key));
        }
        self.counted = if self.keys.len() > 1 {
            self.rows(list).len()
        } else {
            0
        };
    }
}

/// The bar at the bottom of a page, while several songs are picked there.
pub(super) fn bar(ui: &mut Ui, picked: &Picked, queue: bool, playlists: bool) -> Option<Together> {
    let songs = picked.several()?;
    let colors = theme::colors(ui.ctx());
    let mut chosen = None;
    egui::Panel::bottom("picked-songs")
        .resizable(false)
        .show_separator_line(false)
        .frame(egui::Frame::new().inner_margin(Margin::symmetric(0, 10)))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let tip = "Clear selection (Esc)";
                if theme::icon_button(ui, Icon::Close, 34.0, colors.muted, tip).clicked() {
                    chosen = Some(Together::Clear);
                }
                ui.label(
                    RichText::new(format!("{} selected", count(songs, "song", "songs")))
                        .font(strong(Size::BODY)),
                );
                ui.add_space(8.0);
                for choice in Together::offered(queue, playlists) {
                    if theme::pill(ui, None, choice.label(), false).clicked() {
                        chosen = Some(choice);
                    }
                }
            });
        });
    chosen
}

/// The menu of a row that is one of several picked songs.
pub(super) fn menu(ui: &mut Ui, songs: usize, queue: bool, playlists: bool) -> Option<Together> {
    ui.set_min_width(190.0);
    let mut chosen = None;
    for choice in Together::offered(queue, playlists) {
        if ui.button(choice.menu_label(songs)).clicked() {
            chosen = Some(choice);
            ui.close();
        }
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list<'a>(
        keys: &'a [u64],
        found: Option<&'a [usize]>,
    ) -> Listed<'a, impl Fn(usize) -> u64 + 'a> {
        Listed {
            len: keys.len(),
            found,
            key: |row: usize| keys[row],
        }
    }

    #[test]
    fn clicks_pick_one_song_several_or_a_range() {
        let keys = [10, 11, 12, 13, 14, 15, 16];
        let list = list(&keys, None);
        let mut picked = Picked::default();
        let mut pick = |how, row| {
            picked.pick(how, row, &list);
            picked.rows(&list)
        };
        assert_eq!(pick(Pick::Through, 1), [1], "nothing to start from");
        assert_eq!(pick(Pick::Through, 3), [1, 2, 3]);
        assert_eq!(pick(Pick::Through, 2), [1, 2], "a range can shrink");
        assert_eq!(pick(Pick::Through, 0), [0, 1], "and turn around");
        assert_eq!(pick(Pick::Toggle, 4), [0, 1, 4]);
        assert_eq!(pick(Pick::Through, 6), [0, 1, 4, 5, 6]);
        assert_eq!(pick(Pick::Toggle, 5), [0, 1, 4, 6]);
        assert_eq!(pick(Pick::Only, 5), [5]);
        assert_eq!(pick(Pick::Toggle, 5), [0; 0]);
    }

    #[test]
    fn only_songs_that_the_list_shows_count() {
        let keys = [10, 11, 12, 13, 14];
        let mut picked = Picked::default();
        let whole = list(&keys, None);
        picked.pick(Pick::Only, 0, &whole);
        picked.pick(Pick::Toggle, 3, &whole);
        picked.settle(&whole);
        assert_eq!(picked.several(), None, "from the next frame");
        assert!(picked.changed());
        picked.next_frame();
        assert_eq!(picked.several(), Some(2));

        // A search hides the first one, and a range skips what is hidden.
        let found = [1, 3, 4];
        let searched = list(&keys, Some(&found));
        assert_eq!(picked.rows(&searched), [3]);
        picked.settle(&searched);
        picked.next_frame();
        assert_eq!(picked.several(), None);
        picked.pick(Pick::Only, 1, &searched);
        picked.pick(Pick::Through, 3, &searched);
        assert_eq!(picked.rows(&whole), [1, 3]);

        // Everything means everything in the list as it is shown.
        picked.pick_all();
        picked.settle(&searched);
        assert_eq!(picked.rows(&whole), found);

        // No list on the page: nothing is left to act on.
        picked.next_frame();
        picked.next_frame();
        assert_eq!(picked.several(), None);
    }

    #[test]
    fn picks_follow_their_songs_when_the_list_changes() {
        let mut picked = Picked::default();
        let before = [10, 11, 12, 13];
        picked.pick(Pick::Only, 1, &list(&before, None));
        picked.pick(Pick::Toggle, 3, &list(&before, None));
        // Sorted the other way, with 12 gone and 10 there twice.
        let after = [13, 11, 10, 10];
        let after = list(&after, None);
        assert_eq!(picked.rows(&after), [0, 1]);
        picked.pick(Pick::Through, 2, &after);
        assert_eq!(
            picked.rows(&after),
            [0, 1, 2],
            "from song 13, wherever it is"
        );
    }

    #[test]
    fn another_page_keeps_one_picked_song_but_not_several() {
        let keys = [10, 11];
        let list = list(&keys, None);
        let mut picked = Picked::default();
        picked.pick(Pick::Only, 0, &list);
        picked.leave();
        assert!(picked.contains(10));
        picked.pick(Pick::Toggle, 1, &list);
        picked.leave();
        assert!(!picked.contains(10) && !picked.contains(11));
    }
}
