//! Songs, Favourites, Recently played and saved mixes.

use super::*;
use crate::gui::mixes;

impl App {
    pub(in crate::gui) fn collection_page(
        &mut self,
        ui: &mut Ui,
        group: Collection,
        actions: &mut Vec<Action>,
    ) {
        let catalog = self.catalog.as_ref().unwrap();
        let playlist_actions = self.playlist_action_available();
        let now = self.now();
        if group == Collection::Favourites {
            let id = ui.make_persistent_id("favourite-artists-tab");
            let mut artists = ui.data(|d| d.get_temp(id)).unwrap_or(false);
            if theme::segmented(
                ui,
                "favourites-tabs",
                &mut artists,
                &[(false, "Songs"), (true, "Artists")],
            ) {
                ui.data_mut(|d| d.insert_temp(id, artists));
            }
            if artists {
                let slots = catalog.favourite_artist_slots(&self.listening.artists);
                page_header(
                    ui,
                    "Favourite album artists",
                    &count(slots.len(), "artist", "artists"),
                    |_| (),
                );
                if slots.is_empty() {
                    centered_message(
                        ui,
                        false,
                        "No favourite album artists yet",
                        "Star an album artist on their artist page.",
                    );
                } else {
                    artist_grid(
                        ui,
                        "favourite-artists",
                        false,
                        catalog,
                        &mut self.art,
                        &slots,
                        self.settings.cover_size,
                        |_| ArtistRole::Album,
                        actions,
                    );
                }
                return;
            }
        }
        if self
            .account
            .collection_rows
            .as_ref()
            .is_none_or(|(active, _)| *active != group)
        {
            let mut rows: Vec<usize> = match &group {
                Collection::Recent => self
                    .listening
                    .recent
                    .iter()
                    .filter_map(|&id| catalog.track_index(id))
                    .collect(),
                Collection::Favourites => {
                    let albums: std::collections::HashSet<_> = catalog
                        .library
                        .favourite_albums
                        .iter()
                        .chain(&self.listening.albums)
                        .filter_map(|id| catalog.album_index.get(id).copied())
                        .collect();
                    let tracks: std::collections::HashSet<_> = catalog
                        .library
                        .favourite_tracks
                        .iter()
                        .chain(&self.listening.tracks)
                        .copied()
                        .collect();
                    catalog
                        .library
                        .tracks
                        .iter()
                        .enumerate()
                        .filter_map(|(index, track)| {
                            (catalog
                                .album_slot(track)
                                .is_some_and(|slot| albums.contains(&slot))
                                || tracks.contains(&track.id))
                            .then_some(index)
                        })
                        .collect()
                }
            };
            if !matches!(group, Collection::Recent) {
                rows.sort_unstable();
                rows.dedup();
            }
            self.account.collection_rows = Some((group.clone(), Arc::new(rows)));
        }
        let rows = self.account.collection_rows.as_ref().unwrap().1.clone();
        let title = match group {
            Collection::Favourites => "Favourites",
            Collection::Recent => "Recently played",
        };
        page_header(ui, title, &count(rows.len(), "song", "songs"), |ui| {
            play_buttons_reversed(ui, &rows, actions)
        });
        if rows.is_empty() {
            centered_message(ui, false, "No songs", "");
            return;
        }
        let style = ListStyle {
            number: Number::Index,
            artist: true,
            album: true,
            year: true,
            added: false,
            removable: false,
        };
        let mut events = Vec::new();
        ui.push_id(&group, |ui| {
            library_list(
                ui,
                "collection",
                ListContext {
                    playlist_actions,
                    catalog,
                    art: &mut self.art,
                    prefs: &mut self.settings.columns,
                    local: &self.listening.tracks,
                    now,
                    picked: &self.account.picked,
                    filter: None,
                    reset_scroll: false,
                    via_from: None,
                },
                &rows,
                &[],
                style,
                None,
                &mut events,
            );
        });
        row_actions(
            catalog,
            &rows,
            None,
            events,
            &mut self.account.picked,
            None,
            actions,
        );
    }

