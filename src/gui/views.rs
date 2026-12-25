//! Sidebar, pages and the now-playing bar. Each has its own file; what they share is here.

mod album_grid;
mod albums;
pub(super) mod artist;
mod artists;
mod browse;
mod home;
mod player_bar;
mod playlists;
mod queue;
mod search;
mod sidebar;
mod song_list;
mod songs;

use std::{collections::BTreeMap, sync::Arc};

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, Id, Layout, Rangef, Rect, RichText,
    Sense, Stroke, Ui, UiBuilder, Vec2, pos2, vec2,
};
use tagcast_player::{
    APP_NAME, Failure,
    account::{Playlist, Track, fold},
    audio::Phase,
    transport::{Quality, Route},
};

use super::{
    Action, App, BrowseAlbumRows, Collection, Page, Repeat,
    artwork::{ArtSize, Artwork},
    catalog::{
        self, AlbumSort, Artist, ArtistRole, ArtistSort, BrowseGroup, BrowseKind, BrowseSort,
        Catalog, DiscSection, GroupSummary, SongSort, count, format_length, format_time,
    },
    grid::{self, CoverSize},
    picked::{self, Listed, Pick, Picked, Together},
    playlist_edit::{ADD_TO_PLAYLIST, Selection},
    quality_label,
    theme::{self, Icon, Size, clipped, paint_icon, regular, strong},
};

pub(super) use player_bar::{
    format_name, play_button, playback_details, playback_interruption, recovery_details,
    recovery_options,
};
pub(super) use search::SearchTab;
pub(super) use sidebar::{TOOLBAR, TOOLBAR_START, TOOLBAR_WITH_SEARCH, WINDOW_BUTTONS, nav_item};
pub(super) use song_list::{ColumnPrefs, SongFilter};

use album_grid::*;
use artists::*;
use player_bar::*;
use playlists::*;
use search::*;
use sidebar::*;
use song_list::*;

/// Height of the title row at the top of a page.
const HEADER: f32 = 34.0;

/// Space between the sidebar and the page content.
pub(super) const PAGE_GUTTER: f32 = 26.0;

/// Reserves the title row. Pages whose subtitle depends on the filters below
/// it reserve first and fill the row with [`page_header_in`] afterwards.
fn header_slot(ui: &mut Ui) -> Rect {
    let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEADER), Sense::hover());
    ui.add_space(12.0);
    slot
}

/// The title row of a page: the title, a quieter subtitle on the same
/// baseline, and the page's own controls against the right edge.
fn page_header(ui: &mut Ui, title: &str, subtitle: &str, controls: impl FnOnce(&mut Ui)) {
    let slot = header_slot(ui);
    page_header_in(ui, slot, title, subtitle, controls);
}

fn page_header_in(
    ui: &mut Ui,
    slot: Rect,
    title: &str,
    subtitle: &str,
    controls: impl FnOnce(&mut Ui),
) {
    let colors = theme::colors(ui.ctx());
    let mut side = ui.new_child(
        UiBuilder::new()
            .id_salt("page-controls")
            .max_rect(slot)
            .layout(Layout::right_to_left(Align::Center)),
    );
    controls(&mut side);
    let used = side.min_rect();
    let right = if used.width() > 0.0 {
        used.left() - 16.0
    } else {
        slot.right()
    };
    let (text, width) = (title, (right - slot.left()).max(8.0));
    let title = theme::line(ui.painter(), text, strong(Size::TITLE), colors.text, width);
    let top = slot.center().y - title.size().y / 2.0;
    let title = label_at(ui, "page-title", pos2(slot.left(), top), title);
    theme::full_text(ui, title, text, strong(Size::TITLE), width);
    let left = title.right() + 12.0;
    if !subtitle.is_empty() && right - left > 40.0 {
        let subtitle = theme::line(
            ui.painter(),
            subtitle,
            regular(Size::BODY),
            colors.muted,
            right - left,
        );
        let drop = Size::ASCENT * (Size::TITLE - Size::BODY);
        label_at(ui, "page-subtitle", pos2(left, top + drop), subtitle);
    }
}

/// Places laid-out text as a label, so that assistive technology can read it.
fn label_at(ui: &mut Ui, salt: &str, pos: egui::Pos2, text: Arc<egui::Galley>) -> Rect {
    let rect = Rect::from_min_size(pos, text.size());
    ui.new_child(
        UiBuilder::new()
            .id_salt(salt)
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    )
    .add(egui::Label::new(text));
    rect
}

