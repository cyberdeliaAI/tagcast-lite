//! Add a song or album to an existing iBroadcast playlist.

use std::{sync::Arc, thread};

use eframe::egui::{self, RichText, Ui};
use tagcast_player::{
    CancellationToken, Failure, Result,
    account::{
        Session, fold,
        playlist_edit::{Outcome, PlaylistAccess, Target, missing_tracks},
    },
};

use super::{
    Action, App, Message, Source,
    catalog::{Catalog, artist_label, count},
    theme::{self, Size, strong},
};

pub(super) const ADD_TO_PLAYLIST: &str = "Add to playlist…";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    Song(u64),
    Album(u64),
}

impl Selection {
    fn indices(self, catalog: &Catalog) -> Option<&[usize]> {
        match self {
            Self::Song(id) => catalog.by_id.get(&id).map(std::slice::from_ref),
            Self::Album(id) => catalog
                .album_index
                .get(&id)
                .map(|&index| catalog.albums[index].tracks.as_slice()),
        }
    }

    fn label(self, catalog: &Catalog, track_count: usize) -> Option<String> {
        match self {
            Self::Song(id) => {
                let song = catalog.track(catalog.track_index(id)?);
                Some(format!("{} · {}", song.title, artist_label(&song.artist)))
            }
            Self::Album(id) => {
                let album = &catalog.albums[*catalog.album_index.get(&id)?];
                Some(format!(
                    "{} · {} · {}",
                    album.name,
                    artist_label(&album.artist),
                    count(track_count, "song", "songs"),
                ))
            }
        }
    }
}

pub enum Intent {
    Authorize,
    Add(u64),
    Close,
    Disable,
}

pub(super) enum Reply {
    Code(String, String),
    Authorized(Result<PlaylistAccess>),
    Added(Result<Outcome>),
}

#[derive(Default)]
pub(super) struct Panel {
    dialog: Option<Dialog>,
    access: Option<Arc<PlaylistAccess>>,
    session: Session,
    attempt: u64,
}

struct Dialog {
    source: Selection,
    label: String,
    tracks: Vec<u64>,
    owner: String,
    query: String,
    selected: Option<u64>,
    work: Work,
    feedback: Option<String>,
}

enum Work {
    Idle,
    Authorizing {
        stop: CancellationToken,
        code: Option<(String, String)>,
    },
    Saving,
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.reset();
    }
}

impl Panel {
    pub fn reset(&mut self) {
        self.disable();
        self.dialog = None;
    }

    fn disable(&mut self) {
        self.session.close();
        self.access = None;
        self.attempt = self.attempt.wrapping_add(1);
        if let Some(dialog) = &mut self.dialog {
            if let Work::Authorizing { stop, .. } = &dialog.work {
                stop.cancel();
            }
            dialog.work = Work::Idle;
        }
    }

    pub fn is_open(&self) -> bool {
        self.dialog.is_some()
    }

    pub fn saving(&self) -> bool {
        self.dialog
            .as_ref()
            .is_some_and(|dialog| matches!(dialog.work, Work::Saving))
    }

    pub fn enabled(&self) -> bool {
        self.access.is_some()
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        catalog: &Catalog,
        loading: bool,
        actions: &mut Vec<Action>,
    ) {
        let Some(dialog) = &mut self.dialog else {
            return;
        };
        let colors = theme::colors(ctx);
        let width = ctx.content_rect().width().min(490.0) - 48.0;
        let modal = egui::Modal::new(egui::Id::unique("add-to-playlist"))
            .frame(
                egui::Frame::new()
                    .fill(colors.surface)
                    .corner_radius(12)
                    .inner_margin(22)
                    .stroke(egui::Stroke::new(1.0, colors.line)),
            )
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.label(RichText::new("Add to playlist").font(strong(Size::HEADING)));
                ui.label(RichText::new(&dialog.label).color(colors.muted));
                ui.add_space(10.0);
                if let Some(feedback) = &dialog.feedback {
                    ui.label(RichText::new(feedback).color(colors.warn));
                    ui.add_space(6.0);
                }
                match &dialog.work {
                    Work::Authorizing { code, .. } => {
                        if let Some((uri, code)) = code {
                            ui.label("Open iBroadcast and approve library write access using the same account.");
                            ui.label(RichText::new(code).font(strong(Size::DISPLAY)));
                            ui.horizontal(|ui| {
                                if theme::pill(ui, None, "Open iBroadcast", true).clicked() {
                                    ctx.open_url(egui::OpenUrl::new_tab(uri));
                                }
                                if theme::pill(ui, None, "Copy code", false).clicked() {
                                    ctx.copy_text(code.clone());
                                }
                            });
                        }
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Waiting for iBroadcast approval…");
                        });
                    }
                    Work::Saving => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(match dialog.source {
                                Selection::Song(_) => "Checking the playlist and adding the song…",
                                Selection::Album(_) => "Checking the playlist and adding the album…",
                            });
                        });
                    }
                    Work::Idle if !dialog.still_available(catalog) => {
                        ui.label("The selection changed. Open Add to playlist again.");
                    }
                    Work::Idle if self.access.is_some() => {
                        dialog.choose(ui, catalog, loading, actions);
                    }
                    Work::Idle => {
                        ui.label(
                            "To add songs to playlists, approve library write access in iBroadcast. \
                             Lite uses it only to add songs during this session.",
                        );
                        if theme::pill(ui, None, "Enable playlist editing", true).clicked() {
                            actions.push(Action::PlaylistEdit(Intent::Authorize));
                        }
                    }
                }
                if !matches!(dialog.work, Work::Saving) {
                    ui.add_space(8.0);
                    if ui.button("Cancel").clicked() {
                        actions.push(Action::PlaylistEdit(Intent::Close));
                    }
                }
            });
        if !self.saving() && modal.should_close() {
            actions.push(Action::PlaylistEdit(Intent::Close));
        }
    }
}

