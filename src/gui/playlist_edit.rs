//! Add a song or album to an existing iBroadcast playlist.

use std::{collections::HashSet, sync::Arc, thread};

use eframe::egui::{self, RichText, Ui};
use tagcast_player::{
    CancellationToken, Failure, Result,
    account::{
        Account, Session, fold,
        playlist_edit::{Outcome, PlaylistAccess, Refresh, Round, Target, missing_tracks},
    },
};

use super::{
    Action, App, Message, Source,
    catalog::{Catalog, artist_label, count},
    theme::{self, Size, strong},
};

pub(super) const ADD_TO_PLAYLIST: &str = "Add to playlist…";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    Song(u64),
    /// Several songs, in the order to add them.
    Songs(Vec<u64>),
    Album(u64),
}

impl Selection {
    /// A song that is in the queue twice is added once.
    pub fn songs(mut ids: Vec<u64>) -> Self {
        let mut seen = HashSet::new();
        ids.retain(|id| seen.insert(*id));
        match ids[..] {
            [id] => Self::Song(id),
            _ => Self::Songs(ids),
        }
    }

    /// The songs to add, or `None` when one of them left the library.
    fn tracks(&self, catalog: &Catalog) -> Option<Vec<u64>> {
        let present = |id: &u64| catalog.track_index(*id).is_some();
        match self {
            Self::Song(id) => present(id).then(|| vec![*id]),
            Self::Songs(ids) => ids.iter().all(present).then(|| ids.clone()),
            Self::Album(id) => {
                let album = &catalog.albums[*catalog.album_index.get(id)?];
                let tracks = album.tracks.iter();
                Some(tracks.map(|&index| catalog.track(index).id).collect())
            }
        }
    }

    /// What is added, in a sentence or on the button.
    fn noun(&self) -> String {
        match self {
            Self::Song(_) => "song".into(),
            Self::Songs(ids) => count(ids.len(), "song", "songs"),
            Self::Album(_) => "album".into(),
        }
    }