/// The top of an album, playlist or artist page.
struct CollectionHeader<'a> {
    eyebrow: &'a str,
    title: &'a str,
    favourite_artist: Option<bool>,
    /// A link under the title, such as the album artist.
    link: Option<&'a str>,
    meta: &'a str,
    description: &'a str,
}

#[derive(Default)]
struct HeaderClicks {
    artist_link: bool,
    favourite: bool,
}

/// The artwork and heading stay in place while the collection content changes.
fn collection_header(
    ui: &mut Ui,
    header: CollectionHeader,
    cover: impl FnOnce(&mut Ui, Rect),
    chips: impl FnOnce(&mut Ui),
    buttons: impl FnOnce(&mut Ui),
) -> HeaderClicks {
    let colors = theme::colors(ui.ctx());
    let size = (ui.available_height() * 0.32)
        .clamp(120.0, 220.0)
        .min((ui.available_width() * 0.3).max(96.0));
    let mut clicks = HeaderClicks::default();
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
        cover(ui, rect);
        ui.add_space(22.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let width = ui.available_width().max(40.0);
            ui.label(
                RichText::new(header.eyebrow)
                    .font(strong(Size::MICRO))
                    .color(colors.faint),
            );
            let font = if size >= 180.0 {
                strong(Size::HERO)
            } else {
                strong(Size::TITLE)
            };
            let draw_title = |ui: &mut Ui, width| {
                let title = theme::lines(ui.painter(), header.title, font, colors.text, width, 2);
                let cut = title.elided;
                let (slot, response) = ui.allocate_exact_size(title.size(), Sense::hover());
                label_at(ui, "collection-title", slot.min, title);
                if cut {
                    response.on_hover_text(header.title);
                }
            };
            if let Some(saved) = header.favourite_artist {
                ui.horizontal(|ui| {
                    let star = 30.0;
                    draw_title(ui, (width - star - ui.spacing().item_spacing.x).max(1.0));
                    let tip = if saved {
                        "Remove favourite album artist"
                    } else {
                        "Add favourite album artist"
                    };
                    clicks.favourite =
                        theme::icon_button(ui, Icon::Star(saved), star, colors.accent_text, tip)
                            .clicked();
                });
            } else {
                draw_title(ui, width);
            }
            if let Some(link) = header.link {
                let response = ui.add(
                    egui::Label::new(
                        RichText::new(link)
                            .font(strong(Size::LEAD))
                            .color(colors.accent_text),
                    )
                    .truncate()
                    .sense(Sense::click()),
                );
                if response.hovered() {
                    ui.painter().hline(
                        response.rect.x_range(),
                        response.rect.bottom(),
                        Stroke::new(1.0, colors.accent_text),
                    );
                }
                clicks.artist_link = response.on_hover_cursor(CursorIcon::PointingHand).clicked();
            }
            if !header.meta.is_empty() {
                ui.add(
                    egui::Label::new(
                        RichText::new(header.meta)
                            .font(regular(Size::BODY))
                            .color(colors.muted),
                    )
                    .truncate(),
                );
            }
            if !header.description.is_empty() {
                let text = theme::lines(
                    ui.painter(),
                    header.description,
                    regular(Size::SMALL),
                    colors.muted,
                    width,
                    2,
                );
                let cut = text.elided;
                let (slot, response) = ui.allocate_exact_size(text.size(), Sense::hover());
                label_at(ui, "collection-description", slot.min, text);
                if cut {
                    response.on_hover_text(header.description);
                }
            }
            chips(ui);
            // The buttons line up with the cover's lower edge when the text fits.
            let space = rect.bottom() - theme::PILL_HEIGHT - ui.next_widget_position().y;
            ui.add_space(space.max(8.0));
            ui.horizontal(buttons);
        });
    });
    clicks
}

enum CollectionOptions<'a> {
    Plain,
    Album {
        saved: bool,
        id: u64,
        playlist_action: bool,
    },
    Artist(&'a Catalog, &'a catalog::ArtistCredits),
}