    pub(in crate::gui) fn songs_page(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let (sort, descending) = self.song_sort;
        let now = self.now();
        let playlist_actions = self.playlist_action_available();
        let catalog = self.catalog.as_mut().unwrap();
        let (order, seconds) =
            catalog.filtered_song_order(sort, descending, &self.account.songs_query);
        let subtitle = format!(
            "{} · {}",
            count(order.len(), "song", "songs"),
            format_length(seconds)
        );
        page_header(ui, "Songs", &subtitle, |ui| {
            if self.account.songs_query.trim().is_empty() {
                play_buttons_reversed(ui, &order, actions);
            } else {
                let count = count(order.len(), "song", "songs");
                let (play, shuffle) = (format!("Play {count}"), format!("Shuffle {count}"));
                play_buttons_with_labels(ui, &order, actions, true, [&play, &shuffle]);
            }
        });
        let search = theme::search_field(
            ui,
            &mut self.account.songs_query,
            "Search songs by title, artist or album",
            "songs-query",
            ui.available_width().min(480.0),
        );
        let order = if search.changed() {
            ui.ctx().request_repaint();
            catalog
                .filtered_song_order(sort, descending, &self.account.songs_query)
                .0
        } else {
            order
        };
        ui.add_space(8.0);
        if order.is_empty() && !self.account.songs_query.trim().is_empty() {
            centered_message(ui, false, "No songs match your search", "");
            return;
        }
        let mut events = Vec::new();
        let style = ListStyle {
            number: Number::Cover,
            artist: true,
            album: true,
            year: true,
            added: true,
            removable: false,
        };
        if let Some(key) = library_list(
            ui,
            "songs",
            ListContext {
                playlist_actions,
                catalog,
                art: &mut self.art,
                prefs: &mut self.settings.columns,
                local: &self.listening.tracks,
                now,
                picked: &self.account.picked,
                filter: None,
                reset_scroll: search.changed(),
                via_from: None,
            },
            &order,
            &[],
            style,
            Some((sort, descending)),
            &mut events,
        )
        .sorted
        {
            ui.ctx().request_repaint();
            self.song_sort = if key == sort {
                (key, !descending)
            } else {
                (key, key == SongSort::Added)
            };
        }
        row_actions(
            catalog,
            &order,
            None,
            events,
            &mut self.account.picked,
            None,
            actions,
        );
    }

    pub(in crate::gui) fn new_mix_page(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        page_header(ui, "New mix", "", |_| {});
        if self.mixes_available()
            && let Some(mix) = self.account.mix_draft.show(
                ui,
                self.catalog.as_ref().unwrap(),
                &self.listening.mixes,
            )
        {
            actions.push(Action::SaveMix(mix));
        }
    }

    pub(in crate::gui) fn mix_page(&mut self, ui: &mut Ui, name: &str, actions: &mut Vec<Action>) {
        let Some(mix) = self.listening.mixes.iter().find(|mix| mix.name == name) else {
            centered_message(ui, false, "This mix is unavailable", "");
            return;
        };
        let now = self.now();
        let playlist_actions = self.playlist_action_available();
        let catalog = self.catalog.as_mut().unwrap();
        let rows = self
            .account
            .mix_rows
            .get_or_insert_with(|| Arc::new(mix.matching_tracks(catalog)));
        let edit = &mut self.account.mix_edit;
        page_header(ui, name, &count(rows.len(), "song", "songs"), |ui| {
            let mut manage = |ui: &mut Ui| {
                if ui.button("Rename…").clicked() {
                    *edit = Some(mixes::Edit::rename(name));
                }
                if ui.button("Delete…").clicked() {
                    *edit = Some(mixes::Edit::delete(name));
                }
            };
            if rows.is_empty() {
                let muted = theme::colors(ui.ctx()).muted;
                let more = theme::icon_button(ui, Icon::More, theme::PILL_HEIGHT, muted, "More");
                egui::Popup::menu(&more).show(manage);
            } else {
                let labels = ["Play", "Shuffle"];
                play_buttons_with_menu(ui, rows, actions, true, labels, |ui| {
                    ui.separator();
                    manage(ui);
                });
            }
        });
        ui.weak(mix.rules());
        if let Some(open) = edit.as_mut().filter(|edit| edit.is_for(name)) {
            ui.add_space(8.0);
            let change = open.show(ui, &self.listening.mixes);
            if change.is_some() {
                *edit = None;
            }
            match change {
                Some(mixes::Change::Rename(to)) => actions.push(Action::RenameMix {
                    from: name.into(),
                    to,
                }),
                Some(mixes::Change::Delete) => actions.push(Action::DeleteMix(name.into())),
                Some(mixes::Change::Cancel) | None => {}
            }
        }
        ui.add_space(8.0);
        if rows.is_empty() {
            centered_message(ui, false, "No songs match this mix", "");
            return;
        }
        let mut events = Vec::new();
        library_list(
            ui,
            "local-mix",
            ListContext {
                playlist_actions,
                catalog,
                art: &mut self.art,
                prefs: &mut self.settings.columns,
                local: &self.listening.tracks,
                now,
                picked: &self.account.picked,
                filter: None,
                reset_scroll: false,
                via_from: None,
            },
            rows,
            &[],
            ListStyle {
                number: Number::Cover,
                artist: true,
                album: true,
                year: false,
                added: false,
                removable: false,
            },
            None,
            &mut events,
        );
        row_actions(
            catalog,
            rows,
            None,
            events,
            &mut self.account.picked,
            None,
            actions,
        );
    }
}