impl Dialog {
    fn still_available(&self, catalog: &Catalog) -> bool {
        self.owner == catalog.library.owner
            && self.source.indices(catalog).is_some_and(|indices| {
                indices
                    .iter()
                    .map(|&index| catalog.track(index).id)
                    .eq(self.tracks.iter().copied())
            })
    }

    fn choose(&mut self, ui: &mut Ui, catalog: &Catalog, loading: bool, actions: &mut Vec<Action>) {
        if loading {
            ui.label("Updating the library…");
            return;
        }
        let playlists = &catalog.library.playlists;
        if !playlists.iter().any(|playlist| playlist.editable) {
            ui.label("No editable playlists. Create a playlist in iBroadcast first.");
            return;
        }
        let search = theme::search_field(
            ui,
            &mut self.query,
            "Search playlists",
            "add-to-playlist-search",
            ui.available_width(),
        );
        if search.changed() {
            self.selected = None;
        }
        let filter = fold(self.query.trim());
        let choices = playlists
            .iter()
            .filter(|playlist| {
                playlist.editable && (filter.is_empty() || fold(&playlist.title).contains(&filter))
            })
            .collect::<Vec<_>>();
        if choices.is_empty() {
            ui.label("No playlists match your search.");
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("add-to-playlist-choices")
            .max_height(200.0)
            .show_rows(ui, 28.0, choices.len(), |ui, range| {
                for index in range {
                    let playlist = choices[index];
                    ui.push_id(playlist.id, |ui| {
                        let already = missing_tracks(&self.tracks, playlist.tracks.iter().copied())
                            .is_empty();
                        let selected = self.selected == Some(playlist.id);
                        let label = if already {
                            format!("{} · Already added", playlist.title)
                        } else {
                            playlist.title.clone()
                        };
                        let choice = egui::Button::selectable(selected, &label)
                            .min_size(egui::vec2(ui.available_width(), 28.0))
                            .truncate();
                        if ui
                            .add_enabled(!already, choice)
                            .on_hover_text(label)
                            .clicked()
                        {
                            self.selected = Some(playlist.id);
                        }
                    });
                }
            });
        if let Some(id) = self.selected {
            let missing = catalog
                .playlist_index(id)
                .map(|index| &playlists[index])
                .filter(|playlist| playlist.editable)
                .map_or(0, |playlist| {
                    missing_tracks(&self.tracks, playlist.tracks.iter().copied()).len()
                });
            let label = match self.source {
                Selection::Song(_) => "Add song",
                Selection::Album(_) => {
                    let already = self.tracks.len() - missing;
                    if already > 0 && missing > 0 {
                        ui.label(format!(
                            "{} to add · {} already in this playlist",
                            count(missing, "song", "songs"),
                            already,
                        ));
                    }
                    "Add album"
                }
            };
            if ui
                .add_enabled(missing > 0, egui::Button::new(label))
                .clicked()
            {
                actions.push(Action::PlaylistEdit(Intent::Add(id)));
            }
        }
    }
}

impl App {
    pub(super) fn playlist_action_available(&self) -> bool {
        matches!(self.source, Some(Source::Account(_)))
            && self
                .catalog
                .as_ref()
                .is_some_and(|catalog| !catalog.library.owner.is_empty())
    }

    pub(super) fn open_playlist_edit(&mut self, source: Selection) {
        if self.playlists.is_open() || !self.playlist_action_available() {
            return;
        }
        let Some(catalog) = &self.catalog else { return };
        let Some(indices) = source
            .indices(catalog)
            .filter(|indices| !indices.is_empty())
        else {
            return;
        };
        let Some(label) = source.label(catalog, indices.len()) else {
            return;
        };
        let tracks = indices
            .iter()
            .map(|&index| catalog.track(index).id)
            .collect();
        let owner = catalog.library.owner.clone();
        if self
            .playlists
            .access
            .as_ref()
            .is_some_and(|access| !access.belongs_to(&owner))
        {
            self.playlists.disable();
        }
        self.playlists.dialog = Some(Dialog {
            source,
            label,
            tracks,
            owner,
            query: String::new(),
            selected: None,
            work: Work::Idle,
            feedback: None,
        });
    }