/// Play, Shuffle, an optional favourite star, and More with the queue commands.
fn collection_buttons(
    ui: &mut Ui,
    tracks: &[usize],
    options: CollectionOptions<'_>,
    actions: &mut Vec<Action>,
) {
    let colors = theme::colors(ui.ctx());
    ui.add_enabled_ui(!tracks.is_empty(), |ui| {
        if theme::pill(ui, Some(Icon::Play), "Play", true).clicked() {
            actions.push(Action::Play {
                tracks: tracks.to_vec(),
                start: Some(0),
                shuffle: Some(false),
            });
        }
        if theme::pill(ui, Some(Icon::Shuffle), "Shuffle", false).clicked() {
            actions.push(Action::Play {
                tracks: tracks.to_vec(),
                start: None,
                shuffle: Some(true),
            });
        }
        let album_play =
            |catalog: &Catalog, credits: &catalog::ArtistCredits, shuffle| Action::Play {
                tracks: catalog.artist_album_tracks(credits, shuffle),
                start: Some(0),
                shuffle: Some(false),
            };
        // Keep the command in More when the compact header cannot fit another pill.
        let show_album_shuffle = ui.available_width() >= 195.0;
        if let CollectionOptions::Artist(catalog, credits) = options
            && show_album_shuffle
            && theme::pill(ui, Some(Icon::Shuffle), "Shuffle albums", false)
                .on_hover_text("Shuffle the albums and keep each album in disc and track order")
                .clicked()
        {
            actions.push(album_play(catalog, credits, true));
        }
        if let CollectionOptions::Album { saved, id, .. } = options {
            let (color, tip) = if saved {
                (
                    colors.accent_text,
                    "Remove from Favourites on this computer",
                )
            } else {
                (colors.muted, "Add to Favourites on this computer")
            };
            let star = theme::icon_button(ui, Icon::Star(saved), theme::PILL_HEIGHT, color, tip);
            star.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Button, true, saved, "Favourite")
            });
            if star.clicked() {
                actions.push(Action::ToggleFavourite(id));
            }
        }
        let more = theme::icon_button(ui, Icon::More, theme::PILL_HEIGHT, colors.muted, "More");
        egui::Popup::menu(&more).show(|ui| {
            if let CollectionOptions::Artist(catalog, credits) = options {
                if !show_album_shuffle && ui.button("Shuffle albums").clicked() {
                    actions.push(album_play(catalog, credits, true));
                    ui.close();
                }
                if ui.button("Play in release order").clicked() {
                    actions.push(album_play(catalog, credits, false));
                    ui.close();
                }
                ui.separator();
            }
            queue_commands(ui, tracks, actions);
            if let CollectionOptions::Album {
                id,
                playlist_action: true,
                ..
            } = options
                && ui.button(ADD_TO_PLAYLIST).clicked()
            {
                actions.push(Action::OpenPlaylistEdit(Selection::Album(id)));
                ui.close();
            }
        });
    });
}

/// The Play next and Add to queue menu under a More button.
fn queue_commands(ui: &mut Ui, tracks: &[usize], actions: &mut Vec<Action>) {
    ui.set_min_width(170.0);
    if ui.button("Play next").clicked() {
        actions.push(Action::Enqueue {
            tracks: tracks.to_vec(),
            next: true,
        });
        ui.close();
    }
    if ui.button("Add to queue").clicked() {
        actions.push(Action::Enqueue {
            tracks: tracks.to_vec(),
            next: false,
        });
        ui.close();
    }
}

/// Play, Shuffle and a menu with the queue commands. `rtl` is for right-to-left layouts.
fn play_buttons(ui: &mut Ui, tracks: &[usize], actions: &mut Vec<Action>, rtl: bool) {
    play_buttons_with_labels(ui, tracks, actions, rtl, ["Play", "Shuffle"]);
}

fn play_buttons_with_labels(
    ui: &mut Ui,
    tracks: &[usize],
    actions: &mut Vec<Action>,
    rtl: bool,
    labels: [&str; 2],
) {
    play_buttons_with_menu(ui, tracks, actions, rtl, labels, |_| {});
}

/// `extra` adds its own commands under the queue commands in the menu.
fn play_buttons_with_menu(
    ui: &mut Ui,
    tracks: &[usize],
    actions: &mut Vec<Action>,
    rtl: bool,
    labels: [&str; 2],
    extra: impl FnOnce(&mut Ui),
) {
    let colors = theme::colors(ui.ctx());
    let enabled = !tracks.is_empty();
    ui.add_enabled_ui(enabled, |ui| {
        let mut order = [0, 1, 2];
        if rtl {
            order.reverse();
        }
        let mut more = None;
        for item in order {
            match item {
                0 => {
                    if theme::pill(ui, Some(Icon::Play), labels[0], true).clicked() {
                        actions.push(Action::Play {
                            tracks: tracks.to_vec(),
                            start: Some(0),
                            shuffle: Some(false),
                        });
                    }
                }
                1 => {
                    if theme::pill(ui, Some(Icon::Shuffle), labels[1], false).clicked() {
                        actions.push(Action::Play {
                            tracks: tracks.to_vec(),
                            start: None,
                            shuffle: Some(true),
                        });
                    }
                }
                _ => {
                    more = Some(theme::icon_button(
                        ui,
                        Icon::More,
                        34.0,
                        colors.muted,
                        "More",
                    ))
                }
            }
        }
        let Some(more) = more else { return };
        egui::Popup::menu(&more).show(|ui| {
            queue_commands(ui, tracks, actions);
            extra(ui);
        });
    });
}