    fn label(&self, catalog: &Catalog, track_count: usize) -> Option<String> {
        match self {
            Self::Song(id) => {
                let song = catalog.track(catalog.track_index(*id)?);
                Some(format!("{} · {}", song.title, artist_label(&song.artist)))
            }
            Self::Songs(_) => Some(self.noun()),
            Self::Album(id) => {
                let album = &catalog.albums[*catalog.album_index.get(id)?];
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
    Add,
    Close,
    Disable,
}

pub(super) enum Reply {
    Code(String, String),
    Authorized(Result<PlaylistAccess>),
    Added(Result<Outcome>, Refresh),
    BatchAdded(Vec<PlaylistResult>, Refresh),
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
    selected: Vec<u64>,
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
    Finished(Vec<PlaylistResult>),
}

pub(super) struct PlaylistResult {
    title: String,
    outcome: Option<Result<Outcome>>,
}

impl PlaylistResult {
    fn status(&self) -> String {
        match &self.outcome {
            Some(Ok(Outcome::Present)) => "Added".into(),
            Some(Ok(Outcome::AlreadyPresent)) => "Already added".into(),
            Some(Ok(Outcome::Unconfirmed)) => {
                "Could not confirm. Check the refreshed playlist.".into()
            }
            Some(Err(Failure::PlaylistAuth)) => "Playlist approval needed".into(),
            Some(Err(error)) => error.to_string(),
            None => "Not attempted".into(),
        }
    }
}

fn append_batch<T>(
    targets: Vec<(String, T)>,
    mut append: impl FnMut(&T) -> Result<Outcome>,
) -> Vec<PlaylistResult> {
    let mut stopped = false;
    targets
        .into_iter()
        .map(|(title, target)| {
            let outcome = (!stopped).then(|| append(&target));
            stopped |= match &outcome {
                Some(Ok(Outcome::Unconfirmed)) => true,
                Some(Err(error)) => {
                    error.temporary()
                        || matches!(
                            error,
                            Failure::Auth
                                | Failure::PlaylistAuth
                                | Failure::Cancelled
                                | Failure::Security
                        )
                }
                _ => false,
            };
            PlaylistResult { title, outcome }
        })
        .collect()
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
        self.access.as_ref().is_some_and(|access| access.enabled())
    }

    pub fn activate(&mut self, account: &Arc<Account>, owner: &str) {
        let session = Session::default();
        if let Some(access) = PlaylistAccess::for_account(account, owner, session.clone()) {
            self.session = session;
            self.access = Some(Arc::new(access));
        }
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        catalog: &Catalog,
        loading: bool,
        actions: &mut Vec<Action>,
    ) {
        let enabled = self.enabled();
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
                            let playlists = if dialog.selected.len() > 1 { "selected playlists" } else { "playlist" };
                            let noun = dialog.source.noun();
                            ui.label(format!("Checking the {playlists} and adding the {noun}…"));
                        });
                    }
                    Work::Finished(results) => {
                        egui::ScrollArea::vertical()
                            .id_salt("add-to-playlist-results")
                            .auto_shrink([false, true])
                            .max_height(240.0)
                            .show(ui, |ui| {
                                for result in results {
                                    ui.label(format!("{} · {}", result.title, result.status()));
                                }
                            });
                    }
                    Work::Idle if !dialog.still_available(catalog) => {
                        ui.label("The selection changed. Open Add to playlist again.");
                    }
                    Work::Idle if enabled => {
                        dialog.choose(ui, catalog, loading, actions);
                    }
                    Work::Idle => {
                        ui.label(
                            "Enable playlist editing to add songs. iBroadcast asks for approval \
                             if the current account needs it.",
                        );
                        if theme::pill(ui, None, "Enable playlist editing", true).clicked() {
                            actions.push(Action::PlaylistEdit(Intent::Authorize));
                        }
                    }
                }
                if !matches!(dialog.work, Work::Saving) {
                    ui.add_space(8.0);
                    let label = if matches!(dialog.work, Work::Finished(_)) { "Done" } else { "Cancel" };
                    if ui.button(label).clicked() {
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
            && self.source.tracks(catalog).as_ref() == Some(&self.tracks)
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
        theme::search_field(
            ui,
            &mut self.query,
            "Search playlists",
            "add-to-playlist-search",
            ui.available_width(),
        );
        let filter = fold(self.query.trim());
        let choices = playlists
            .iter()
            .filter(|playlist| {
                playlist.editable && (filter.is_empty() || fold(&playlist.title).contains(&filter))
            })
            .collect::<Vec<_>>();
        if choices.is_empty() {
            ui.label("No playlists match your search.");
        }
        let multiple = !matches!(self.source, Selection::Album(_));
        egui::ScrollArea::vertical()
            .id_salt("add-to-playlist-choices")
            .auto_shrink([false, true])
            .max_height(200.0)
            .show_rows(ui, 28.0, choices.len(), |ui, range| {
                for index in range {
                    let playlist = choices[index];
                    ui.push_id(playlist.id, |ui| {
                        // The songs differ, so a shorter playlist cannot hold them all.
                        let already = playlist.tracks.len() >= self.tracks.len()
                            && missing_tracks(&self.tracks, playlist.tracks.iter().copied())
                                .is_empty();
                        let label = if already {
                            format!("{} · Already added", playlist.title)
                        } else {
                            playlist.title.clone()
                        };
                        let mut selected = self.selected.contains(&playlist.id);
                        if multiple {
                            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                            if ui
                                .add_enabled(
                                    !already || selected,
                                    egui::Checkbox::new(&mut selected, &label),
                                )
                                .on_hover_text(label)
                                .changed()
                            {
                                if selected {
                                    self.selected.push(playlist.id);
                                } else {
                                    self.selected.retain(|id| *id != playlist.id);
                                }
                            }
                        } else {
                            let choice = egui::Button::selectable(selected, &label)
                                .min_size(egui::vec2(ui.available_width(), 28.0))
                                .truncate();
                            if ui
                                .add_enabled(!already, choice)
                                .on_hover_text(label)
                                .clicked()
                            {
                                self.selected = vec![playlist.id];
                            }
                        }
                    });
                }
            });
        if !matches!(self.source, Selection::Song(_))
            && let [id] = self.selected[..]
            && let Some(playlist) = catalog.playlist_index(id).map(|index| &playlists[index])
        {
            let missing = missing_tracks(&self.tracks, playlist.tracks.iter().copied()).len();
            let already = self.tracks.len() - missing;
            if already > 0 && missing > 0 {
                ui.label(format!(
                    "{} to add · {already} already in this playlist",
                    count(missing, "song", "songs")
                ));
            }
        }
        let mut label = format!("Add {}", self.source.noun());
        if self.selected.len() > 1 {
            label += &format!(" to {} playlists", self.selected.len());
        }
        if ui
            .add_enabled(!self.selected.is_empty(), egui::Button::new(label))
            .clicked()
        {
            actions.push(Action::PlaylistEdit(Intent::Add));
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
        let Some(tracks) = source.tracks(catalog).filter(|tracks| !tracks.is_empty()) else {
            return;
        };
        let Some(label) = source.label(catalog, tracks.len()) else {
            return;
        };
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
            selected: Vec::new(),
            work: Work::Idle,
            feedback: None,
        });
    }

    pub(super) fn playlist_intent(&mut self, intent: Intent) {
        if self.playlists.saving() {
            return;
        }
        if matches!(intent, Intent::Add)
            && (self.install_after_save || self.updates.phase == super::updates::Phase::Installing)
        {
            self.notify("The update needs to finish before adding songs to a playlist");
            return;
        }
        if self.playlists.access.is_some() && !self.playlists.enabled() {
            self.playlists.disable();
        }
        match intent {
            Intent::Disable => {
                if let (Some(Source::Account(account)), Some(catalog)) =
                    (&self.source, &self.catalog)
                {
                    match PlaylistAccess::set_enabled(account, &catalog.library.owner, false) {
                        Ok(_) => {
                            self.playlists.reset();
                            self.notify("Playlist editing turned off");
                        }
                        Err(error) => self.notify(error.to_string()),
                    }
                }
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
                match PlaylistAccess::set_enabled(&account, &dialog.owner, true) {
                    Ok(true) => {
                        let owner = dialog.owner.clone();
                        self.playlists.activate(&account, &owner);
                        return;
                    }
                    Ok(false) => {}
                    Err(error) => {
                        dialog.feedback = Some(error.to_string());
                        return;
                    }
                }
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
            Intent::Add if self.loading.is_none() && !dialog.selected.is_empty() => {
                let Some(access) = self.playlists.access.clone() else {
                    return;
                };
                let targets: Option<Vec<_>> = dialog
                    .selected
                    .iter()
                    .map(|&id| {
                        let playlist = catalog
                            .playlist_index(id)
                            .map(|index| &catalog.library.playlists[index])
                            .filter(|playlist| playlist.editable)?;
                        Some((
                            playlist.title.clone(),
                            Target::new(catalog.library.stamp(), playlist, dialog.tracks.clone()),
                        ))
                    })
                    .collect();
                let Some(targets) = targets else {
                    dialog.feedback =
                        Some("A selected playlist changed. Open Add to playlist again.".into());
                    return;
                };
                dialog.work = Work::Saving;
                thread::spawn(move || {
                    let stop = CancellationToken::new();
                    let mut round = Round::default();
                    let mut append = |target: &Target| access.append(target, &mut round, &stop);
                    if let [(_, target)] = targets.as_slice() {
                        let result = append(target);
                        publish(Reply::Added(result, access.finish(round, &stop)));
                    } else {
                        let results = append_batch(targets, append);
                        publish(Reply::BatchAdded(results, access.finish(round, &stop)));
                    }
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
            Reply::BatchAdded(results, refresh) => {
                let added = results
                    .iter()
                    .any(|entry| matches!(entry.outcome, Some(Ok(_))));
                if results
                    .iter()
                    .any(|entry| matches!(entry.outcome, Some(Err(Failure::PlaylistAuth))))
                {
                    self.playlists.disable();
                }
                if let Some(dialog) = &mut self.playlists.dialog {
                    dialog.work = Work::Finished(results);
                }
                if added {
                    self.refresh_library(refresh);
                }
            }
            Reply::Added(result, refresh) => {
                dialog.work = Work::Idle;
                match result {
                    Ok(Outcome::Unconfirmed) => {
                        dialog.selected.clear();
                        dialog.feedback = Some(
                            "Could not confirm the change. Check the refreshed playlist before trying again.".into(),
                        );
                        self.refresh_library(refresh);
                    }
                    Ok(outcome) => {
                        let message = match (&dialog.source, outcome) {
                            (Selection::Song(_), Outcome::Present) => "Song added to playlist",
                            (Selection::Songs(_), Outcome::Present) => "Songs added to playlist",
                            (Selection::Album(_), Outcome::Present) => "Album added to playlist",
                            (Selection::Song(_), _) => "That song is already in the playlist",
                            (Selection::Songs(_), _) => "Those songs are already in the playlist",
                            (Selection::Album(_), _) => {
                                "All songs from that album are already in the playlist"
                            }
                        };
                        self.playlists.dialog = None;
                        self.notify(message);
                        self.refresh_library(refresh);
                    }
                    Err(error @ Failure::PlaylistAuth) => {
                        self.playlists.disable();
                        if let Some(dialog) = &mut self.playlists.dialog {
                            dialog.feedback = Some(error.to_string());
                        }
                    }
                    Err(error) => dialog.feedback = Some(error.to_string()),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_playlist_scrollbar_stays_at_the_right_edge_with_short_names() {
        use tagcast_player::account::{Library, Playlist};

        let mut library = Library::default();
        library.playlists = (1..=12)
            .map(|id| Playlist {
                id,
                artwork: 0,
                title: format!("Mix {id}"),
                description: String::new(),
                tracks: Vec::new(),
                folder: false,
                editable: true,
            })
            .collect();
        let catalog = Catalog::with_ignore_the(library, false);
        let mut dialog = Dialog {
            source: Selection::Song(42),
            label: "Track".into(),
            tracks: vec![42],
            owner: "1".into(),
            query: String::new(),
            selected: Vec::new(),
            work: Work::Idle,
            feedback: None,
        };
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.enable_accesskit();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let mut right = 0.0;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(440.0, 330.0),
                )),
                ..Default::default()
            },
            |ui| {
                ui.set_width(400.0);
                right = ui.available_rect_before_wrap().right();
                dialog.choose(ui, &catalog, false, &mut Vec::new());
            },
        );
        output.textures_delta.clear();
        let scrollbar = output
            .platform_output
            .accesskit_update
            .unwrap()
            .nodes
            .into_iter()
            .find_map(|(_, node)| {
                (node.role() == egui::accesskit::Role::ScrollBar)
                    .then(|| node.bounds())
                    .flatten()
            })
            .expect("a long list displays a scrollbar");
        assert!(
            (scrollbar.x1 as f32 - right).abs() <= 16.0,
            "{scrollbar:?} vs {right}"
        );
    }

    #[test]
    fn several_songs_are_added_in_order_while_all_are_in_the_library() {
        let library = |ids: &[u64]| {
            let tracks: serde_json::Map<_, _> = ids
                .iter()
                .map(|id| {
                    let file = format!("/128/a/{id}");
                    let track = serde_json::json!({"title": format!("Song {id}"), "file": file});
                    (id.to_string(), track)
                })
                .collect();
            let data = serde_json::json!({
                "library": {"artists": {}, "albums": {}, "tracks": tracks}
            });
            let library = tagcast_player::account::Library::parse(&data).unwrap();
            Catalog::with_ignore_the(library, false)
        };
        let catalog = library(&[1, 2, 3]);
        let songs = Selection::songs(vec![3, 1]);
        assert_eq!(songs.tracks(&catalog), Some(vec![3, 1]));
        assert_eq!(songs.label(&catalog, 2).as_deref(), Some("2 songs"));
        assert_eq!(songs.tracks(&library(&[1, 2])), None, "song 3 is gone");
        assert_eq!(Selection::songs(vec![3, 1, 3]), songs, "each song once");
        assert_eq!(Selection::songs(vec![2, 2]), Selection::Song(2));
    }

    #[test]
    fn a_batch_reports_each_list_and_never_retries_uncertain_writes() {
        let mut attempted = Vec::new();
        let results = append_batch(
            ["First", "Already there", "Changed", "Uncertain", "Later"]
                .into_iter()
                .enumerate()
                .map(|(index, title)| (title.to_owned(), index))
                .collect(),
            |&index| {
                attempted.push(index);
                match index {
                    0 => Ok(Outcome::Present),
                    1 => Ok(Outcome::AlreadyPresent),
                    2 => Err(Failure::Invalid("The playlist changed")),
                    _ => Ok(Outcome::Unconfirmed),
                }
            },
        );
        assert_eq!(attempted, [0, 1, 2, 3]);
        assert_eq!(results[0].status(), "Added");
        assert_eq!(results[1].status(), "Already added");
        assert_eq!(results[2].status(), "The playlist changed");
        assert_eq!(results[4].status(), "Not attempted");
    }
}