    pub(super) fn playlist_intent(&mut self, intent: Intent) {
        if self.playlists.saving() {
            return;
        }
        if matches!(intent, Intent::Add(_))
            && (self.install_after_save || self.updates.phase == super::updates::Phase::Installing)
        {
            self.notify("The update needs to finish before adding songs to a playlist");
            return;
        }
        match intent {
            Intent::Disable => {
                self.playlists.reset();
                self.notify("Playlist editing turned off");
                return;
            }
            Intent::Close => {
                if self
                    .playlists
                    .dialog
                    .as_ref()
                    .is_some_and(|dialog| matches!(dialog.work, Work::Authorizing { .. }))
                {
                    self.playlists.disable();
                }
                self.playlists.dialog = None;
                return;
            }
            _ => {}
        }
        let (Some(Source::Account(account)), Some(catalog), Some(dialog)) =
            (&self.source, &self.catalog, &mut self.playlists.dialog)
        else {
            return;
        };
        if !matches!(dialog.work, Work::Idle) || !dialog.still_available(catalog) {
            return;
        }
        let (account, send, ctx, generation) = (
            account.clone(),
            self.send.clone(),
            self.ctx.clone(),
            self.generation,
        );
        self.playlists.attempt = self.playlists.attempt.wrapping_add(1);
        let attempt = self.playlists.attempt;
        let publish = move |reply| {
            let _ = send.send((generation, Message::PlaylistEdit(attempt, reply)));
            ctx.request_repaint();
        };
        dialog.feedback = None;
        match intent {
            Intent::Authorize if self.playlists.access.is_none() => {
                let session = Session::default();
                self.playlists.session = session.clone();
                let stop = CancellationToken::new();
                dialog.work = Work::Authorizing {
                    stop: stop.clone(),
                    code: None,
                };
                let owner = dialog.owner.clone();
                thread::spawn(move || {
                    let result =
                        PlaylistAccess::authorize(&account, &owner, session, &stop, |uri, code| {
                            publish(Reply::Code(uri.into(), code.into()));
                        });
                    publish(Reply::Authorized(result));
                });
            }
            Intent::Add(id) if self.loading.is_none() && dialog.selected == Some(id) => {
                let Some(access) = self.playlists.access.clone() else {
                    return;
                };
                let Some(playlist) = catalog
                    .playlist_index(id)
                    .map(|index| &catalog.library.playlists[index])
                    .filter(|playlist| playlist.editable)
                else {
                    return;
                };
                let target = Target::new(catalog.library.stamp(), playlist, dialog.tracks.clone());
                dialog.work = Work::Saving;
                thread::spawn(move || {
                    publish(Reply::Added(access.append(
                        &account,
                        &target,
                        &CancellationToken::new(),
                    )));
                });
            }
            _ => {}
        }
    }

    pub(super) fn playlist_reply(&mut self, attempt: u64, reply: Reply) {
        if attempt != self.playlists.attempt {
            return;
        }
        let Some(dialog) = &mut self.playlists.dialog else {
            return;
        };
        match reply {
            Reply::Code(uri, value) => {
                if let Work::Authorizing { code, .. } = &mut dialog.work {
                    *code = Some((uri, value));
                }
            }
            Reply::Authorized(result) => {
                dialog.work = Work::Idle;
                match result {
                    Ok(access) => self.playlists.access = Some(Arc::new(access)),
                    Err(error) => dialog.feedback = Some(error.to_string()),
                }
            }
            Reply::Added(result) => {
                dialog.work = Work::Idle;
                match result {
                    Ok(Outcome::Unconfirmed) => {
                        dialog.selected = None;
                        dialog.feedback = Some(
                            "Could not confirm the change. Check the refreshed playlist before trying again.".into(),
                        );
                        self.load_library(true);
                    }
                    Ok(outcome) => {
                        let message = match (dialog.source, outcome) {
                            (Selection::Song(_), Outcome::Present) => "Song added to playlist",
                            (Selection::Album(_), Outcome::Present) => "Album added to playlist",
                            (Selection::Song(_), _) => "That song is already in the playlist",
                            (Selection::Album(_), _) => {
                                "All songs from that album are already in the playlist"
                            }
                        };
                        self.playlists.dialog = None;
                        self.notify(message);
                        self.load_library(true);
                    }
                    Err(Failure::Auth) => {
                        self.playlists.disable();
                        if let Some(dialog) = &mut self.playlists.dialog {
                            dialog.feedback = Some(
                                "iBroadcast refused playlist access. Enable it again to continue."
                                    .into(),
                            );
                        }
                    }
                    Err(error) => dialog.feedback = Some(error.to_string()),
                }
            }
        }
    }
}