fn centered_message(ui: &mut Ui, spinner: bool, title: &str, body: &str) {
    let colors = theme::colors(ui.ctx());
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.32).max(20.0));
        if spinner {
            ui.add(egui::Spinner::new().size(28.0).color(colors.accent_text));
            ui.add_space(10.0);
        }
        ui.label(
            RichText::new(title)
                .font(strong(Size::HEADING))
                .color(colors.text),
        );
        if !body.is_empty() {
            ui.add_space(2.0);
            ui.label(RichText::new(body).color(colors.muted));
        }
        ui.add_space(12.0);
    });
}

fn play_buttons_reversed(ui: &mut Ui, tracks: &[usize], actions: &mut Vec<Action>) {
    play_buttons(ui, tracks, actions, true);
}

/// A small uppercase label over a group, like NOW PLAYING.
fn eyebrow(ui: &mut Ui, text: &str) {
    let colors = theme::colors(ui.ctx());
    ui.label(
        RichText::new(text)
            .font(strong(Size::MICRO))
            .color(colors.faint),
    );
}

impl App {
    fn playing_album(&self) -> Option<u64> {
        let track = &self.queue.current_entry()?.track;
        Some(self.catalog.as_ref()?.album_of(track)?.id)
    }

    pub(super) fn now(&self) -> (Option<u64>, bool) {
        let snapshot = self.player.output.snapshot();
        let playing = matches!(
            snapshot.phase,
            Phase::Playing | Phase::Buffering | Phase::Recovering
        ) && !snapshot.paused;
        (self.queue.current_entry().map(|e| e.track.id), playing)
    }

    pub(super) fn main(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        if self.catalog.is_none() {
            match &self.account.library_error {
                Some(error) => {
                    let auth = *error == Failure::Auth;
                    centered_message(ui, false, "Could not load your library", &error.to_string());
                    ui.vertical_centered(|ui| {
                        ui.horizontal(|ui| {
                            let width = if auth { 250.0 } else { 104.0 };
                            ui.add_space((ui.available_width() - width).max(0.0) / 2.0);
                            if theme::pill(ui, None, "Try again", true).clicked() {
                                actions.push(Action::Reload);
                            }
                            if auth && theme::pill(ui, None, "Sign in again", false).clicked() {
                                actions.push(Action::SignOut);
                            }
                        });
                    });
                }
                None => {
                    centered_message(
                        ui,
                        true,
                        "Loading your library…",
                        "The first load can take a moment. After that it opens from a local copy.",
                    );
                }
            }
            return;
        }
        if matches!(
            self.account.page,
            Page::Album(_)
                | Page::Artist(..)
                | Page::Playlist(_)
                | Page::BrowseAlbums(_)
                | Page::Background(_)
                | Page::NewMix
                | Page::Mix(_)
        ) {
            if let Some(origin) = self.account.history.last() {
                let label = if origin.now_open {
                    "Now playing".to_owned()
                } else {
                    self.origin_label(&origin.page)
                };
                if ui.link(format!("‹  {label}")).clicked() {
                    actions.push(Action::Back);
                }
                ui.add_space(4.0);
            } else if matches!(self.account.page, Page::Album(_)) && ui.link("‹  Albums").clicked()
            {
                actions.push(Action::Show(Page::Albums));
            } else if matches!(self.account.page, Page::Playlist(_))
                && ui.link("‹  Playlists").clicked()
            {
                actions.push(Action::Show(Page::Playlists));
            }
        }
        match self.account.page.clone() {
            Page::Background(subject) => {
                self.discovery
                    .background(ui, &subject, self.settings.background_info, actions)
            }
            Page::Home => self.home_page(ui, actions),
            Page::NewMix => self.new_mix_page(ui, actions),
            Page::Mix(name) => self.mix_page(ui, &name, actions),
            Page::Songs => self.songs_page(ui, actions),
            Page::Albums => self.albums_page(ui, None, actions),
            Page::Artists(role) => {
                ui.push_id(role, |ui| self.artists_page(ui, role, actions));
            }
            Page::Album(id) => self.album_page(ui, id, actions),
            Page::Artist(role, key) => {
                ui.push_id((role, &key), |ui| self.artist_page(ui, role, &key, actions));
            }
            Page::Playlists => self.playlists_page(ui, actions),
            Page::Playlist(index) => self.playlist_page(ui, index, actions),
            Page::Queue => self.queue_page(ui, actions),
            Page::Search => self.search_page(ui, actions),
            Page::Browse => self.browse_page(ui, actions),
            Page::BrowseAlbums(group) => self.albums_page(ui, Some(&group), actions),
            Page::Collection(collection) => self.collection_page(ui, collection, actions),
        }
    }

    fn origin_label(&self, page: &Page) -> String {
        let catalog = self.catalog.as_ref().unwrap();
        match page {
            Page::Home => "Home".into(),
            Page::NewMix => "New mix".into(),
            Page::Mix(name) => name.clone(),
            Page::Songs => "Songs".into(),
            Page::Albums => "Albums".into(),
            Page::Artists(_) => "Artists".into(),
            Page::Artist(role, key) => catalog
                .artist_by_key(key, *role)
                .map_or("Artist", |a| &a.name)
                .into(),
            Page::Playlists => "Playlists".into(),
            Page::Playlist(i) => catalog
                .library
                .playlists
                .get(*i)
                .map_or("Playlist", |p| &p.title)
                .into(),
            Page::Album(id) => catalog
                .album_index
                .get(id)
                .map_or("Album", |&i| &catalog.albums[i].name)
                .into(),
            Page::Browse => "Browse".into(),
            Page::BrowseAlbums(group) => match group {
                BrowseGroup::Compilations => "Compilations".into(),
                BrowseGroup::Genre(s) | BrowseGroup::Tag(s) => format!("Browse › {s}"),
                BrowseGroup::Year(y) => format!("Browse › {y}"),
            },
            Page::Queue => "Queue".into(),
            Page::Search => "Search results".into(),
            Page::Collection(Collection::Favourites) => "Favourites".into(),
            Page::Collection(Collection::Recent) => "Recently played".into(),
            Page::Background(_) => "Background".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws a header in a 640-point page and returns its named parts.
    fn parts(title: &str, subtitle: &str, button: bool) -> Vec<(String, Rect)> {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.enable_accesskit();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 200.0))),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            page_header(ui, title, subtitle, |ui| {
                if button {
                    let _ = ui.button("Play");
                }
            });
        });
        output.textures_delta.clear();
        output
            .platform_output
            .accesskit_update
            .into_iter()
            .flat_map(|update| update.nodes)
            .filter_map(|(_, node)| {
                let bounds = node.bounds()?;
                let rect = Rect::from_min_max(
                    pos2(bounds.x0 as f32, bounds.y0 as f32),
                    pos2(bounds.x1 as f32, bounds.y1 as f32),
                );
                Some((node.label().or(node.value())?.to_owned(), rect))
            })
            .collect()
    }

    fn part(parts: &[(String, Rect)], start: &str) -> Option<Rect> {
        let found = parts.iter().find(|(name, _)| name.starts_with(start));
        found.map(|(_, rect)| *rect)
    }

    #[test]
    fn title_and_subtitle_share_a_baseline_at_the_page_edge() {
        let parts = parts("Albums", "12 albums", false);
        let title = part(&parts, "Albums").unwrap();
        let subtitle = part(&parts, "12 albums").unwrap();
        assert!(title.left() < 1.0);
        assert!(subtitle.left() > title.right());
        let baseline = |rect: Rect, size: f32| rect.top() + Size::ASCENT * size;
        let gap = baseline(title, Size::TITLE) - baseline(subtitle, Size::BODY);
        assert!(gap.abs() < 0.5, "baselines differ by {gap}");
    }

    #[test]
    fn a_long_title_ends_before_the_controls_and_drops_its_subtitle() {
        let parts = parts(&"Long title ".repeat(12), "12 songs", true);
        let title = part(&parts, "Long title").unwrap();
        let button = part(&parts, "Play").unwrap();
        assert!(title.right() <= button.left() - 16.0);
        assert!(title.width() > 300.0);
        assert!(part(&parts, "12 songs").is_none());
    }
}
