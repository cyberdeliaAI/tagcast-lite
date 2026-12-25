//! Sidebar, pages and the now-playing bar.

pub(super) mod artist;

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

use super::Collection;
use super::{
    Action, App, BrowseAlbumRows, Page, Repeat,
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

const ROW: f32 = 34.0;
const GAP: f32 = 14.0;

// ---- track lists ----------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Number {
    Track,
    Index,
    /// The album cover instead of a number, for lists where a row number says little.
    Cover,
}

/// The columns a table can show. The user's `ColumnPrefs` can hide some of them.
#[derive(Clone, Copy)]
struct ListStyle {
    number: Number,
    artist: bool,
    album: bool,
    year: bool,
    added: bool,
    removable: bool,
}

/// Which optional song columns show, and how the flexible ones share the width.
#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct ColumnPrefs {
    pub artist: bool,
    pub album: bool,
    pub year: bool,
    pub added: bool,
    pub pin_added: bool,
    /// Relative widths of the title, artist and album columns.
    pub widths: [f32; 3],
}

impl Default for ColumnPrefs {
    fn default() -> Self {
        Self {
            artist: true,
            album: true,
            year: true,
            added: true,
            pin_added: false,
            widths: [3.0, 2.0, 2.0],
        }
    }
}

/// The narrowest share a flexible column can be dragged to.
const MIN_SHARE: f32 = 0.6;
/// The star and ⋯ buttons of a song row.
const ACTIONS: f32 = 52.0;
/// Narrow lists float row actions over the text and Songs leaves out Year.
const NARROW_LIST: f32 = 640.0;
/// Reserve the date column on narrower tables only when it is pinned.
const NARROW_DATE: f32 = 560.0;

#[cfg_attr(test, derive(Debug, PartialEq))]
enum RowEvent {
    Play(usize),
    /// Pause or resume the song that is playing in this row.
    Toggle,
    Next(usize),
    Enqueue(usize),
    AddToPlaylist(u64),
    Album(usize),
    Artist(usize),
    Remove(usize),
    Pick(usize, Pick),
    /// Something for all picked songs.
    Together(Together),
    /// Star or unstar this song on this computer.
    Star(u64),
}

/// Whether a song is a favourite, and where.
#[derive(Clone, Copy, PartialEq)]
enum Favourite {
    No,
    Local,
    /// Marked in iBroadcast; Lite shows it but does not change it.
    Remote,
}

fn favourite_of(catalog: &Catalog, local: &[u64], track: u64) -> Favourite {
    if catalog.library.favourite_tracks.contains(&track) {
        Favourite::Remote
    } else if local.contains(&track) {
        Favourite::Local
    } else {
        Favourite::No
    }
}

struct Columns {
    number: Rangef,
    title: Rangef,
    artist: Option<Rangef>,
    album: Option<Rangef>,
    year: Option<Rangef>,
    added: Option<Rangef>,
    actions: Rangef,
    time: Rangef,
    remove: Option<Rangef>,
    /// Width per share of the flexible columns.
    unit: f32,
    /// Narrow lists keep no room free for the hover actions: they float over
    /// the end of the last text column, which is shortened while they show.
    floating: bool,
}

impl Columns {
    fn new(left: f32, width: f32, style: ListStyle, prefs: &ColumnPrefs) -> Self {
        let artist_on = style.artist && prefs.artist;
        let album_on = style.album && prefs.album;
        let added_on = style.added && prefs.added && (width >= NARROW_DATE || prefs.pin_added);
        let floating = width < NARROW_LIST;
        let year_on = style.year && prefs.year && (!style.added || !floating);
        let [title_share, artist_share, album_share] = prefs.widths.map(|w| w.max(MIN_SHARE));
        let fixed = 40.0
            + if floating { 0.0 } else { ACTIONS }
            + 56.0
            + if year_on { 52.0 + GAP } else { 0.0 }
            + if added_on { 90.0 + GAP } else { 0.0 }
            + if style.removable { 30.0 } else { 0.0 }
            + GAP * 2.0;
        let weights = title_share
            + if artist_on { artist_share } else { 0.0 }
            + if album_on { album_share } else { 0.0 };
        let flexible_gaps = GAP * (f32::from(artist_on) + f32::from(album_on));
        let unit =
            ((width - fixed - flexible_gaps) / weights).max(if added_on { 1.0 } else { 12.0 });
        let mut x = left;
        let mut take = |w: f32, gap: f32| {
            let r = Rangef::new(x, x + w);
            x += w + gap;
            r
        };
        let number = take(40.0, GAP);
        let title = take(unit * title_share, GAP);
        let artist = artist_on.then(|| take(unit * artist_share, GAP));
        let album = album_on.then(|| take(unit * album_share, GAP));
        let text_end = album.or(artist).unwrap_or(title).max;
        let year = year_on.then(|| take(52.0, GAP));
        let added = added_on.then(|| take(90.0, GAP));
        let actions = if floating {
            Rangef::new(text_end - ACTIONS, text_end)
        } else {
            take(ACTIONS, 0.0)
        };
        let time = take(56.0, 0.0);
        let remove = style.removable.then(|| take(30.0, 0.0));
        Self {
            number,
            title,
            artist,
            album,
            year,
            added,
            actions,
            time,
            remove,
            unit,
            floating,
        }
    }

    /// The title, artist and album columns of one row; with floating actions
    /// showing, the last of them ends before the actions.
    fn text(&self, actions: bool) -> (Rangef, Option<Rangef>, Option<Rangef>) {
        let (mut title, mut artist, mut album) = (self.title, self.artist, self.album);
        if self.floating && actions {
            let last = match (&mut album, &mut artist) {
                (Some(album), _) => album,
                (None, Some(artist)) => artist,
                (None, None) => &mut title,
            };
            *last = Rangef::new(last.min, (self.actions.min - 6.0).max(last.min));
        }
        (title, artist, album)
    }
}

struct RowState {
    current: bool,
    playing: bool,
    selected: bool,
    /// The number of picked songs, if this is one of several.
    several: Option<usize>,
    dim: bool,
    playlist_action: bool,
    favourite: Favourite,
    /// For `Number::Cover`: the cover, once it has loaded.
    cover: Option<egui::TextureId>,
    /// Found by search only through the album artist.
    via: bool,
}

fn header_row(
    ui: &mut Ui,
    style: ListStyle,
    sort: Option<(SongSort, bool)>,
    prefs: &mut ColumnPrefs,
) -> Option<SongSort> {
    let colors = theme::colors(ui.ctx());
    let (rect, header) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::CLICK);
    let cols = Columns::new(rect.left() + 8.0, rect.width() - 16.0, style, prefs);
    let mut clicked = None;
    let mut cell = |range: Option<Rangef>, label: &str, key: Option<SongSort>, right: bool| {
        let Some(range) = range else { return };
        let cell = Rect::from_x_y_ranges(range, rect.y_range());
        let arrow = match (sort, key) {
            (Some((current, descending)), Some(key)) if current == key => {
                if descending {
                    " ↓"
                } else {
                    " ↑"
                }
            }
            _ => "",
        };
        let text = format!("{label}{arrow}");
        let response = key.filter(|_| sort.is_some()).map(|key| {
            (
                key,
                ui.interact(cell, ui.scope_id().with(("sort", label)), Sense::click()),
            )
        });
        if let Some((_, response)) = &response {
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Sort by {text}"))
            });
            theme::focus_ring_inside(ui, response, cell, CornerRadius::same(4));
        }
        let hovered = response.as_ref().is_some_and(|(_, r)| r.hovered());
        let color = if hovered || !arrow.is_empty() {
            colors.text
        } else {
            colors.faint
        };
        let align = if right {
            Align2::RIGHT_CENTER
        } else {
            Align2::LEFT_CENTER
        };
        let pos = if right {
            pos2(cell.right(), cell.center().y)
        } else {
            pos2(cell.left(), cell.center().y)
        };
        ui.painter()
            .text(pos, align, text, strong(Size::MICRO), color);
        if let Some((key, response)) = response
            && response
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("Sort by this column. Right-click to choose columns.")
                .clicked()
        {
            clicked = Some(key);
        }
    };
    let number = if style.number == Number::Cover {
        ""
    } else {
        "#"
    };
    cell(Some(cols.number), number, None, false);
    cell(Some(cols.title), "TITLE", Some(SongSort::Title), false);
    cell(cols.artist, "ARTIST", Some(SongSort::Artist), false);
    cell(cols.album, "ALBUM", Some(SongSort::Album), false);
    cell(cols.year, "YEAR", Some(SongSort::Year), false);
    cell(cols.added, "DATE ADDED", Some(SongSort::Added), false);
    cell(Some(cols.time), "TIME", Some(SongSort::Time), true);

    // Drag the edge after a flexible column to share the width differently.
    let flexible: Vec<(Rangef, usize)> = [
        Some((cols.title, 0)),
        cols.artist.map(|r| (r, 1)),
        cols.album.map(|r| (r, 2)),
    ]
    .into_iter()
    .flatten()
    .collect();
    for pair in flexible.windows(2) {
        let (left, left_index) = pair[0];
        let (_, right_index) = pair[1];
        let x = left.max + GAP / 2.0;
        let handle = Rect::from_center_size(pos2(x, rect.center().y), vec2(8.0, rect.height()));
        let response = ui
            .interact(
                handle,
                ui.scope_id().with(("column-edge", left_index)),
                Sense::CLICK | Sense::DRAG,
            )
            .on_hover_cursor(CursorIcon::ResizeColumn);
        if response.hovered() || response.dragged() {
            ui.painter().vline(
                x,
                rect.y_range().shrink(5.0),
                Stroke::new(1.5, colors.accent_text),
            );
        }
        if response.dragged() {
            let delta = response.drag_delta().x / cols.unit;
            let (a, b) = (prefs.widths[left_index], prefs.widths[right_index]);
            // Rounding can leave a column just under its minimum.
            let delta = delta.clamp((MIN_SHARE - a).min(0.0), (b - MIN_SHARE).max(0.0));
            prefs.widths[left_index] = a + delta;
            prefs.widths[right_index] = b - delta;
        }
        if response.double_clicked() {
            let defaults = ColumnPrefs::default().widths;
            prefs.widths[left_index] = defaults[left_index];
            prefs.widths[right_index] = defaults[right_index];
        }
    }
    let mut menu = |ui: &mut Ui| {
        column_menu(ui, style, sort, prefs, &mut clicked);
    };
    if style.added && style.number == Number::Cover {
        let position = pos2(cols.number.min, rect.center().y - 12.0);
        let button_rect = Rect::from_min_size(position, Vec2::splat(24.0));
        let mut child = ui.new_child(
            UiBuilder::new()
                .id_salt("column-menu")
                .max_rect(button_rect),
        );
        let button = theme::icon_button(
            &mut child,
            Icon::More,
            24.0,
            colors.muted,
            "Choose song columns",
        );
        let menu_id = button.id.with("popup");
        let was_open = egui::Popup::is_id_open(ui.ctx(), menu_id);
        egui::Popup::menu(&button).id(menu_id).show(&mut menu);
        if was_open
            && !egui::Popup::is_id_open(ui.ctx(), menu_id)
            && ui.input(|input| input.key_pressed(egui::Key::Escape))
        {
            button.request_focus();
        }
    }
    // The column names lie on top of the header and take the clicks.
    header.container_context_menu(&mut menu);
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, colors.line),
    );
    if let Some((SongSort::Added, descending)) = sort
        && cols.added.is_none()
    {
        let direction = if descending { "↓" } else { "↑" };
        ui.weak(format!("Sorted by Date Added {direction}"));
    }
    clicked
}

fn column_menu(
    ui: &mut Ui,
    style: ListStyle,
    sort: Option<(SongSort, bool)>,
    prefs: &mut ColumnPrefs,
    clicked: &mut Option<SongSort>,
) {
    ui.set_min_width(170.0);
    ui.label(
        RichText::new("COLUMNS")
            .font(strong(Size::MICRO))
            .color(theme::colors(ui.ctx()).faint),
    );
    if style.artist {
        ui.checkbox(&mut prefs.artist, "Artist");
    }
    if style.album {
        ui.checkbox(&mut prefs.album, "Album");
    }
    if style.year {
        ui.checkbox(&mut prefs.year, "Year");
    }
    if style.added {
        ui.checkbox(&mut prefs.added, "Date Added");
        ui.add_enabled(
            prefs.added,
            egui::Checkbox::new(&mut prefs.pin_added, "Keep Date Added on narrow lists"),
        );
        if sort.is_some() && ui.button("Sort by Date Added").clicked() {
            *clicked = Some(SongSort::Added);
            ui.close();
        }
    }
    ui.separator();
    if ui.button("Reset column widths").clicked() {
        prefs.widths = ColumnPrefs::default().widths;
        ui.close();
    }
}

/// The menu for a song row, from right-click or its ⋯ button.
fn row_menu(
    ui: &mut Ui,
    row: usize,
    track: &Track,
    style: ListStyle,
    state: &RowState,
    album: bool,
    events: &mut Vec<RowEvent>,
) {
    if let Some(songs) = state.several {
        let chosen = picked::menu(ui, songs, style.removable, state.playlist_action);
        events.extend(chosen.map(RowEvent::Together));
        return;
    }
    ui.set_min_width(190.0);
    if ui.button("Play").clicked() {
        events.push(RowEvent::Play(row));
        ui.close();
    }
    if ui.button("Play next").clicked() {
        events.push(RowEvent::Next(row));
        ui.close();
    }
    if ui.button("Add to queue").clicked() {
        events.push(RowEvent::Enqueue(row));
        ui.close();
    }
    if state.playlist_action && ui.button(ADD_TO_PLAYLIST).clicked() {
        events.push(RowEvent::AddToPlaylist(track.id));
        ui.close();
    }
    ui.separator();
    match state.favourite {
        Favourite::Remote => {
            ui.add_enabled(false, egui::Button::new("Favourite in iBroadcast"));
        }
        Favourite::Local => {
            if ui.button("Remove from Favourites").clicked() {
                events.push(RowEvent::Star(track.id));
                ui.close();
            }
        }
        Favourite::No => {
            if ui.button("Add to Favourites").clicked() {
                events.push(RowEvent::Star(track.id));
                ui.close();
            }
        }
    }
    ui.separator();
    if album && ui.button("Go to album").clicked() {
        events.push(RowEvent::Album(row));
        ui.close();
    }
    if ui.button("Go to artist").clicked() {
        events.push(RowEvent::Artist(row));
        ui.close();
    }
    if style.removable {
        ui.separator();
        if ui.button("Remove from queue").clicked() {
            events.push(RowEvent::Remove(row));
            ui.close();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn track_row(
    ui: &mut Ui,
    row: usize,
    track: &Track,
    number: usize,
    style: ListStyle,
    prefs: &ColumnPrefs,
    state: RowState,
    album_name: Option<&str>,
    events: &mut Vec<RowEvent>,
) {
    let colors = theme::colors(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let id = ui.scope_id().with(("track-row", row));
    let more_button = id.with("more-button");
    // As for album tiles: read before the row registers and may hand focus on.
    let focused = ui.memory(|memory| memory.has_focus(id) || memory.has_focus(more_button));
    let response = ui.interact(rect, id, Sense::click());
    theme::follow_focus(&response);
    let enabled = ui.is_enabled();
    response.widget_info(|| {
        let mut name = track.title.clone();
        if style.artist && !track.artist.is_empty() {
            name = format!("{name}, {}", catalog::artist_label(&track.artist));
        }
        if state.current {
            name += if state.playing {
                ", playing"
            } else {
                ", paused"
            };
        }
        if state.favourite != Favourite::No {
            name += ", favourite";
        }
        egui::WidgetInfo::selected(egui::Role::Row, enabled, state.selected, name)
    });
    pick_with_arrows(ui, &response, row, state.selected, events);
    if !ui.is_rect_visible(rect) {
        return;
    }
    let more_id = id.with("more");
    let menu_open = egui::Popup::is_id_open(ui.ctx(), more_id);
    let hovered = ui.rect_contains_pointer(rect) || response.context_menu_opened() || menu_open;
    // With ⌘ or Shift a click picks the row, also on a link or the play button.
    let pick = Pick::with(ui.input(|input| input.modifiers));
    let buttons = hovered && pick == Pick::Only;
    let cols = Columns::new(rect.left() + 8.0, rect.width() - 16.0, style, prefs);
    let painter = ui.painter().clone();
    let fill = if state.selected {
        colors.surface_hi
    } else if hovered {
        colors.surface
    } else if state.current {
        colors.accent.gamma_multiply(0.10)
    } else {
        Color32::TRANSPARENT
    };
    painter.rect_filled(rect, CornerRadius::same(6), fill);
    theme::focus_ring_inside(ui, &response, rect, CornerRadius::same(6));
    let y = rect.center().y;
    let font = regular(Size::BODY);
    let (text, muted) = if state.dim {
        (colors.muted, colors.faint)
    } else {
        (colors.text, colors.muted)
    };

    // The number or cover; the playing song shows bars instead, and a
    // hovered row shows a play button there.
    let number_rect = Rect::from_x_y_ranges(cols.number, rect.y_range());
    let icon_rect = Rect::from_center_size(pos2(number_rect.left() + 11.0, y), Vec2::splat(15.0));
    let cover_rect = Rect::from_min_size(pos2(number_rect.left(), y - 13.0), Vec2::splat(26.0));
    let cover = style.number == Number::Cover;
    if cover {
        theme::cover(&painter, cover_rect, state.cover, 4);
    }
    let (icon_rect, icon_fill) = if cover {
        let veil = Color32::from_black_alpha(140);
        (cover_rect.shrink(6.0), Some(veil))
    } else {
        (icon_rect, None)
    };
    if buttons {
        let target = if cover { cover_rect } else { number_rect };
        let play = ui.interact(target, id.with("play"), Sense::click());
        let (icon, verb) = match (state.current, state.playing) {
            (true, true) => (Icon::Pause, "Pause"),
            (true, false) => (Icon::Play, "Resume"),
            _ => (Icon::Play, "Play"),
        };
        play.widget_info(|| {
            let name = format!("{verb} {}", track.title);
            egui::WidgetInfo::labeled(egui::Role::Button, enabled, name)
        });
        if let Some(veil) = icon_fill {
            painter.rect_filled(cover_rect, CornerRadius::same(4), veil);
        }
        let ink = if cover {
            Color32::WHITE
        } else if play.hovered() {
            colors.play
        } else {
            colors.text
        };
        paint_icon(&painter, icon_rect, icon, ink);
        if play.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            events.push(if state.current {
                RowEvent::Toggle
            } else {
                RowEvent::Play(row)
            });
        }
    } else if state.current {
        if let Some(veil) = icon_fill {
            painter.rect_filled(cover_rect, CornerRadius::same(4), veil);
        }
        let icon = if state.playing {
            Icon::Bars
        } else {
            Icon::BarsStill
        };
        let ink = if cover {
            Color32::WHITE
        } else {
            colors.accent_text
        };
        paint_icon(&painter, icon_rect, icon, ink);
    } else if !cover {
        let label = if number == 0 {
            "–".to_owned()
        } else {
            number.to_string()
        };
        painter.text(
            pos2(number_rect.left() + 2.0, y),
            Align2::LEFT_CENTER,
            label,
            regular(Size::SMALL),
            colors.faint,
        );
    }

    let title_color = if state.current {
        colors.accent_text
    } else {
        text
    };
    let title_font = if state.current {
        strong(Size::BODY)
    } else {
        font.clone()
    };
    let starred = state.favourite != Favourite::No;
    let (title_range, artist_range, album_range) = cols.text(hovered || focused || starred);
    let split = catalog::edition_start(&track.title).unwrap_or(track.title.len());
    theme::clipped_split(
        &painter,
        pos2(title_range.min, y - 8.5),
        &track.title,
        split,
        title_font,
        title_color,
        colors.faint,
        title_range.span(),
    );

    let link = |range: Option<Rangef>, label: &str, key: &str, enabled: bool| -> bool {
        let Some(range) = range else { return false };
        let shown = clipped(
            &painter,
            pos2(range.min, y - 8.5),
            label,
            font.clone(),
            muted,
            range.span(),
        );
        if !enabled || !buttons {
            return false;
        }
        let response = ui.interact(shown.expand(2.0), id.with(key), Sense::click());
        if response.hovered() {
            painter.hline(
                shown.x_range(),
                shown.bottom() + 1.0,
                Stroke::new(1.0, colors.text),
            );
        }
        response.on_hover_cursor(CursorIcon::PointingHand).clicked()
    };
    if link(
        artist_range,
        catalog::artist_label(&track.artist),
        "artist",
        true,
    ) {
        events.push(RowEvent::Artist(row));
    }
    // A search match found only through the album artist says so.
    let mut album_range = album_range;
    if state.via
        && let Some(range) = album_range
    {
        let badge = painter.layout_no_wrap(
            "via album artist".to_owned(),
            regular(Size::SMALL),
            colors.accent_text,
        );
        let size = badge.size() + vec2(14.0, 6.0);
        if range.span() > size.x + 40.0 {
            let rect = Rect::from_min_size(pos2(range.max - size.x, y - size.y / 2.0), size);
            painter.rect_stroke(
                rect,
                CornerRadius::same(10),
                Stroke::new(1.0, colors.line),
                egui::StrokeKind::Inside,
            );
            painter.galley(rect.min + vec2(7.0, 3.0), badge, colors.accent_text);
            album_range = Some(Rangef::new(range.min, rect.left() - 8.0));
        }
    }
    if link(
        album_range,
        album_name.unwrap_or(&track.album),
        "album",
        album_name.is_some(),
    ) {
        events.push(RowEvent::Album(row));
    }
    if let Some(range) = cols.year
        && track.year > 0
    {
        painter.text(
            pos2(range.min, y),
            Align2::LEFT_CENTER,
            track.year.to_string(),
            font.clone(),
            muted,
        );
    }

    if let Some(range) = cols.added {
        let date = catalog::added_date(track.added);
        painter.text(
            pos2(range.min, y),
            Align2::LEFT_CENTER,
            date.as_deref().unwrap_or("–"),
            regular(Size::SMALL),
            muted,
        );
    }

    // A favourite always shows its star; the ⋯ button only on hover or focus.
    let star_rect = Rect::from_center_size(pos2(cols.actions.min + 13.0, y), Vec2::splat(24.0));
    let more_rect = Rect::from_center_size(pos2(cols.actions.min + 39.0, y), Vec2::splat(24.0));
    if hovered || starred {
        let (tip, color) = match state.favourite {
            Favourite::Remote => ("Favourite in iBroadcast", colors.accent_text),
            Favourite::Local => ("Remove from Favourites", colors.accent_text),
            Favourite::No => ("Add to Favourites on this computer", colors.muted),
        };
        let star = theme::icon_button_at(
            ui,
            id.with("star"),
            star_rect,
            Icon::Star(starred),
            color,
            tip,
        );
        if star.clicked() && state.favourite != Favourite::Remote {
            events.push(RowEvent::Star(track.id));
        }
    }
    if hovered || focused {
        let more =
            theme::icon_button_at(ui, more_button, more_rect, Icon::More, colors.muted, "More");
        egui::Popup::menu(&more)
            .id(more_id)
            .show(|ui| row_menu(ui, row, track, style, &state, album_name.is_some(), events));
        // Escape hands focus back to the button, as on album tiles.
        if menu_open
            && !egui::Popup::is_id_open(ui.ctx(), more_id)
            && ui.input(|input| input.key_pressed(egui::Key::Escape))
        {
            more.request_focus();
        }
    }

    let time = if track.seconds > 0.0 {
        format_time(track.seconds)
    } else {
        "–".into()
    };
    painter.text(
        pos2(cols.time.max, y),
        Align2::RIGHT_CENTER,
        time,
        font,
        muted,
    );
    if let Some(range) = cols.remove
        && hovered
    {
        let r = Rect::from_center_size(pos2(range.center(), y), Vec2::splat(24.0));
        if theme::icon_button_at(
            ui,
            id.with("remove"),
            r,
            Icon::Close,
            colors.muted,
            "Remove from queue",
        )
        .clicked()
        {
            events.push(RowEvent::Remove(row));
        }
    }

    // egui reports Enter on the focused row as a click, like Space.
    let enter = response.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
    if pick == Pick::Only && (response.double_clicked() || (enter && response.clicked())) {
        events.push(RowEvent::Play(row));
    } else if response.clicked() {
        events.push(RowEvent::Pick(row, pick));
        ui.data_mut(|data| data.insert_temp(Id::unique(CLICKED_ROW), id));
    }
    response
        .context_menu(|ui| row_menu(ui, row, track, style, &state, album_name.is_some(), events));
}

/// The song row that was clicked last. A click leaves keyboard focus alone, so
/// Space still plays and pauses.
const CLICKED_ROW: &str = "clicked-row";

/// Shift with an up or down arrow moves focus to the next row and picks it too,
/// from the focused row or else the clicked one.
/// Call it for every row, in the order they are shown.
fn pick_with_arrows(
    ui: &Ui,
    response: &egui::Response,
    row: usize,
    selected: bool,
    events: &mut Vec<RowEvent>,
) {
    #[derive(Clone, Copy)]
    struct Above {
        pass: u64,
        id: Id,
        row: usize,
        rect: Rect,
        /// This row had focus, and the one after it takes over.
        hands_over: bool,
    }
    if !ui.input(|input| input.modifiers.shift) {
        return;
    }
    let move_to = |events: &mut Vec<RowEvent>, id: Id, row: usize, rect: Rect| {
        ui.memory_mut(|memory| memory.request_focus(id));
        events.push(RowEvent::Pick(row, Pick::Through));
        // Long lists draw only what is on screen, and scroll a frame later: keep
        // two more rows in view for the next steps.
        let around = rect.expand2(vec2(0.0, 2.0 * ROW));
        ui.scroll_to_rect_animation(around, None, egui::style::ScrollAnimation::none());
    };
    let slot = Id::unique("row-above");
    let pass = ui.ctx().cumulative_pass_nr();
    let above = ui
        .data(|data| data.get_temp::<Above>(slot))
        .filter(|above| above.pass == pass);
    let mut hands_over = false;
    if above.is_some_and(|above| above.hands_over) {
        move_to(events, response.id, row, response.rect);
    } else if response.has_focus()
        || ui.memory(|memory| memory.focused().is_none())
            && ui.data(|data| data.get_temp(Id::unique(CLICKED_ROW))) == Some(response.id)
    {
        let pressed = |key| ui.input_mut(|input| input.consume_key(egui::Modifiers::SHIFT, key));
        hands_over = pressed(egui::Key::ArrowDown);
        let up = !hands_over && pressed(egui::Key::ArrowUp);
        if (hands_over || up) && !selected {
            events.push(RowEvent::Pick(row, Pick::Only));
        }
        if up && let Some(above) = above {
            move_to(events, above.id, above.row, above.rect);
        }
    }
    let this = Above {
        pass,
        id: response.id,
        row,
        rect: response.rect,
        hands_over,
    };
    ui.data_mut(|data| data.insert_temp(slot, this));
}

#[derive(Debug, PartialEq, Eq)]
enum ListRow {
    Disc(u64),
    Track { position: usize, encoded: bool },
}

fn list_row(sections: &[DiscSection], display_row: usize) -> ListRow {
    let mut preceding = 0;
    let mut encoded = false;
    for (offset, disc) in sections.iter().enumerate() {
        match display_row.cmp(&(disc.start + offset)) {
            std::cmp::Ordering::Less => break,
            std::cmp::Ordering::Equal => return ListRow::Disc(disc.number),
            std::cmp::Ordering::Greater => {
                preceding += 1;
                encoded = disc.encoded;
            }
        }
    }
    ListRow::Track {
        position: display_row - preceding,
        encoded,
    }
}

fn disc_heading(ui: &mut Ui, number: u64) {
    let colors = theme::colors(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let label = if number == 0 {
        "Disc · number unknown".into()
    } else {
        format!("Disc {number}")
    };
    ui.painter().text(
        pos2(rect.left() + 8.0, rect.center().y + 1.0),
        Align2::LEFT_CENTER,
        label,
        strong(Size::SMALL),
        colors.muted,
    );
    ui.painter()
        .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, colors.line));
}

/// Cached matching positions in the currently filtered collection.
#[derive(Default)]
pub(super) struct SongFilter {
    owner: Option<Id>,
    query: String,
    matches: Vec<usize>,
    reset_scroll: bool,
}

impl SongFilter {
    fn show(&mut self, ui: &mut Ui, id: Id, hint: &str, catalog: &Catalog, tracks: &[usize]) {
        let switched = self.owner != Some(id);
        if switched {
            self.owner = Some(id);
            self.query = ui.data(|d| d.get_temp(id)).unwrap_or_default();
        }
        let changed = theme::search_field(
            ui,
            &mut self.query,
            hint,
            "filter-songs",
            ui.available_width().min(480.0),
        )
        .changed();
        if changed {
            ui.data_mut(|d| d.insert_temp(id, self.query.clone()));
        }
        self.reset_scroll = changed;
        if switched || changed {
            self.matches = catalog.match_song_positions(tracks, &self.query);
        }
        if !self.query.trim().is_empty() {
            ui.label(format!("{} of {} songs", self.matches.len(), tracks.len()));
        }
    }

    fn positions(&self) -> Option<&[usize]> {
        (!self.query.trim().is_empty()).then_some(&self.matches)
    }
}

/// What a song table needs from the app besides its rows.
struct ListContext<'a> {
    catalog: &'a Catalog,
    art: &'a mut Artwork,
    prefs: &'a mut ColumnPrefs,
    /// Songs starred on this computer.
    local: &'a [u64],
    now: (Option<u64>, bool),
    playlist_actions: bool,
    picked: &'a Picked,
    filter: Option<&'a SongFilter>,
    reset_scroll: bool,
    /// Search results: rows from here on matched only through the album artist.
    via_from: Option<usize>,
}

/// Draws one display row of a song table: a disc heading or a song.
#[allow(clippy::too_many_arguments)]
fn list_entry(
    ui: &mut Ui,
    list: &mut ListContext,
    prefs: &ColumnPrefs,
    rows: &[usize],
    sections: &[DiscSection],
    style: ListStyle,
    display_row: usize,
    events: &mut Vec<RowEvent>,
) {
    let catalog = list.catalog;
    let (row, encoded) = match list_row(sections, display_row) {
        ListRow::Disc(number) => {
            disc_heading(ui, number);
            return;
        }
        ListRow::Track { position, encoded } => (position, encoded),
    };
    let track = catalog.track(rows[row]);
    let number = match style.number {
        Number::Track if encoded => (track.number % 100) as usize,
        Number::Track => track.number as usize,
        Number::Index | Number::Cover => row + 1,
    };
    let album = catalog.album_of(track);
    let cover = (style.number == Number::Cover)
        .then(|| {
            let artwork = album.map_or(track.artwork, |a| a.artwork);
            list.art
                .get(artwork, ArtSize::Small, &catalog.library)
                .map(|image| image.0)
        })
        .flatten();
    let selected = list.picked.contains(track.id);
    let state = RowState {
        current: list.now.0 == Some(track.id),
        playing: list.now.1,
        selected,
        several: list.picked.several().filter(|_| selected),
        dim: false,
        playlist_action: list.playlist_actions,
        favourite: favourite_of(catalog, list.local, track.id),
        cover,
        via: list.via_from.is_some_and(|from| row >= from),
    };
    let album_name = album.map(|album| album.name.as_str());
    track_row(
        ui, row, track, number, style, prefs, state, album_name, events,
    );
}

struct ListOutput {
    /// The column header the user clicked to sort by.
    sorted: Option<SongSort>,
    /// The last row is on screen.
    end_in_view: bool,
}

/// A virtualised song table, with the bar for several picked songs under it.
/// Row events refer to positions in `rows`.
#[allow(clippy::too_many_arguments)]
fn library_list(
    ui: &mut Ui,
    salt: &str,
    mut list: ListContext,
    rows: &[usize],
    sections: &[DiscSection],
    style: ListStyle,
    sort: Option<(SongSort, bool)>,
    events: &mut Vec<RowEvent>,
) -> ListOutput {
    let chosen = picked::bar(ui, list.picked, false, list.playlist_actions);
    events.extend(chosen.map(RowEvent::Together));
    let sorted = header_row(ui, style, sort, list.prefs);
    let prefs = *list.prefs;
    let positions = list.filter.and_then(SongFilter::positions);
    let total = positions.map_or(rows.len() + sections.len(), <[usize]>::len);
    let mut end_in_view = false;
    ui.add_space(4.0);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        grid_scroll(
            ui,
            salt,
            sorted.is_some() || list.reset_scroll || list.filter.is_some_and(|f| f.reset_scroll),
        )
        .auto_shrink([false, false])
        .show_rows(ui, ROW, total, |ui, range| {
            end_in_view = range.end >= total;
            for display_row in range {
                list_entry(
                    ui,
                    &mut list,
                    &prefs,
                    rows,
                    sections,
                    style,
                    positions.map_or(display_row, |p| p[display_row]),
                    events,
                );
            }
            ui.add_space(24.0);
        });
    });
    ListOutput {
        sorted,
        end_in_view,
    }
}

/// A song table drawn in full, for short lists inside a page that scrolls.
fn short_list(
    ui: &mut Ui,
    mut list: ListContext,
    rows: &[usize],
    sections: &[DiscSection],
    style: ListStyle,
    events: &mut Vec<RowEvent>,
) {
    header_row(ui, style, None, list.prefs);
    let prefs = *list.prefs;
    ui.add_space(4.0);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for display_row in 0..rows.len() + sections.len() {
            list_entry(
                ui,
                &mut list,
                &prefs,
                rows,
                sections,
                style,
                display_row,
                events,
            );
        }
    });
}

/// `found` holds the rows that a search in the list leaves, while there is one.
fn row_actions(
    catalog: &Catalog,
    rows: &[usize],
    found: Option<&[usize]>,
    events: Vec<RowEvent>,
    picked: &mut Picked,
    shuffle: Option<bool>,
    actions: &mut Vec<Action>,
) {
    let list = Listed {
        len: rows.len(),
        found,
        key: |row: usize| catalog.track(rows[row]).id,
    };
    for event in events {
        match event {
            RowEvent::Toggle => actions.push(Action::TogglePlay),
            RowEvent::Play(row) => actions.push(Action::Play {
                tracks: rows.to_vec(),
                start: Some(row),
                shuffle,
            }),
            RowEvent::Next(row) => actions.push(Action::Enqueue {
                tracks: vec![rows[row]],
                next: true,
            }),
            RowEvent::Enqueue(row) => actions.push(Action::Enqueue {
                tracks: vec![rows[row]],
                next: false,
            }),
            RowEvent::Album(row) => {
                if let Some(album) = catalog.album_of(catalog.track(rows[row])) {
                    actions.push(Action::Go(Page::Album(album.id)));
                }
            }
            RowEvent::Artist(row) => {
                if let Some(artist) =
                    catalog.artist_by_name(&catalog.track(rows[row]).artist, ArtistRole::Track)
                {
                    actions.push(Action::Go(Page::Artist(
                        ArtistRole::Track,
                        artist.key.clone(),
                    )));
                }
            }
            RowEvent::AddToPlaylist(id) => {
                actions.push(Action::OpenPlaylistEdit(Selection::Song(id)))
            }
            RowEvent::Remove(_) => {}
            RowEvent::Pick(row, how) => picked.pick(how, row, &list),
            RowEvent::Together(Together::Clear) => picked.clear(),
            RowEvent::Together(choice) => {
                let tracks = picked.rows(&list).into_iter().map(|row| rows[row]);
                together(catalog, choice, tracks.collect(), shuffle, actions);
            }
            RowEvent::Star(id) => actions.push(Action::ToggleFavouriteTrack(id)),
        }
    }
    picked.settle(&list);
}

/// Does something with several songs from the library.
fn together(
    catalog: &Catalog,
    choice: Together,
    tracks: Vec<usize>,
    shuffle: Option<bool>,
    actions: &mut Vec<Action>,
) {
    if tracks.is_empty() {
        return;
    }
    actions.push(match choice {
        Together::Play => Action::Play {
            tracks,
            start: None,
            shuffle,
        },
        Together::Next | Together::Enqueue => Action::Enqueue {
            tracks,
            next: choice == Together::Next,
        },
        Together::AddToPlaylist => {
            let songs = tracks.iter().map(|&index| catalog.track(index).id);
            Action::OpenPlaylistEdit(Selection::songs(songs.collect()))
        }
        Together::Remove | Together::Clear => return,
    });
}

// ---- album grid -----------------------------------------------------------

enum TileEvent {
    Open(usize),
    Play(usize, bool),
    Enqueue(usize, bool),
    AddToPlaylist(usize),
    Artist(usize),
    /// Star or unstar this album on this computer.
    Favourite(usize),
}

/// What album tiles need from the page around them.
#[derive(Clone, Copy)]
struct TileContext<'a> {
    /// The album of the song that is playing.
    playing_album: Option<u64>,
    playlist_actions: bool,
    /// Albums starred on this computer.
    favourites: &'a [u64],
}

/// Whether an album is starred on this computer. A starred disc of a merged
/// album stars the whole album, as on the album page.
fn album_saved(catalog: &Catalog, favourites: &[u64], album_index: usize) -> bool {
    favourites
        .iter()
        .any(|id| catalog.album_index.get(id) == Some(&album_index))
}

/// The menu for an album tile, from right-click or its ⋯ button.
fn tile_menu(
    ui: &mut Ui,
    album_index: usize,
    saved: bool,
    playlist_action: bool,
    events: &mut Vec<TileEvent>,
) {
    ui.set_min_width(190.0);
    if ui.button("Play").clicked() {
        events.push(TileEvent::Play(album_index, false));
        ui.close();
    }
    if ui.button("Shuffle").clicked() {
        events.push(TileEvent::Play(album_index, true));
        ui.close();
    }
    if ui.button("Play next").clicked() {
        events.push(TileEvent::Enqueue(album_index, true));
        ui.close();
    }
    if ui.button("Add to queue").clicked() {
        events.push(TileEvent::Enqueue(album_index, false));
        ui.close();
    }
    if playlist_action && ui.button(ADD_TO_PLAYLIST).clicked() {
        events.push(TileEvent::AddToPlaylist(album_index));
        ui.close();
    }
    ui.separator();
    let favourite = if saved {
        "Remove from Favourites"
    } else {
        "Add to Favourites"
    };
    if ui.button(favourite).clicked() {
        events.push(TileEvent::Favourite(album_index));
        ui.close();
    }
    ui.separator();
    if ui.button("Go to artist").clicked() {
        events.push(TileEvent::Artist(album_index));
        ui.close();
    }
}

/// The text under a cover: the title over `rows` lines, the artist and year,
/// and an optional detail line.
fn tile_text_height(ui: &Ui, rows: usize, detail: bool) -> f32 {
    let (title, small) = ui.fonts_mut(|fonts| {
        (
            fonts.row_height(&strong(Size::BODY)),
            fonts.row_height(&regular(Size::SMALL)),
        )
    });
    8.0 + title * rows as f32 + 3.0 + small + if detail { 2.0 + small } else { 0.0 }
}

#[allow(clippy::too_many_arguments)]
fn album_tile(
    ui: &mut Ui,
    rect: Rect,
    catalog: &Catalog,
    art: &mut Artwork,
    album_index: usize,
    context: TileContext<'_>,
    title_rows: usize,
    detail: Option<String>,
    events: &mut Vec<TileEvent>,
) {
    let colors = theme::colors(ui.ctx());
    let album = &catalog.albums[album_index];
    let id = ui.scope_id().with(("album-tile", album.id));
    let more_id = id.with("more");
    let menu_id = id.with("more-menu");
    // Read before the tile registers: Tab hands focus on while it does, and
    // the ⋯ button must still be drawn after the tile to take it.
    let focused = ui.memory(|memory| memory.has_focus(id) || memory.has_focus(more_id));
    let response = ui.interact(rect, id, Sense::click());
    theme::follow_focus(&response);
    let enabled = ui.is_enabled();
    response.widget_info(|| {
        let name = if album.artist.is_empty() {
            album.name.clone()
        } else {
            format!("{} by {}", album.name, album.artist)
        };
        egui::WidgetInfo::labeled(egui::Role::Button, enabled, name)
    });
    theme::focus_ring(ui, &response, rect, CornerRadius::same(8));
    let hovered = ui.rect_contains_pointer(rect);
    // An open menu keeps its tile marked, like a song row.
    let more_open = egui::Popup::is_id_open(ui.ctx(), menu_id);
    let menu_open = more_open || response.context_menu_opened();
    // Set when a button on the tile took the click or Enter.
    let mut handled = false;
    let cover_rect = Rect::from_min_size(rect.min, Vec2::splat(rect.width()));
    let texture = art
        .get(album.artwork, ArtSize::Grid, &catalog.library)
        .map(|image| image.0);
    let painter = ui.painter();
    theme::cover(painter, cover_rect, texture, 8);
    if hovered || menu_open {
        painter.rect_filled(
            cover_rect,
            CornerRadius::same(8),
            Color32::from_black_alpha(70),
        );
    }
    let y = cover_rect.bottom() + 8.0;
    let current = context.playing_album == Some(album.id);
    let title_color = if current {
        colors.accent_text
    } else {
        colors.text
    };
    let title = theme::lines(
        painter,
        &album.name,
        strong(Size::BODY),
        title_color,
        rect.width(),
        title_rows,
    );
    let cut = title.elided;
    let sub_y = y + title.size().y + 3.0;
    painter.galley(pos2(rect.left(), y), title, title_color);
    let sub = if album.year > 0 {
        format!("{} · {}", album.artist, album.year)
    } else {
        album.artist.clone()
    };
    let sub_rect = clipped(
        painter,
        pos2(rect.left(), sub_y),
        &sub,
        regular(Size::SMALL),
        colors.muted,
        rect.width(),
    );
    if let Some(detail) = &detail {
        clipped(
            painter,
            pos2(rect.left(), sub_rect.bottom() + 2.0),
            detail,
            regular(Size::SMALL),
            colors.muted,
            rect.width(),
        );
    }
    let response = if cut && hovered {
        response.on_hover_text(format!("{}\n{sub}", album.name))
    } else {
        response
    };

    if hovered {
        let center = cover_rect.right_bottom() - vec2(26.0, 26.0);
        let button = Rect::from_center_size(center, Vec2::splat(40.0));
        let play = ui.interact(button, id.with("play"), Sense::click());
        let fill = if play.hovered() {
            colors.accent_hi
        } else {
            colors.accent
        };
        let painter = ui.painter();
        painter.circle_filled(center + vec2(0.0, 2.0), 21.0, Color32::from_black_alpha(90));
        painter.circle_filled(center, 20.0, fill);
        paint_icon(
            painter,
            Rect::from_center_size(center + vec2(1.5, 0.0), Vec2::splat(18.0)),
            Icon::Play,
            theme::control_ink(colors.on_accent, fill),
        );
        play.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, enabled, format!("Play {}", album.name))
        });
        if play.on_hover_text("Play").clicked() {
            events.push(TileEvent::Play(album_index, false));
            handled = true;
        }
    }
    // The ⋯ button opens the same menu as right-click. It shows on hover and
    // also on keyboard focus, so Tab reaches it from the tile.
    if hovered || focused || menu_open {
        let center = cover_rect.right_top() + vec2(-20.0, 20.0);
        let button = Rect::from_center_size(center, Vec2::splat(28.0));
        let more = ui.interact(button, more_id, Sense::click());
        theme::follow_focus(&more);
        more.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                enabled,
                format!("More options for {}", album.name),
            )
        });
        let shade = if more.hovered() || more_open {
            170
        } else {
            120
        };
        let painter = ui.painter();
        painter.circle_filled(center, 14.0, Color32::from_black_alpha(shade));
        paint_icon(
            painter,
            Rect::from_center_size(center, Vec2::splat(16.0)),
            Icon::More,
            Color32::WHITE,
        );
        theme::focus_ring(ui, &more, button, CornerRadius::same(14));
        let more = more
            .on_hover_text("More")
            .on_hover_cursor(CursorIcon::PointingHand);
        handled |= more.clicked();
        let before = events.len();
        egui::Popup::menu(&more).id(menu_id).show(|ui| {
            let saved = album_saved(catalog, context.favourites, album_index);
            tile_menu(ui, album_index, saved, context.playlist_actions, events)
        });
        // Closing the menu from the keyboard clears focus: Escape, or Enter
        // or Space on an item. Hand it back to the button, so keyboard users
        // carry on from where they opened it, unless the item left the page.
        let navigated = events[before..]
            .iter()
            .any(|event| matches!(event, TileEvent::Artist(_)));
        if more_open
            && !navigated
            && !egui::Popup::is_id_open(ui.ctx(), menu_id)
            && ui.input(|input| {
                [egui::Key::Escape, egui::Key::Enter, egui::Key::Space]
                    .into_iter()
                    .any(|key| input.key_pressed(key))
            })
        {
            more.request_focus();
        }
    }
    // Enter on a focused tile opens it too, without a pointer over it.
    if !handled && response.clicked() {
        events.push(TileEvent::Open(album_index));
    }
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .context_menu(|ui| {
            let saved = album_saved(catalog, context.favourites, album_index);
            tile_menu(ui, album_index, saved, context.playlist_actions, events)
        });
}

fn grid_scroll(ui: &Ui, salt: &str, reset: bool) -> egui::ScrollArea {
    if reset {
        let id = ui.make_persistent_id(egui::IdSalt::new(salt));
        egui::scroll_area::State::default().store(ui.ctx(), id);
    }
    egui::ScrollArea::vertical()
        .id_salt(salt)
        .auto_shrink([false, false])
}

struct AlbumGrid {
    salt: &'static str,
    reset: bool,
    detail: Option<AlbumSort>,
    sections: AlbumSections,
    size: CoverSize,
}

enum AlbumSections {
    None,
    BySort(AlbumSort),
    ByCredit { album_artist_count: usize },
}

/// A genre, tag or year: its name on one line, the counts below, and for
/// years a bar for how many albums it holds next to the busiest year.
fn group_card(ui: &mut Ui, rect: Rect, group: &GroupSummary, share: Option<f32>) -> bool {
    let colors = theme::colors(ui.ctx());
    let id = ui.make_persistent_id(("browse-group", &group.name));
    let response = ui.interact(rect, id, Sense::click());
    let counts = format!(
        "{} · {}",
        count(group.albums, "album", "albums"),
        count(group.tracks, "track", "tracks")
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            ui.is_enabled(),
            format!("{} · {counts}", group.name),
        )
    });
    let active = response.hovered() || response.has_focus();
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(12),
        if active {
            colors.surface_hi
        } else {
            colors.surface
        },
        Stroke::new(1.0, colors.line),
        egui::StrokeKind::Inside,
    );
    let inner = rect.shrink2(vec2(14.0, 12.0));
    let name = clipped(
        painter,
        inner.min,
        &group.name,
        strong(Size::LEAD),
        colors.text,
        inner.width(),
    );
    // A narrow card keeps the album count whole rather than cutting the
    // track count; both stay in the tooltip.
    let fits = painter
        .layout_no_wrap(counts.clone(), regular(Size::SMALL), colors.muted)
        .size()
        .x
        <= inner.width();
    let shown = if fits {
        counts.clone()
    } else {
        count(group.albums, "album", "albums")
    };
    clipped(
        painter,
        pos2(inner.left(), name.bottom() + 4.0),
        &shown,
        regular(Size::SMALL),
        colors.muted,
        inner.width(),
    );
    if let Some(share) = share {
        let track = Rect::from_min_max(
            pos2(inner.left(), inner.bottom() - 3.0),
            pos2(inner.right(), inner.bottom()),
        );
        painter.rect_filled(track, CornerRadius::same(2), colors.line);
        let filled = Rect::from_min_max(
            track.min,
            pos2(
                track.left() + track.width() * share.clamp(0.02, 1.0),
                track.bottom(),
            ),
        );
        painter.rect_filled(filled, CornerRadius::same(2), colors.accent_text);
    }
    theme::focus_ring(ui, &response, rect, CornerRadius::same(12));
    response
        .on_hover_text(format!("{}\n{counts}", group.name))
        .on_hover_cursor(CursorIcon::PointingHand)
        .clicked()
}

fn album_sort_controls(
    ui: &mut Ui,
    sort_by: &mut AlbumSort,
    reversed: &mut bool,
    include_artist: bool,
) -> bool {
    let mut reset = false;
    ui.horizontal_wrapped(|ui| {
        let current = *sort_by;
        for sort in [
            AlbumSort::Artist,
            AlbumSort::Title,
            AlbumSort::Year,
            AlbumSort::Added,
            AlbumSort::Rating,
            AlbumSort::Random,
        ] {
            if sort == AlbumSort::Artist && !include_artist {
                continue;
            }
            let active = sort == current;
            let help = match sort {
                AlbumSort::Artist => "Sort by album artist.",
                AlbumSort::Title => "Sort by title.",
                AlbumSort::Year => "Sort by release year.",
                AlbumSort::Added => "Sort by the latest upload date within the album.",
                AlbumSort::Rating => "Sort by iBroadcast album rating.",
                AlbumSort::Random => "Show the albums in random order.",
            };
            if theme::chip(ui, sort.label(), active)
                .on_hover_text(help)
                .clicked()
                && !active
            {
                *sort_by = sort;
                *reversed = false;
                reset = true;
                ui.ctx().request_repaint();
            }
        }
        ui.add_space(6.0);
        let sort = *sort_by;
        let descending = sort.descending(*reversed);
        let (icon, label) = match (sort, descending) {
            (AlbumSort::Random, _) => (Icon::Shuffle, "Shuffle again"),
            (AlbumSort::Artist | AlbumSort::Title, false) => (Icon::ArrowUp, "A to Z"),
            (AlbumSort::Artist | AlbumSort::Title, true) => (Icon::ArrowDown, "Z to A"),
            (AlbumSort::Year, false) => (Icon::ArrowUp, "Oldest first"),
            (AlbumSort::Year, true) => (Icon::ArrowDown, "Newest first"),
            (AlbumSort::Added, false) => (Icon::ArrowUp, "Oldest first"),
            (AlbumSort::Added, true) => (Icon::ArrowDown, "Newest first"),
            (AlbumSort::Rating, false) => (Icon::ArrowUp, "Lowest first"),
            (AlbumSort::Rating, true) => (Icon::ArrowDown, "Highest first"),
        };
        let tip = if sort == AlbumSort::Random {
            "Shuffle the albums again"
        } else {
            "Reverse the order"
        };
        if theme::pill(ui, Some(icon), label, false)
            .on_hover_text(tip)
            .clicked()
        {
            if sort != AlbumSort::Random {
                *reversed = !*reversed;
            }
            reset = true;
            ui.ctx().request_repaint();
        }
    });
    reset
}

fn album_grid(
    ui: &mut Ui,
    display: AlbumGrid,
    catalog: &Catalog,
    art: &mut Artwork,
    albums: &[usize],
    context: TileContext<'_>,
    actions: &mut Vec<Action>,
) {
    let indexed = matches!(display.sections, AlbumSections::BySort(_));
    let width = ui.available_width() - 4.0 - if indexed { grid::JUMP } else { 0.0 };
    let min = display.size.min_width();
    let text = tile_text_height(ui, 2, display.detail.is_some());
    let metrics = grid::Metrics::fill(width, min, min * 1.7, 20.0, text);
    let signature = grid::Signature {
        items: albums.len(),
        first: albums.first().copied().unwrap_or(usize::MAX),
        last: albums.last().copied().unwrap_or(usize::MAX),
        source: albums.as_ptr() as usize,
        kind: match display.sections {
            AlbumSections::None => 0,
            AlbumSections::BySort(sort) => sort as u8 + 1,
            AlbumSections::ByCredit { .. } => u8::MAX,
        },
        columns: metrics.columns,
        row_height: metrics.row_height,
    };
    let mut events = Vec::new();
    grid::sectioned(
        ui,
        display.salt,
        display.reset,
        metrics,
        signature,
        |item| match display.sections {
            AlbumSections::None => None,
            AlbumSections::BySort(sort) => catalog.albums[albums[item]].section(sort),
            AlbumSections::ByCredit { album_artist_count } => {
                let title = if item < album_artist_count {
                    "As album artist"
                } else {
                    "Appears on"
                };
                Some(grid::SectionKey::Named(title))
            }
        },
        |ui, rect, item| {
            let album = albums[item];
            if !ui.is_rect_visible(rect) {
                return;
            }
            let detail = display
                .detail
                .and_then(|sort| catalog.albums[album].sort_detail(sort));
            album_tile(
                ui,
                rect,
                catalog,
                art,
                album,
                context,
                2,
                detail,
                &mut events,
            );
        },
    );
    tile_actions(catalog, events, actions);
}

fn tile_actions(catalog: &Catalog, events: Vec<TileEvent>, actions: &mut Vec<Action>) {
    for event in events {
        match event {
            TileEvent::Open(album) => {
                actions.push(Action::Go(Page::Album(catalog.albums[album].id)))
            }
            TileEvent::Play(album, shuffle) => actions.push(Action::Play {
                tracks: catalog.albums[album].tracks.clone(),
                start: if shuffle { None } else { Some(0) },
                shuffle: Some(shuffle),
            }),
            TileEvent::Enqueue(album, next) => actions.push(Action::Enqueue {
                tracks: catalog.albums[album].tracks.clone(),
                next,
            }),
            TileEvent::AddToPlaylist(album) => actions.push(Action::OpenPlaylistEdit(
                Selection::Album(catalog.albums[album].id),
            )),
            TileEvent::Artist(album) => {
                if let Some(artist) =
                    catalog.artist_by_name(&catalog.albums[album].artist, ArtistRole::Album)
                {
                    actions.push(Action::Go(Page::Artist(
                        ArtistRole::Album,
                        artist.key.clone(),
                    )));
                }
            }
            TileEvent::Favourite(album) => {
                actions.push(Action::ToggleFavourite(catalog.albums[album].id))
            }
        }
    }
}

// ---- shared page pieces ---------------------------------------------------

/// Height of the title row at the top of a page.
const HEADER: f32 = 34.0;

/// Space between the sidebar and the page content.
pub(super) const PAGE_GUTTER: f32 = 26.0;

/// The band at the top of the window with the sidebar, back and Now playing
/// buttons. On macOS it shares the title bar with the window buttons.
pub(super) const TOOLBAR: f32 = if cfg!(target_os = "macos") {
    40.0
} else {
    44.0
};
/// Extra breathing room around the search field when it moves to the toolbar.
const TOOLBAR_SEARCH_INSET: f32 = 4.0;
pub(super) const TOOLBAR_WITH_SEARCH: f32 = TOOLBAR + 2.0 * TOOLBAR_SEARCH_INSET;
/// The vertical centre of the toolbar buttons, from the top of the window.
const TOOLBAR_LINE: f32 = if cfg!(target_os = "macos") {
    20.0
} else {
    22.0
};
/// Where the first toolbar button starts, after the sidebar's edge and
/// clear of its resize handle.
pub(super) const TOOLBAR_START: f32 = 6.0;
/// Room the macOS window buttons take at the left of the toolbar when the
/// sidebar is hidden.
pub(super) const WINDOW_BUTTONS: f32 = 78.0;

/// A square toolbar button. `pressed` shows that what it opens is open.
fn toolbar_button(
    ui: &mut Ui,
    center: egui::Pos2,
    icon: Icon,
    name: &str,
    tip: &str,
    enabled: bool,
    pressed: bool,
) -> egui::Response {
    let colors = theme::colors(ui.ctx());
    let rect = Rect::from_center_size(center, Vec2::splat(28.0));
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, Id::unique(("toolbar", name)), sense);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, pressed, name));
    let hovered = enabled && response.hovered();
    let fill = if pressed {
        colors.surface_hi
    } else if hovered {
        colors.surface
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    // Clearly fainter than a button that does something.
    let ink = if !enabled {
        colors.faint.gamma_multiply(0.4)
    } else if pressed {
        colors.accent_text
    } else if hovered {
        colors.text
    } else {
        colors.muted
    };
    paint_icon(
        ui.painter(),
        Rect::from_center_size(center, Vec2::splat(17.0)),
        icon,
        ink,
    );
    theme::focus_ring(ui, &response, rect, CornerRadius::same(8));
    let response = response.on_hover_text(tip);
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

fn library_search_input(ui: &mut Ui, text: &mut String, searching: bool, focus: bool) -> bool {
    let colors = theme::colors(ui.ctx());
    // An accent outline while the results are on screen.
    let outline = if searching {
        Stroke::new(1.5, colors.accent_text)
    } else {
        Stroke::new(1.0, Color32::TRANSPARENT)
    };
    let search_frame = egui::Frame::new()
        .fill(colors.surface)
        .stroke(outline)
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(8, 3));
    search_frame
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                paint_icon(ui.painter(), rect, Icon::Search, colors.muted);
                let id = Id::unique("library-search");
                if focus {
                    ui.memory_mut(|memory| memory.request_focus(id));
                }
                let focused = ui.memory(|memory| memory.has_focus(id));
                let hint = text.is_empty() && !focused;
                let shortcut = hint.then(|| {
                    let keys = if cfg!(target_os = "macos") {
                        "⌘K"
                    } else {
                        "Ctrl K"
                    };
                    ui.painter()
                        .layout_no_wrap(keys.to_owned(), regular(Size::MICRO), colors.faint)
                });
                // Decided before typing changes the text: a Clear button that
                // appeared in the same frame as the first letter would push the
                // row past the sidebar, and the sidebar keeps that larger width.
                let clear = !text.is_empty();
                let right = match &shortcut {
                    _ if clear => 30.0,
                    Some(galley) => galley.size().x + 10.0 + ui.spacing().item_spacing.x,
                    None => 0.0,
                };
                let edit = egui::TextEdit::singleline(text)
                    .id(id)
                    .hint_text(RichText::new("Search").color(colors.faint))
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::symmetric(2, 6))
                    .align(Align2::LEFT_CENTER)
                    .desired_width(ui.available_width() - right);
                let response = ui.add(edit);
                if let Some(galley) = shortcut {
                    let size = galley.size() + vec2(10.0, 4.0);
                    let (cap, _) = ui.allocate_exact_size(size, Sense::hover());
                    ui.painter().rect_stroke(
                        cap,
                        CornerRadius::same(4),
                        Stroke::new(1.0, colors.line),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter()
                        .galley(cap.center() - galley.size() / 2.0, galley, colors.faint);
                }
                if clear
                    && theme::icon_button(ui, Icon::Close, 20.0, colors.muted, "Clear search")
                        .clicked()
                {
                    text.clear();
                    true
                } else {
                    response.changed()
                }
            })
            .inner
        })
        .inner
}

/// "Hide sidebar (⌥⌘S)" and the like.
fn sidebar_tip(hidden: bool) -> &'static str {
    match (hidden, cfg!(target_os = "macos")) {
        (true, true) => "Show sidebar (⌥⌘S)",
        (false, true) => "Hide sidebar (⌥⌘S)",
        (true, false) => "Show sidebar (Ctrl+Alt+S)",
        (false, false) => "Hide sidebar (Ctrl+Alt+S)",
    }
}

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
    let title = theme::line(
        ui.painter(),
        title,
        strong(Size::TITLE),
        colors.text,
        (right - slot.left()).max(8.0),
    );
    let top = slot.center().y - title.size().y / 2.0;
    let title = label_at(ui, "page-title", pos2(slot.left(), top), title);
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

/// Which part of the search results is showing.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum SearchTab {
    #[default]
    All,
    Artists,
    Albums,
    Songs,
    Playlists,
}

/// The role to open an artist in: the one the Artists page shows, when the
/// artist has it.
fn preferred_role(artist: &Artist, role: ArtistRole) -> ArtistRole {
    if artist.credits(role).is_some() {
        role
    } else if role == ArtistRole::Album {
        ArtistRole::Track
    } else {
        ArtistRole::Album
    }
}

/// "Album artist · Track artist", or whichever the artist is.
fn artist_roles(artist: &Artist) -> String {
    ArtistRole::ALL
        .into_iter()
        .filter(|role| artist.credits(*role).is_some())
        .map(ArtistRole::singular)
        .collect::<Vec<_>>()
        .join(" · ")
}

/// A heading over a group of search results, with an optional count and
/// Show all. Returns whether Show all was clicked.
fn search_heading(ui: &mut Ui, title: &str, found: Option<usize>, show_all: bool) -> bool {
    let colors = theme::colors(ui.ctx());
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(title)
                .font(strong(Size::HEADING))
                .color(colors.text),
        );
        if let Some(found) = found {
            ui.label(
                RichText::new(catalog::count(found, "", "").trim())
                    .font(regular(Size::BODY))
                    .color(colors.muted),
            );
        }
        if show_all {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                clicked = ui
                    .add(
                        egui::Button::new(
                            RichText::new("Show all")
                                .font(strong(Size::SMALL))
                                .color(colors.accent_text),
                        )
                        .frame(false),
                    )
                    .clicked();
            });
        }
    });
    ui.add_space(8.0);
    clicked
}

/// The card for the best match: a picture, the name, what it is, and Play.
fn top_result(
    ui: &mut Ui,
    catalog: &Catalog,
    art: &mut Artwork,
    top: catalog::TopResult,
    role: ArtistRole,
    actions: &mut Vec<Action>,
) {
    let colors = theme::colors(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 200.0), Sense::click());
    let (name, kind, detail, tracks, open) = match top {
        catalog::TopResult::Artist(index) => {
            let artist = &catalog.artists[index];
            let role = preferred_role(artist, role);
            let credits = artist.credits(role).unwrap();
            (
                artist.name.clone(),
                "Artist",
                artist_roles(artist),
                credits.tracks.clone(),
                Action::Go(Page::Artist(role, artist.key.clone())),
            )
        }
        catalog::TopResult::Album(index) => {
            let album = &catalog.albums[index];
            let detail = if album.year > 0 {
                format!("{} · {}", album.artist, album.year)
            } else {
                album.artist.clone()
            };
            (
                album.name.clone(),
                "Album",
                detail,
                album.tracks.clone(),
                Action::Go(Page::Album(album.id)),
            )
        }
        catalog::TopResult::Song(index) => {
            let track = catalog.track(index);
            let open = catalog
                .album_of(track)
                .map_or(Action::Go(Page::Songs), |album| {
                    Action::Go(Page::Album(album.id))
                });
            (
                track.title.clone(),
                "Song",
                catalog::artist_label(&track.artist).to_owned(),
                vec![index],
                open,
            )
        }
    };
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{kind}: {name}"))
    });
    let fill = if response.hovered() {
        colors.surface_hi
    } else {
        colors.surface
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(14),
        fill,
        Stroke::new(1.0, colors.line),
        egui::StrokeKind::Inside,
    );
    let picture = Rect::from_min_size(rect.min + vec2(20.0, 20.0), Vec2::splat(88.0));
    match top {
        catalog::TopResult::Artist(index) => {
            let artist = &catalog.artists[index];
            let artwork = artist
                .credits(preferred_role(artist, role))
                .map_or(0, |credits| credits.artwork);
            let texture = artist_texture(art, catalog, artist, artwork, ArtSize::Grid);
            artist_picture(painter, picture, texture, &artist.name, 44);
        }
        catalog::TopResult::Album(index) => {
            let album = &catalog.albums[index];
            let texture = art
                .get(album.artwork, ArtSize::Grid, &catalog.library)
                .map(|image| image.0);
            theme::cover(painter, picture, texture, 8);
        }
        catalog::TopResult::Song(index) => {
            let track = catalog.track(index);
            let artwork = catalog.album_of(track).map_or(track.artwork, |a| a.artwork);
            let texture = art
                .get(artwork, ArtSize::Grid, &catalog.library)
                .map(|image| image.0);
            theme::cover(painter, picture, texture, 8);
        }
    }
    let play_center = pos2(rect.right() - 44.0, rect.bottom() - 44.0);
    let text_width = play_center.x - 34.0 - rect.left() - 20.0;
    let title = clipped(
        painter,
        pos2(rect.left() + 20.0, picture.bottom() + 14.0),
        &name,
        strong(Size::TITLE),
        colors.text,
        text_width,
    );
    let badge = painter.layout_no_wrap(kind.to_owned(), strong(Size::SMALL), colors.text);
    let badge_rect = Rect::from_min_size(
        pos2(rect.left() + 20.0, title.bottom() + 8.0),
        badge.size() + vec2(16.0, 8.0),
    );
    painter.rect_filled(badge_rect, CornerRadius::same(10), colors.surface_hi);
    painter.galley(badge_rect.min + vec2(8.0, 4.0), badge, colors.text);
    clipped(
        painter,
        pos2(badge_rect.right() + 10.0, badge_rect.center().y - 8.0),
        &detail,
        regular(Size::BODY),
        colors.muted,
        text_width - badge_rect.width() - 10.0,
    );
    theme::focus_ring(ui, &response, rect, CornerRadius::same(14));
    let button = Rect::from_center_size(play_center, Vec2::splat(48.0));
    let play_response = ui.interact(button, Id::unique("search-top-play"), Sense::click());
    play_response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Play {name}"))
    });
    let fill = if play_response.hovered() {
        colors.accent_hi
    } else {
        colors.accent
    };
    ui.painter().circle_filled(play_center, 24.0, fill);
    paint_icon(
        ui.painter(),
        Rect::from_center_size(play_center + vec2(1.5, 0.0), Vec2::splat(20.0)),
        Icon::Play,
        theme::control_ink(colors.on_accent, fill),
    );
    theme::focus_ring(ui, &play_response, button, CornerRadius::same(24));
    let play = !tracks.is_empty()
        && play_response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Play")
            .clicked();
    if play {
        actions.push(Action::Play {
            tracks,
            start: Some(0),
            shuffle: Some(false),
        });
    } else if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        actions.push(open);
    }
}

/// A rounded pill for an artist in the search results: picture, name and roles.
fn artist_pill(ui: &mut Ui, catalog: &Catalog, art: &mut Artwork, artist: &Artist) -> bool {
    let colors = theme::colors(ui.ctx());
    let roles = artist_roles(artist);
    let name = ui
        .painter()
        .layout_no_wrap(artist.name.clone(), strong(Size::BODY), colors.text);
    let detail = ui
        .painter()
        .layout_no_wrap(roles.clone(), regular(Size::SMALL), colors.muted);
    let width = (name.size().x.max(detail.size().x) + 76.0).min(320.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 52.0), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            true,
            format!("{}, {roles}", artist.name),
        )
    });
    let fill = if response.hovered() {
        colors.surface_hi
    } else {
        colors.surface
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(26),
        fill,
        Stroke::new(1.0, colors.line),
        egui::StrokeKind::Inside,
    );
    let picture =
        Rect::from_center_size(pos2(rect.left() + 26.0, rect.center().y), Vec2::splat(36.0));
    let artwork = ArtistRole::ALL
        .into_iter()
        .find_map(|role| artist.credits(role))
        .map_or(0, |credits| credits.artwork);
    let texture = artist_texture(art, catalog, artist, artwork, ArtSize::Small);
    artist_picture(painter, picture, texture, &artist.name, 18);
    let x = picture.right() + 10.0;
    let room = rect.right() - x - 14.0;
    clipped(
        painter,
        pos2(x, rect.top() + 8.0),
        &artist.name,
        strong(Size::BODY),
        colors.text,
        room,
    );
    clipped(
        painter,
        pos2(x, rect.top() + 27.0),
        &roles,
        regular(Size::SMALL),
        colors.muted,
        room,
    );
    theme::focus_ring(ui, &response, rect, CornerRadius::same(26));
    response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// A playlist in the search results: its tile, title and song count.
fn playlist_row(ui: &mut Ui, catalog: &Catalog, art: &mut Artwork, index: usize) -> bool {
    let playlist = &catalog.library.playlists[index];
    let songs = count(playlist.tracks.len(), "song", "songs");
    nav_item_with(ui, 34.0, &playlist.title, None, false, |ui, lead| {
        let rect = Rect::from_min_size(
            pos2(lead.left() - 2.0, lead.center().y - 12.0),
            Vec2::splat(24.0),
        );
        playlist_thumb(ui, rect, playlist, art, catalog);
    })
    .on_hover_text(format!("{} · {songs}", playlist.title))
    .clicked()
}

/// A grid of round artist pictures. `role_of` picks the page an artist opens in.
#[allow(clippy::too_many_arguments)]
fn artist_grid(
    ui: &mut Ui,
    salt: &str,
    reset: bool,
    catalog: &Catalog,
    art: &mut Artwork,
    order: &[usize],
    size: CoverSize,
    role_of: impl Fn(&Artist) -> ArtistRole,
    actions: &mut Vec<Action>,
) {
    let width = (ui.available_width() - 4.0).max(1.0);
    let min = size.min_width() * 0.9;
    let metrics = grid::Metrics::fill(width, min, min * 1.6, 12.0, 52.0);
    let (columns, tile, gap) = (metrics.columns, metrics.tile, metrics.gap);
    let row_height = metrics.row_height;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = gap;
        grid_scroll(ui, salt, reset).show_rows(
            ui,
            row_height,
            order.len().div_ceil(columns),
            |ui, range| {
                for row in range {
                    let (rect, _) = ui.allocate_exact_size(vec2(width, row_height), Sense::hover());
                    for (column, &index) in order[row * columns..].iter().take(columns).enumerate()
                    {
                        let artist = &catalog.artists[index];
                        let left = rect.left() + column as f32 * (tile + gap);
                        let card =
                            Rect::from_min_size(pos2(left, rect.top()), vec2(tile, row_height));
                        if !ui.is_rect_visible(card) {
                            continue;
                        }
                        let role = role_of(artist);
                        let Some(credits) = artist.credits(role) else {
                            continue;
                        };
                        let texture =
                            artist_texture(art, catalog, artist, credits.artwork, ArtSize::Grid);
                        if artist_card(ui, card, artist, role, texture) {
                            actions.push(Action::Go(Page::Artist(role, artist.key.clone())));
                        }
                    }
                }
                ui.add_space(12.0);
            },
        );
    });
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

/// An album's details, with the way to its background text.
fn album_details(
    ui: &mut Ui,
    catalog: &Catalog,
    index: usize,
    edition: Option<&str>,
    actions: &mut Vec<Action>,
) {
    let colors = theme::colors(ui.ctx());
    let album = &catalog.albums[index];
    let mut rows: Vec<(&str, String)> = Vec::new();
    if album.year > 0 {
        rows.push(("Released", album.year.to_string()));
    }
    if let Some(edition) = edition {
        rows.push(("Edition", edition.to_owned()));
    }
    if album.discs.len() > 1 {
        rows.push(("Discs", album.discs.len().to_string()));
    }
    let types = format_names(catalog.album_types(index));
    if !types.is_empty() {
        rows.push(("Format", types.join(", ")));
    }
    rows.push(("Length", format_time(album.seconds)));
    if let Some(date) = album.added_label() {
        rows.push(("Added", date));
    }
    if album.rating() > 0 {
        rows.push(("Rating", format!("{} of 5", album.rating())));
    }
    egui::Frame::new()
        .fill(colors.bar)
        .stroke(Stroke::new(1.0, colors.line))
        .corner_radius(12)
        .inner_margin(16)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Details")
                    .font(strong(Size::LEAD))
                    .color(colors.text),
            );
            ui.add_space(6.0);
            egui::Grid::new(("album-details", album.id))
                .num_columns(2)
                .spacing(vec2(16.0, 7.0))
                .show(ui, |ui| {
                    for (label, value) in rows {
                        ui.label(
                            RichText::new(label)
                                .font(regular(Size::SMALL))
                                .color(colors.muted),
                        );
                        if label == "Released" {
                            if ui.link(&value).clicked() {
                                actions.push(Action::Go(Page::BrowseAlbums(BrowseGroup::Year(
                                    album.year,
                                ))));
                            }
                        } else {
                            ui.label(
                                RichText::new(value)
                                    .font(regular(Size::SMALL))
                                    .color(colors.text),
                            );
                        }
                        ui.end_row();
                    }
                });
            ui.add_space(10.0);
            if theme::pill(ui, Some(Icon::Info), "About this album", false).clicked() {
                actions.push(Action::Go(Page::Background(
                    super::discovery::Subject::Album(album.artist.clone(), album.name.clone()),
                )));
            }
        });
}

/// Up to four other albums by the album's artist.
fn more_albums(catalog: &Catalog, index: usize) -> Vec<usize> {
    let album = &catalog.albums[index];
    catalog
        .artist_by_name(&album.artist, ArtistRole::Album)
        .and_then(|artist| artist.credits(ArtistRole::Album))
        .map(|credits| {
            credits
                .albums
                .iter()
                .copied()
                .filter(|&other| other != index)
                .take(4)
                .collect()
        })
        .unwrap_or_default()
}

/// The tiles from [`more_albums`] with a link to the artist's page.
#[allow(clippy::too_many_arguments)]
fn album_more(
    ui: &mut Ui,
    catalog: &Catalog,
    art: &mut Artwork,
    index: usize,
    others: &[usize],
    context: TileContext<'_>,
    tiles: &mut Vec<TileEvent>,
    actions: &mut Vec<Action>,
) {
    let colors = theme::colors(ui.ctx());
    let album = &catalog.albums[index];
    let Some(artist) = catalog.artist_by_name(&album.artist, ArtistRole::Album) else {
        return;
    };
    if others.is_empty() {
        return;
    }
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("More by this artist")
                .font(strong(Size::LEAD))
                .color(colors.text),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let all = ui.add(
                egui::Button::new(
                    RichText::new("Show all")
                        .font(strong(Size::SMALL))
                        .color(colors.accent_text),
                )
                .frame(false),
            );
            if all
                .on_hover_text(format!("All albums by {}", artist.name))
                .clicked()
            {
                actions.push(Action::Go(Page::Artist(
                    ArtistRole::Album,
                    artist.key.clone(),
                )));
            }
        });
    });
    ui.add_space(8.0);
    let gap = 12.0;
    let width = ui.available_width();
    let tile = (width - gap) / 2.0;
    let height = tile + tile_text_height(ui, 2, false);
    let rows = others.len().div_ceil(2);
    let (area, _) =
        ui.allocate_exact_size(vec2(width, rows as f32 * (height + gap)), Sense::hover());
    for (slot, &other) in others.iter().enumerate() {
        let x = area.left() + (slot % 2) as f32 * (tile + gap);
        let y = area.top() + (slot / 2) as f32 * (height + gap);
        let rect = Rect::from_min_size(pos2(x, y), vec2(tile, height));
        album_tile(ui, rect, catalog, art, other, context, 2, None, tiles);
    }
}

/// How many albums each Home shelf keeps ready; a row shows as many as fit.
const SHELF_ALBUMS: usize = 12;

/// Space between the shelves on Home.
const SHELF_GAP: f32 = 30.0;

/// One row of album tiles on Home.
struct Shelf<'a> {
    title: &'a str,
    subtitle: Option<&'a str>,
    /// The text button at the right of the heading, with its tooltip.
    button: Option<(&'a str, &'a str)>,
    /// Shown instead of tiles when there are no albums.
    empty: &'a str,
    albums: &'a [usize],
    /// A detail line under each tile, as for this album sort.
    detail: Option<AlbumSort>,
}

/// A heading and one row of album tiles, as many as fit the width. Returns
/// whether the heading's button was clicked.
fn album_shelf(
    ui: &mut Ui,
    shelf: Shelf<'_>,
    catalog: &Catalog,
    art: &mut Artwork,
    size: CoverSize,
    context: TileContext<'_>,
    tiles: &mut Vec<TileEvent>,
) -> bool {
    let colors = theme::colors(ui.ctx());
    let mut clicked = false;
    // The same album can be on two shelves; each needs its own tile ids.
    ui.push_id(shelf.title, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(shelf.title)
                    .font(strong(Size::LEAD))
                    .color(colors.text),
            );
            if let Some((label, tip)) = shelf.button {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let button = ui.add(
                        egui::Button::new(
                            RichText::new(label)
                                .font(strong(Size::SMALL))
                                .color(colors.accent_text),
                        )
                        .frame(false),
                    );
                    clicked = button.on_hover_text(tip).clicked();
                });
            }
        });
        if let Some(subtitle) = shelf.subtitle {
            ui.label(RichText::new(subtitle).color(colors.muted));
        }
        ui.add_space(8.0);
        if shelf.albums.is_empty() {
            ui.label(RichText::new(shelf.empty).color(colors.muted));
            return;
        }
        let width = ui.available_width() - 4.0;
        let min = size.min_width();
        let text = tile_text_height(ui, 2, shelf.detail.is_some());
        let metrics = grid::Metrics::fill(width, min, min * 1.7, 20.0, text);
        let shown = metrics.columns.min(shelf.albums.len());
        let (area, _) = ui.allocate_exact_size(vec2(width, metrics.row_height), Sense::hover());
        for (slot, &album) in shelf.albums[..shown].iter().enumerate() {
            let x = area.left() + slot as f32 * (metrics.tile + metrics.gap);
            let rect =
                Rect::from_min_size(pos2(x, area.top()), vec2(metrics.tile, metrics.row_height));
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let detail = shelf
                .detail
                .and_then(|sort| catalog.albums[album].sort_detail(sort));
            album_tile(ui, rect, catalog, art, album, context, 2, detail, tiles);
        }
    });
    clicked
}

fn most_common<T: Ord>(values: impl Iterator<Item = T>, limit: usize) -> Vec<T> {
    let mut counts = BTreeMap::new();
    for value in values {
        *counts.entry(value).or_insert(0_usize) += 1;
    }
    let mut counts: Vec<_> = counts.into_iter().collect();
    counts.sort_by(|(a, a_count), (b, b_count)| b_count.cmp(a_count).then_with(|| a.cmp(b)));
    counts
        .into_iter()
        .take(limit)
        .map(|(value, _)| value)
        .collect()
}

fn home_browse(ui: &mut Ui, catalog: &Catalog, recent: &[usize], actions: &mut Vec<Action>) {
    let genres = most_common(
        recent.iter().flat_map(|&album| catalog.album_genres(album)),
        8,
    );
    let years = most_common(
        recent
            .iter()
            .map(|&album| catalog.albums[album].year)
            .filter(|&year| year != 0),
        6,
    );
    if genres.is_empty() && years.is_empty() {
        return;
    }
    ui.add_space(SHELF_GAP);
    ui.label(RichText::new("From your recent listening").font(strong(Size::LEAD)));
    ui.add_space(6.0);
    if !genres.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.weak("Genres");
            for genre in genres {
                if theme::pill(ui, None, genre, false).clicked() {
                    actions.push(Action::Go(Page::BrowseAlbums(BrowseGroup::Genre(
                        genre.to_owned(),
                    ))));
                }
            }
        });
    }
    if !years.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.weak("Release years");
            for year in years {
                if theme::pill(ui, None, &year.to_string(), false).clicked() {
                    actions.push(Action::Go(Page::BrowseAlbums(BrowseGroup::Year(year))));
                }
            }
        });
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
        egui::Popup::menu(&more).show(|ui| queue_commands(ui, tracks, actions));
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

    // ---- sidebar ----------------------------------------------------------

    pub(super) fn sidebar(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let colors = theme::colors(ui.ctx());
        // The button that hides the sidebar: on macOS level with the window
        // buttons at the top right, elsewhere beside the app name.
        let top = ui.max_rect();
        let center = if cfg!(target_os = "macos") {
            pos2(
                top.right() - 8.0,
                ui.ctx().content_rect().top() + TOOLBAR_LINE,
            )
        } else {
            pos2(top.right() - 8.0, top.top() + 18.0)
        };
        let tip = sidebar_tip(false);
        if toolbar_button(ui, center, Icon::Sidebar, "Hide sidebar", tip, true, false).clicked() {
            actions.push(Action::ToggleSidebar);
        }
        // On macOS the name sits under the window buttons: as much room above
        // it as below, so it neither crowds them nor drifts from the search
        // field. A full-screen window shows no buttons to keep clear of.
        if cfg!(target_os = "macos") && ui.input(|input| input.viewport().fullscreen) != Some(true)
        {
            ui.add_space(6.0);
        }
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            theme::brand_mark(ui, 36.0, colors);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new(APP_NAME)
                        .font(strong(Size::LEAD))
                        .color(colors.text),
                );
                ui.label(
                    RichText::new("Player for iBroadcast")
                        .font(regular(Size::MICRO))
                        .color(colors.muted),
                );
            });
        });
        ui.add_space(8.0);
        self.search_field(ui, actions);
        ui.add_space(12.0);

        let footer_height = 50.0
            + if self.audio_error.is_some() {
                22.0
            } else {
                0.0
            };
        let bottom = ui.max_rect().bottom();
        let room = (bottom - footer_height - ui.cursor().top() - 6.0).max(0.0);
        scroll_navigation(ui, room, |ui| self.nav_groups(ui, actions));
        let max = ui.max_rect();
        let footer = Rect::from_min_max(
            pos2(max.left(), bottom - footer_height),
            pos2(max.right(), bottom),
        );
        ui.scope_builder(UiBuilder::new().max_rect(footer), |ui| {
            self.sidebar_footer(ui, actions)
        });
    }

    fn search_field(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        // The query shows only while displaying its results. Typing on
        // another page starts a new search.
        let searching = self.page == Page::Search;
        let text = if searching {
            &mut self.query
        } else {
            &mut self.search_draft
        };
        let focus = std::mem::take(&mut self.search_focus);
        if library_search_input(ui, text, searching, focus) {
            if searching && self.query.trim().is_empty() {
                actions.push(Action::Back);
            } else if !searching && !self.search_draft.trim().is_empty() {
                self.query = std::mem::take(&mut self.search_draft);
                actions.push(Action::Go(Page::Search));
            }
        }
    }

    /// The Listen and Library groups.
    fn nav_groups(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let catalog = self.catalog.as_ref();
        let compilations = Page::BrowseAlbums(BrowseGroup::Compilations);
        let page = if matches!(self.page, Page::Album(_))
            && self
                .history
                .last()
                .is_some_and(|visit| !visit.now_open && visit.page == compilations)
        {
            &compilations
        } else {
            &self.page
        };
        let role = self.artist_role();
        let library = [
            (
                Icon::Note,
                "Songs",
                Page::Songs,
                catalog.map(|c| c.library.tracks.len()),
            ),
            (
                Icon::Album,
                "Albums",
                Page::Albums,
                catalog.map(|c| c.albums.len()),
            ),
            (
                Icon::Grid,
                "Compilations",
                compilations.clone(),
                catalog.map(Catalog::compilation_count),
            ),
            (
                Icon::Artist,
                "Artists",
                Page::Artists(role),
                catalog.map(|c| c.artist_count(role)),
            ),
        ];
        let listen = [
            (
                Icon::Star(false),
                "Favourites",
                Page::Collection(Collection::Favourites),
                None,
            ),
            (
                Icon::Clock,
                "Recently played",
                Page::Collection(Collection::Recent),
                None,
            ),
            (Icon::Grid, "Browse", Page::Browse, None),
            (
                Icon::Playlist,
                "Playlists",
                Page::Playlists,
                catalog.map(|c| c.playlist_count),
            ),
        ];
        for (title, items) in [
            ("LISTEN", listen.as_slice()),
            ("LIBRARY", library.as_slice()),
        ] {
            if title == "LIBRARY" {
                ui.add_space(GROUP_GAP);
            }
            section_label(ui, title);
            if title == "LISTEN"
                && nav_item(
                    ui,
                    Some(Icon::Home),
                    "Home",
                    None,
                    *page == Page::Home && !self.now_open,
                )
                .clicked()
            {
                actions.push(Action::Show(Page::Home));
            }
            if title == "LISTEN" {
                let icon = if self.now().1 {
                    Icon::Bars
                } else {
                    Icon::BarsStill
                };
                if nav_item(ui, Some(icon), "Now playing", None, self.now_open).clicked()
                    && !self.now_open
                {
                    actions.push(Action::ToggleNowPlaying);
                }
            }
            for (icon, label, target, n) in items.iter().cloned() {
                let selected = *page == target
                    || matches!(
                        (page, &target),
                        (Page::Album(_), Page::Albums)
                            | (Page::Playlist(_), Page::Playlists)
                            | (Page::Artists(_) | Page::Artist(..), Page::Artists(_))
                    )
                    || (target == Page::Browse
                        && matches!(page, Page::BrowseAlbums(group) if *group != BrowseGroup::Compilations));
                if nav_item(ui, Some(icon), label, n, selected && !self.now_open).clicked() {
                    actions.push(Action::Show(target));
                }
            }
        }
    }

    fn sidebar_footer(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let colors = theme::colors(ui.ctx());
        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.max_rect().top(),
            Stroke::new(1.0, colors.line),
        );
        ui.add_space(6.0);
        if let Some(error) = &self.audio_error {
            ui.scope(|ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                ui.visuals_mut().hyperlink_color = colors.warn;
                let reconnect =
                    RichText::new("No audio output. Click to reconnect").font(regular(Size::SMALL));
                if ui.link(reconnect).on_hover_text(error.as_str()).clicked() {
                    actions.push(Action::RecoverOutput);
                }
            });
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let width = (ui.available_width() - 36.0).max(80.0);
            let account = self.account_button(ui, width);
            egui::Popup::menu(&account).show(|ui| {
                ui.set_min_width(190.0);
                ui.add_space(2.0);
                self.show_ibroadcast_badge(ui, 120.0);
                ui.add_space(6.0);
                if ui.button("Account…").clicked() {
                    actions.push(Action::OpenAccount);
                    ui.close();
                }
                if ui.button("Settings…").clicked() {
                    actions.push(Action::OpenSettings);
                    ui.close();
                }
                ui.separator();
                if ui.button("Sign out…").clicked() {
                    actions.push(Action::AskSignOut);
                    ui.close();
                }
            });
            let update_available = self.updates.available().is_some();
            let tip = if update_available {
                "Update available · Open Settings"
            } else if cfg!(target_os = "macos") {
                "Settings (⌘,)"
            } else {
                "Settings (Ctrl+,)"
            };
            let settings = theme::icon_button(ui, Icon::Settings, 30.0, colors.muted, tip);
            settings.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), "Settings")
            });
            if update_available {
                ui.painter().circle_filled(
                    settings.rect.right_top() + vec2(-5.0, 5.0),
                    3.0,
                    colors.accent_text,
                );
            }
            if settings.clicked() {
                actions.push(if update_available {
                    Action::OpenUpdates
                } else {
                    Action::OpenSettings
                });
            }
        });
    }

    /// The signed-in account: an initial, the username and the plan. It opens the account menu.
    fn account_button(&self, ui: &mut Ui, width: f32) -> egui::Response {
        let colors = theme::colors(ui.ctx());
        let library = self.catalog.as_ref().map(|c| &c.library);
        let name = library
            .map(|l| l.username.as_str())
            .filter(|n| !n.is_empty())
            .unwrap_or("iBroadcast");
        let plan = if self.loading.is_some() {
            "Updating library…"
        } else {
            match library.map(|l| l.premium) {
                Some(true) => "iBroadcast Premium",
                Some(false) => "iBroadcast Free",
                None => "Signed in",
            }
        };
        let (rect, response) = ui.allocate_exact_size(vec2(width, 40.0), Sense::click());
        let label = format!("Account: {name}, {plan}");
        let enabled = ui.is_enabled();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label));
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            if response.hovered()
                || egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response))
            {
                painter.rect_filled(rect, CornerRadius::same(8), colors.surface);
            }
            let avatar = Rect::from_center_size(
                pos2(rect.left() + 20.0, rect.center().y),
                Vec2::splat(30.0),
            );
            painter.circle_filled(avatar.center(), 15.0, colors.accent);
            let initial = name
                .chars()
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_default();
            painter.text(
                avatar.center(),
                Align2::CENTER_CENTER,
                initial,
                strong(Size::BODY),
                colors.on_accent,
            );
            let x = avatar.right() + 10.0;
            let text_width = rect.right() - x - 6.0;
            clipped(
                painter,
                pos2(x, rect.top() + 3.0),
                name,
                strong(Size::BODY),
                colors.text,
                text_width,
            );
            clipped(
                painter,
                pos2(x, rect.top() + 21.0),
                plan,
                regular(Size::SMALL),
                colors.muted,
                text_width,
            );
            theme::focus_ring(ui, &response, rect, CornerRadius::same(8));
        }
        response
            .on_hover_text("Account, settings and sign out")
            .on_hover_cursor(CursorIcon::PointingHand)
    }

    /// The toolbar band above the page: the sidebar button when the sidebar
    /// is hidden, Back, and Now playing while something is playing. Its empty
    /// part moves the window, like a title bar.
    pub(super) fn toolbar(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let band = ui.max_rect();
        let drag = ui.interact(
            ui.clip_rect(),
            Id::unique("toolbar-drag"),
            Sense::CLICK | Sense::DRAG,
        );
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        }
        let y = ui.ctx().content_rect().top() + TOOLBAR_LINE;
        let mut x = band.left() + 14.0;
        if self.settings.sidebar_hidden {
            let tip = sidebar_tip(true);
            if toolbar_button(
                ui,
                pos2(x, y),
                Icon::Sidebar,
                "Show sidebar",
                tip,
                true,
                false,
            )
            .clicked()
            {
                actions.push(Action::ToggleSidebar);
            }
            x += 34.0;
        }
        let can_go_back = self.now_open || !self.history.is_empty();
        let tip = if self.now_open {
            "Back to library (Esc)"
        } else {
            "Back (Esc)"
        };
        if toolbar_button(ui, pos2(x, y), Icon::Back, "Back", tip, can_go_back, false).clicked() {
            actions.push(if self.now_open {
                Action::ToggleNowPlaying
            } else {
                Action::Back
            });
        }
        x += 34.0;
        if self.queue.current_entry().is_some() {
            let (_, playing) = self.now();
            let icon = if playing { Icon::Bars } else { Icon::BarsStill };
            let tip = if cfg!(target_os = "macos") {
                "Now playing (⌘L)"
            } else {
                "Now playing (Ctrl+L)"
            };
            if toolbar_button(
                ui,
                pos2(x, y),
                icon,
                "Now playing",
                tip,
                true,
                self.now_open,
            )
            .clicked()
            {
                actions.push(Action::ToggleNowPlaying);
            }
            x += 34.0;
        }
        if self.settings.sidebar_hidden {
            let start = x + 12.0;
            let width = (band.right() - start).clamp(0.0, 320.0);
            let left = (band.center().x - width * 0.5).max(start);
            let center = pos2(left + width * 0.5, y + TOOLBAR_SEARCH_INSET);
            let field = Rect::from_center_size(center, vec2(width, 34.0));
            ui.scope_builder(UiBuilder::new().max_rect(field), |ui| {
                self.search_field(ui, actions);
            });
        }
    }

    /// The saved library still opens when iBroadcast refuses the session, but
    /// nothing plays or updates until the user signs in again.
    fn session_ended(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let refused = self.library_error == Some(Failure::Auth)
            || self.player.output.snapshot().phase == Phase::Failed(Failure::Auth);
        if self.catalog.is_none() || !refused {
            return;
        }
        let colors = theme::colors(ui.ctx());
        theme::panel(colors.surface, egui::Margin::symmetric(10, 6)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("iBroadcast refused the session")
                        .strong()
                        .color(colors.warn),
                );
                if ui
                    .button("Sign in again")
                    .on_hover_text("Your queue, favourites and mixes return after you sign in.")
                    .clicked()
                {
                    actions.push(Action::SignOut);
                }
            });
        });
        ui.add_space(6.0);
    }

    pub(super) fn playback_recovery(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        self.session_ended(ui, actions);
        let snapshot = self.player.output.snapshot();
        let Some(error) = playback_interruption(&snapshot) else {
            return;
        };
        let colors = theme::colors(ui.ctx());
        theme::panel(colors.surface, egui::Margin::symmetric(10, 6)).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("Playback interrupted")
                        .strong()
                        .color(colors.warn),
                )
                .on_hover_text(recovery_details(&snapshot, error));
                recovery_options(ui, snapshot.track_key, actions);
            });
        });
        ui.add_space(6.0);
    }

    // ---- pages ------------------------------------------------------------

    pub(super) fn main(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        if self.catalog.is_none() {
            match &self.library_error {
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
            self.page,
            Page::Album(_)
                | Page::Artist(..)
                | Page::Playlist(_)
                | Page::BrowseAlbums(_)
                | Page::Background(_)
                | Page::NewMix
                | Page::Mix(_)
        ) {
            if let Some(origin) = self.history.last() {
                let label = if origin.now_open {
                    "Now playing".to_owned()
                } else {
                    self.origin_label(&origin.page)
                };
                if ui.link(format!("‹  {label}")).clicked() {
                    actions.push(Action::Back);
                }
                ui.add_space(4.0);
            } else if matches!(self.page, Page::Album(_)) && ui.link("‹  Albums").clicked() {
                actions.push(Action::Show(Page::Albums));
            } else if matches!(self.page, Page::Playlist(_)) && ui.link("‹  Playlists").clicked()
            {
                actions.push(Action::Show(Page::Playlists));
            }
        }
        match self.page.clone() {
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

    fn browse_page(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let can_mix = self.mixes_available();
        let browse = &mut self.browse;
        let previous = browse.kind;
        let header = header_slot(ui);
        ui.horizontal(|ui| {
            for kind in [BrowseKind::Genres, BrowseKind::Tags, BrowseKind::Years] {
                if theme::chip(ui, kind.label(), browse.kind == kind).clicked() {
                    browse.kind = kind;
                }
            }
        });
        let mut reset = browse.kind != previous;
        let years = browse.kind == BrowseKind::Years;
        if reset {
            browse.query.clear();
            browse.sort = if years {
                BrowseSort::Name
            } else {
                BrowseSort::Tracks
            };
            browse.reversed = false;
        }
        let label = browse.kind.label();
        ui.add_space(8.0);
        let singular = match browse.kind {
            BrowseKind::Genres => "genre",
            BrowseKind::Tags => "tag",
            BrowseKind::Years => "year",
        };
        let plural = label.to_ascii_lowercase();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let search_width = ui.available_width().clamp(120.0, 360.0);
            reset |= theme::search_field(
                ui,
                &mut browse.query,
                &format!("Search {plural}"),
                "browse-search",
                search_width,
            )
            .changed();
            ui.add_space(6.0);
            // The same buttons and direction as album sorting.
            for (sort, label, help) in [
                (
                    BrowseSort::Tracks,
                    "Tracks",
                    "Sort by the number of tracks.",
                ),
                (
                    BrowseSort::Albums,
                    "Albums",
                    "Sort by the number of albums.",
                ),
                if years {
                    (BrowseSort::Name, "Year", "Sort by year.")
                } else {
                    (BrowseSort::Name, "Name", "Sort by name.")
                },
            ] {
                let active = browse.sort == sort;
                if theme::chip(ui, label, active).on_hover_text(help).clicked() && !active {
                    browse.sort = sort;
                    browse.reversed = false;
                    reset = true;
                }
            }
            ui.add_space(6.0);
            let descending = browse.sort.descending(years, browse.reversed);
            let (icon, label) = match (browse.sort, years, descending) {
                (BrowseSort::Name, false, false) => (Icon::ArrowUp, "A to Z"),
                (BrowseSort::Name, false, true) => (Icon::ArrowDown, "Z to A"),
                (BrowseSort::Name, true, false) => (Icon::ArrowUp, "Oldest first"),
                (BrowseSort::Name, true, true) => (Icon::ArrowDown, "Newest first"),
                (_, _, true) => (Icon::ArrowDown, "Most first"),
                (_, _, false) => (Icon::ArrowUp, "Fewest first"),
            };
            if theme::pill(ui, Some(icon), label, false)
                .on_hover_text("Reverse the order")
                .clicked()
            {
                browse.reversed = !browse.reversed;
                reset = true;
            }
        });
        if reset {
            browse.rows = None;
        }
        let groups = self.catalog.as_mut().unwrap().groups(browse.kind);
        let rows = browse.rows.get_or_insert_with(|| {
            let descending = browse.sort.descending(years, browse.reversed);
            GroupSummary::order(groups, &browse.query, browse.sort, descending)
        });
        let found = count(rows.len(), singular, &plural);
        page_header_in(ui, header, "Browse", &found, |ui| {
            if can_mix && theme::pill(ui, None, "New mix", false).clicked() {
                actions.push(Action::Go(Page::NewMix));
            }
        });
        ui.add_space(14.0);
        if rows.is_empty() {
            centered_message(ui, false, &format!("No {plural} found"), "");
            return;
        }

        // Years sorted by year fall into decades, with a jump index.
        let decades = years && browse.sort == BrowseSort::Name;
        let width = ui.available_width() - 4.0 - if decades { grid::JUMP } else { 0.0 };
        // Wide enough for most names and both counts on one line each.
        let metrics = grid::Metrics::fill(width, 210.0, 10_000.0, 14.0, 0.0);
        let metrics = grid::Metrics {
            row_height: if years { 72.0 } else { 64.0 },
            ..metrics
        };
        let most = rows
            .iter()
            .map(|&index| groups[index].albums)
            .max()
            .unwrap_or(1)
            .max(1);
        let signature = grid::Signature {
            items: rows.len(),
            first: rows.first().copied().unwrap_or(usize::MAX),
            last: rows.last().copied().unwrap_or(usize::MAX),
            source: rows.as_ptr() as usize,
            kind: browse.kind as u8 * 8 + browse.sort as u8 + 4 * browse.reversed as u8,
            columns: metrics.columns,
            row_height: metrics.row_height,
        };
        let kind = browse.kind;
        grid::sectioned(
            ui,
            "browse-groups",
            reset,
            metrics,
            signature,
            |item| decades.then(|| grid::SectionKey::Decade(groups[rows[item]].year() / 10 * 10)),
            |ui, rect, item| {
                let group = &groups[rows[item]];
                let share = years.then(|| group.albums as f32 / most as f32);
                if group_card(ui, rect, group, share) {
                    let group = match kind {
                        BrowseKind::Genres => BrowseGroup::Genre(group.name.clone()),
                        BrowseKind::Tags => BrowseGroup::Tag(group.name.clone()),
                        BrowseKind::Years => BrowseGroup::Year(group.year()),
                    };
                    actions.push(Action::Go(Page::BrowseAlbums(group)));
                }
            },
        );
    }

    pub(super) fn queue_preview(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let colors = theme::colors(ui.ctx());
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Up next")
                    .font(strong(Size::HEADING))
                    .color(colors.text),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::icon_button(ui, Icon::Close, 28.0, colors.muted, "Close Up next")
                    .clicked()
                {
                    actions.push(Action::ToggleQueuePanel);
                }
            });
        });
        ui.add_space(14.0);

        let (_, playing) = self.now();
        eyebrow(ui, "NOW PLAYING");
        ui.add_space(6.0);
        match self.queue.current_entry() {
            Some(entry) => {
                let track = &entry.track;
                let catalog = self.catalog.as_ref();
                let album = catalog.and_then(|c| c.album_of(track));
                let (rect, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::click());
                let enabled = album.is_some();
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Link,
                        enabled,
                        format!("Now playing: {}. Go to {}", track.title, track.album),
                    )
                });
                let fill = if response.hovered() && enabled {
                    colors.surface_hi
                } else {
                    colors.surface
                };
                ui.painter().rect_filled(rect, CornerRadius::same(10), fill);
                let cover = Rect::from_min_size(
                    pos2(rect.left() + 9.0, rect.center().y - 22.0),
                    Vec2::splat(44.0),
                );
                let texture = catalog.and_then(|c| {
                    let artwork = album.map_or(track.artwork, |a| a.artwork);
                    self.art
                        .get(artwork, ArtSize::Small, &c.library)
                        .map(|image| image.0)
                });
                theme::cover(ui.painter(), cover, texture, 6);
                let x = cover.right() + 11.0;
                let width = rect.right() - x - if playing { 34.0 } else { 10.0 };
                clipped(
                    ui.painter(),
                    pos2(x, rect.center().y - 18.0),
                    &track.title,
                    strong(Size::BODY),
                    colors.accent_text,
                    width,
                );
                let artist = catalog::artist_label(&track.artist);
                let line = if track.album.is_empty() {
                    artist.to_owned()
                } else {
                    format!("{artist} · {}", track.album)
                };
                clipped(
                    ui.painter(),
                    pos2(x, rect.center().y + 2.0),
                    &line,
                    regular(Size::SMALL),
                    colors.muted,
                    width,
                );
                if playing {
                    let bars = Rect::from_center_size(
                        pos2(rect.right() - 20.0, rect.center().y),
                        Vec2::splat(16.0),
                    );
                    paint_icon(ui.painter(), bars, Icon::Bars, colors.accent_text);
                }
                theme::focus_ring(ui, &response, rect, CornerRadius::same(10));
                if response.on_hover_cursor(CursorIcon::PointingHand).clicked()
                    && let Some(album) = album
                {
                    actions.push(Action::Go(Page::Album(album.id)));
                }
            }
            None => {
                ui.label(
                    RichText::new("Nothing playing")
                        .font(regular(Size::BODY))
                        .color(colors.faint),
                );
            }
        }
        ui.add_space(18.0);

        let start = self
            .queue
            .current
            .map_or(0, |c| c + 1)
            .min(self.queue.len());
        let upcoming = &self.queue.items[start..];
        let mut title = "NEXT".to_owned();
        if !upcoming.is_empty() {
            let seconds: f64 = upcoming.iter().map(|e| e.track.seconds).sum();
            title = format!(
                "NEXT · {} · {}",
                count(upcoming.len(), "song", "songs"),
                format_length(seconds)
            )
            .to_uppercase();
        }
        ui.horizontal(|ui| {
            eyebrow(ui, &title);
            if !upcoming.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let clear = ui
                        .add(
                            egui::Button::new(
                                RichText::new("Clear")
                                    .font(strong(Size::SMALL))
                                    .color(colors.accent_text),
                            )
                            .frame(false),
                        )
                        .on_hover_text("Remove every song after the one playing");
                    clear.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, "Clear Up next")
                    });
                    if clear.clicked() {
                        actions.push(Action::QueueClear);
                    }
                });
            }
        });
        ui.add_space(6.0);

        let footer = 40.0;
        let height = (ui.available_height() - footer - 10.0).max(0.0);
        if upcoming.is_empty() {
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            let text = if self.queue.is_empty() {
                "Double-click a song, or use Play on an album or playlist."
            } else {
                "Nothing after this song."
            };
            let galley = ui.painter().layout(
                text.to_owned(),
                regular(Size::SMALL),
                colors.faint,
                rect.width() - 24.0,
            );
            ui.painter().galley(
                pos2(rect.center().x - galley.size().x / 2.0, rect.top() + 18.0),
                galley,
                colors.faint,
            );
        } else {
            self.up_next_rows(ui, start, height, actions);
        }
        ui.add_space(10.0);
        ui.vertical_centered(|ui| {
            if theme::pill(ui, Some(Icon::Queue), "Open full queue", false).clicked() {
                actions.push(Action::Go(Page::Queue));
            }
        });
    }

    /// The songs after the playing one. Drag a row to move it.
    fn up_next_rows(&mut self, ui: &mut Ui, start: usize, height: f32, actions: &mut Vec<Action>) {
        const HEIGHT: f32 = 50.0;
        let colors = theme::colors(ui.ctx());
        let catalog = self.catalog.as_ref();
        let rows = &self.queue.items[start..];
        let art = &mut self.art;
        let drag_id = Id::unique("up-next-drag");
        let dragging: Option<u64> = ui.data(|data| data.get_temp(drag_id));
        let dragged = dragging.and_then(|uid| rows.iter().position(|e| e.uid == uid));
        let pointer = ui.ctx().pointer_interact_pos();
        let released = ui.input(|input| input.pointer.any_released());
        let enabled = ui.is_enabled();
        let mut slot = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical()
                .id_salt("up-next")
                .auto_shrink([false, false])
                .max_height(height)
                .min_scrolled_height(height)
                .show_rows(ui, HEIGHT, rows.len(), |ui, range| {
                    let origin = ui.cursor().top() - range.start as f32 * HEIGHT;
                    let width = ui.available_width();
                    for index in range {
                        let entry = &rows[index];
                        let track = &entry.track;
                        let (rect, response) =
                            ui.allocate_exact_size(vec2(width, HEIGHT), Sense::click_and_drag());
                        let label = format!("{}, {}", track.title, track.artist);
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::ListItem, enabled, &label)
                        });
                        let moving = dragged == Some(index);
                        let hovered = dragging.is_none() && ui.rect_contains_pointer(rect);
                        let painter = ui.painter();
                        if moving || hovered {
                            let fill = if moving {
                                colors.surface_hi
                            } else {
                                colors.surface
                            };
                            painter.rect_filled(rect, CornerRadius::same(8), fill);
                        }
                        if moving || hovered {
                            // A grip of six dots.
                            for (column, row) in (0..2).flat_map(|c| (0..3).map(move |r| (c, r))) {
                                painter.circle_filled(
                                    pos2(
                                        rect.left() + 7.0 + column as f32 * 4.0,
                                        rect.center().y - 4.0 + row as f32 * 4.0,
                                    ),
                                    1.2,
                                    colors.faint,
                                );
                            }
                        }
                        let cover = Rect::from_min_size(
                            pos2(rect.left() + 18.0, rect.center().y - 19.0),
                            Vec2::splat(38.0),
                        );
                        let texture = catalog.and_then(|c| {
                            let artwork = c.album_of(track).map_or(track.artwork, |a| a.artwork);
                            art.get(artwork, ArtSize::Small, &c.library)
                                .map(|image| image.0)
                        });
                        theme::cover(painter, cover, texture, 5);
                        let x = cover.right() + 10.0;
                        let text_width = rect.right() - x - 48.0;
                        clipped(
                            painter,
                            pos2(x, rect.center().y - 17.0),
                            &track.title,
                            regular(Size::BODY),
                            colors.text,
                            text_width,
                        );
                        clipped(
                            painter,
                            pos2(x, rect.center().y + 2.0),
                            catalog::artist_label(&track.artist),
                            regular(Size::SMALL),
                            colors.muted,
                            text_width,
                        );
                        if hovered || response.has_focus() {
                            let close = Rect::from_center_size(
                                pos2(rect.right() - 20.0, rect.center().y),
                                Vec2::splat(28.0),
                            );
                            let mut child = ui.new_child(UiBuilder::new().max_rect(close));
                            if theme::icon_button(
                                &mut child,
                                Icon::Close,
                                28.0,
                                colors.muted,
                                "Remove from Up next",
                            )
                            .clicked()
                            {
                                actions.push(Action::QueueRemove(vec![start + index]));
                            }
                        } else if track.seconds > 0.0 {
                            ui.painter().text(
                                pos2(rect.right() - 10.0, rect.center().y),
                                Align2::RIGHT_CENTER,
                                format_time(track.seconds),
                                regular(Size::SMALL),
                                colors.muted,
                            );
                        }
                        theme::focus_ring_inside(ui, &response, rect, CornerRadius::same(8));
                        if response.drag_started() {
                            ui.data_mut(|data| data.insert_temp(drag_id, entry.uid));
                        }
                        let keys = response.has_focus().then(|| {
                            ui.input(|input| {
                                (
                                    input.key_pressed(egui::Key::Enter),
                                    input.key_pressed(egui::Key::Delete)
                                        || input.key_pressed(egui::Key::Backspace),
                                )
                            })
                        });
                        if response.double_clicked() || keys.is_some_and(|k| k.0) {
                            actions.push(Action::QueueJump(start + index));
                        }
                        if keys.is_some_and(|k| k.1) {
                            actions.push(Action::QueueRemove(vec![start + index]));
                        }
                        let response = if dragging.is_some() {
                            response.on_hover_cursor(CursorIcon::Grabbing)
                        } else {
                            response
                                .on_hover_cursor(CursorIcon::Grab)
                                .on_hover_text("Double-click to play. Drag to move.")
                        };
                        response.context_menu(|ui| {
                            if ui.button("Play now").clicked() {
                                actions.push(Action::QueueJump(start + index));
                            }
                            if ui.button("Remove from Up next").clicked() {
                                actions.push(Action::QueueRemove(vec![start + index]));
                            }
                        });
                    }
                    if let (Some(from), Some(pointer)) = (dragged, pointer) {
                        // Where the row would land, as a line between two rows.
                        let at = ((pointer.y - origin) / HEIGHT)
                            .round()
                            .clamp(0.0, rows.len() as f32);
                        let y = origin + at * HEIGHT;
                        ui.painter().hline(
                            ui.max_rect().x_range(),
                            y,
                            Stroke::new(2.0, colors.accent_text),
                        );
                        slot = Some((from, at as usize));
                        // Scroll while the row is held near the top or bottom edge.
                        let clip = ui.clip_rect();
                        let edge = if pointer.y < clip.top() + 28.0 {
                            8.0
                        } else if pointer.y > clip.bottom() - 28.0 {
                            -8.0
                        } else {
                            0.0
                        };
                        if edge != 0.0 {
                            ui.scroll_with_delta(vec2(0.0, edge));
                            ui.ctx().request_repaint();
                        }
                    }
                });
        });
        if dragging.is_some() && (released || dragged.is_none()) {
            ui.data_mut(|data| data.remove::<u64>(drag_id));
            if released && let Some((from, at)) = slot {
                let to = if at > from { at - 1 } else { at };
                if to != from {
                    actions.push(Action::QueueMove {
                        from: start + from,
                        to: start + to,
                    });
                }
            }
        }
    }

    fn collection_page(&mut self, ui: &mut Ui, group: Collection, actions: &mut Vec<Action>) {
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
            self.collection_rows = Some((group.clone(), Arc::new(rows)));
        }
        let rows = self.collection_rows.as_ref().unwrap().1.clone();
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
                    picked: &self.picked,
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
            &mut self.picked,
            None,
            actions,
        );
    }

    fn songs_page(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let (sort, descending) = self.song_sort;
        let now = self.now();
        let playlist_actions = self.playlist_action_available();
        let catalog = self.catalog.as_mut().unwrap();
        let (order, seconds) = catalog.filtered_song_order(sort, descending, &self.songs_query);
        let subtitle = format!(
            "{} · {}",
            count(order.len(), "song", "songs"),
            format_length(seconds)
        );
        page_header(ui, "Songs", &subtitle, |ui| {
            if self.songs_query.trim().is_empty() {
                play_buttons_reversed(ui, &order, actions);
            } else {
                let count = count(order.len(), "song", "songs");
                let (play, shuffle) = (format!("Play {count}"), format!("Shuffle {count}"));
                play_buttons_with_labels(ui, &order, actions, true, [&play, &shuffle]);
            }
        });
        let search = theme::search_field(
            ui,
            &mut self.songs_query,
            "Search songs by title, artist or album",
            "songs-query",
            ui.available_width().min(480.0),
        );
        let order = if search.changed() {
            ui.ctx().request_repaint();
            catalog
                .filtered_song_order(sort, descending, &self.songs_query)
                .0
        } else {
            order
        };
        ui.add_space(8.0);
        if order.is_empty() && !self.songs_query.trim().is_empty() {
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
                picked: &self.picked,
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
            &mut self.picked,
            None,
            actions,
        );
    }

    fn new_mix_page(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        page_header(ui, "New mix", "", |_| {});
        if self.mixes_available()
            && let Some(mix) =
                self.mix_draft
                    .show(ui, self.catalog.as_ref().unwrap(), &self.listening.mixes)
        {
            actions.push(Action::SaveMix(mix));
        }
    }

    fn mix_page(&mut self, ui: &mut Ui, name: &str, actions: &mut Vec<Action>) {
        let Some(mix) = self.listening.mixes.iter().find(|mix| mix.name == name) else {
            centered_message(ui, false, "This mix is unavailable", "");
            return;
        };
        let now = self.now();
        let playlist_actions = self.playlist_action_available();
        let catalog = self.catalog.as_mut().unwrap();
        let rows = self
            .mix_rows
            .get_or_insert_with(|| Arc::new(mix.matching_tracks(catalog)));
        page_header(ui, name, &count(rows.len(), "song", "songs"), |ui| {
            if !rows.is_empty() {
                play_buttons_reversed(ui, rows, actions);
            }
        });
        ui.weak(mix.rules());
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
                picked: &self.picked,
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
        row_actions(catalog, rows, None, events, &mut self.picked, None, actions);
    }

    /// The start page: recent albums and ways into the library.
    fn home_page(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let can_mix = self.mixes_available();
        let context = TileContext {
            playing_album: self.playing_album(),
            playlist_actions: self.playlist_action_available(),
            favourites: &self.listening.albums,
        };
        let size = self.settings.cover_size;
        let catalog = self.catalog.as_mut().unwrap();
        let recent = catalog.recent_albums(&self.listening.recent, SHELF_ALBUMS);
        let added = catalog.recently_added(SHELF_ALBUMS);
        let rated = catalog.five_star_albums(SHELF_ALBUMS);
        let recommended = catalog.home_recommendation(&recent, false);
        let albums = catalog.albums.len();
        let picks = self
            .home_picks
            .get_or_insert_with(|| catalog.random_albums(SHELF_ALBUMS));
        picks.retain(|&album| album < albums);
        let picks = picks.clone();
        let catalog = &*catalog;
        page_header(
            ui,
            "Home",
            &format!(
                "{} · {}",
                count(albums, "album", "albums"),
                count(catalog.library.tracks.len(), "song", "songs")
            ),
            |ui| {
                if can_mix && theme::pill(ui, None, "New mix", false).clicked() {
                    actions.push(Action::Go(Page::NewMix));
                }
            },
        );
        let recommendation_note = recommended
            .as_ref()
            .map(|row| format!("Shares genres with {}", catalog.albums[row.seed].name));
        let added_empty = if !catalog.library.has_album_metadata() {
            if self.loading.is_some() {
                "Loading upload dates…"
            } else {
                "Upload dates need a library update. Reload the library to see them."
            }
        } else {
            "No upload dates in your albums"
        };
        let mut tiles = Vec::new();
        let (mut all_recent, mut all_added, mut reshuffle, mut refresh) =
            (false, false, false, false);
        egui::ScrollArea::vertical()
            .id_salt("home")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Keeps heading buttons clear of the floating scroll bar.
                ui.set_max_width(ui.available_width() - 12.0);
                ui.add_space(6.0);
                if !self.listening.mixes.is_empty() {
                    ui.label(RichText::new("Your mixes").font(strong(Size::HEADING)));
                    ui.horizontal_wrapped(|ui| {
                        for mix in &self.listening.mixes {
                            if theme::pill(ui, Some(Icon::Playlist), &mix.name, false)
                                .on_hover_text(mix.rules())
                                .clicked()
                            {
                                actions.push(Action::Go(Page::Mix(mix.name.clone())));
                            }
                        }
                    });
                    ui.add_space(SHELF_GAP);
                }
                let mut show = |ui: &mut Ui, shelf| {
                    album_shelf(ui, shelf, catalog, &mut self.art, size, context, &mut tiles)
                };
                all_recent = show(
                    ui,
                    Shelf {
                        title: "Recently played",
                        subtitle: None,
                        button: (!recent.is_empty())
                            .then_some(("Show all", "All recently played songs")),
                        empty: "Albums you play show up here.",
                        albums: &recent,
                        detail: None,
                    },
                );
                ui.add_space(SHELF_GAP);
                all_added = show(
                    ui,
                    Shelf {
                        title: "Recently added",
                        subtitle: None,
                        button: (!added.is_empty())
                            .then_some(("Show all", "All albums, newest uploads first")),
                        empty: added_empty,
                        albums: &added,
                        detail: Some(AlbumSort::Added),
                    },
                );
                if let Some(row) = &recommended {
                    ui.add_space(SHELF_GAP);
                    refresh = show(
                        ui,
                        Shelf {
                            title: "Recommended albums",
                            subtitle: recommendation_note.as_deref(),
                            button: (recent.len() > 1 || row.albums.len() > 1).then_some((
                                "Refresh",
                                "Suggest different albums from your library",
                            )),
                            empty: "",
                            albums: &row.albums,
                            detail: None,
                        },
                    );
                }
                home_browse(ui, catalog, &recent, actions);
                if !rated.is_empty() {
                    ui.add_space(SHELF_GAP);
                    show(
                        ui,
                        Shelf {
                            title: "Five-star albums",
                            subtitle: None,
                            button: None,
                            empty: "",
                            albums: &rated,
                            detail: None,
                        },
                    );
                }
                ui.add_space(SHELF_GAP);
                reshuffle = show(
                    ui,
                    Shelf {
                        title: "Random picks",
                        subtitle: None,
                        button: (albums > 1).then_some(("Shuffle again", "Pick other albums")),
                        empty: "No albums in your library",
                        albums: &picks,
                        detail: None,
                    },
                );
                ui.add_space(24.0);
            });
        tile_actions(catalog, tiles, actions);
        if all_recent {
            actions.push(Action::Go(Page::Collection(Collection::Recent)));
        }
        if all_added {
            self.settings.album_sort = AlbumSort::Added;
            self.settings.album_sort_reversed = false;
            actions.push(Action::Go(Page::Albums));
        }
        if reshuffle {
            self.home_picks = None;
            ui.ctx().request_repaint();
        }
        if refresh {
            self.catalog
                .as_mut()
                .unwrap()
                .home_recommendation(&recent, true);
            ui.ctx().request_repaint();
        }
    }

    fn albums_page(&mut self, ui: &mut Ui, group: Option<&BrowseGroup>, actions: &mut Vec<Action>) {
        let colors = theme::colors(ui.ctx());
        let tile_context = TileContext {
            playing_album: self.playing_album(),
            playlist_actions: self.playlist_action_available(),
            favourites: &self.listening.albums,
        };
        let catalog = self.catalog.as_mut().unwrap();
        let selected = group.map(|group| {
            let selected = &mut self.browse.album_rows;
            if selected.as_ref().is_none_or(|rows| &rows.group != group) {
                *selected = Some(BrowseAlbumRows {
                    group: group.clone(),
                    slots: catalog.group_album_slots(group),
                    order: None,
                });
            }
            selected.as_mut().unwrap()
        });
        let year;
        let title = match group {
            Some(BrowseGroup::Compilations) => "Compilations",
            Some(BrowseGroup::Genre(label) | BrowseGroup::Tag(label)) => label,
            Some(BrowseGroup::Year(value)) => {
                year = value.to_string();
                &year
            }
            None => "Albums",
        };
        let total = selected
            .as_ref()
            .map_or(catalog.albums.len(), |rows| rows.slots.len());
        let cover_size = &mut self.settings.cover_size;
        page_header(ui, title, &count(total, "album", "albums"), |ui| {
            let options = CoverSize::ALL.map(|size| (size, size.label()));
            let names = CoverSize::ALL.map(CoverSize::name);
            theme::segmented_named(ui, "cover-size", cover_size, &options, &names);
        });
        let reset = album_sort_controls(
            ui,
            &mut self.settings.album_sort,
            &mut self.settings.album_sort_reversed,
            true,
        );
        let sort = self.settings.album_sort;
        if reset && sort == AlbumSort::Random {
            catalog.reshuffle_albums();
        }
        let order = catalog.album_order(sort, self.settings.album_sort_reversed);
        let indices = if let Some(selected) = selected {
            if selected
                .order
                .as_ref()
                .is_none_or(|(previous, _)| !Arc::ptr_eq(previous, &order))
            {
                let indices = order
                    .iter()
                    .copied()
                    .filter(|index| selected.slots.contains(index))
                    .collect();
                selected.order = Some((order.clone(), indices));
            }
            &selected.order.as_ref().unwrap().1
        } else {
            &order
        };
        let detail = matches!(sort, AlbumSort::Added | AlbumSort::Rating).then_some(sort);
        if let Some(detail) = detail {
            if !catalog.library.has_album_metadata() {
                ui.horizontal(|ui| {
                    if self.loading.is_some() {
                        ui.label(
                            RichText::new("Loading upload dates and album ratings…")
                                .color(colors.muted),
                        );
                    } else {
                        let status = ui.label(
                            RichText::new("Upload dates and album ratings need a library update")
                                .color(colors.warn),
                        );
                        if let Some(error) = &self.library_error {
                            status.on_hover_text(error.to_string());
                        }
                        if ui.button("Reload library").clicked() {
                            actions.push(Action::Reload);
                        }
                    }
                });
            } else if !indices.is_empty()
                && indices
                    .first()
                    .is_none_or(|&index| catalog.albums[index].sort_detail(detail).is_none())
            {
                let message = if detail == AlbumSort::Added {
                    "No upload dates in these albums"
                } else {
                    "No rated albums in this view"
                };
                ui.label(RichText::new(message).color(colors.muted));
            }
        }
        ui.add_space(14.0);
        if indices.is_empty() {
            let message = if matches!(group, Some(BrowseGroup::Compilations)) {
                "No compilations in your library"
            } else {
                "No albums"
            };
            centered_message(ui, false, message, "");
            return;
        }
        ui.push_id(group, |ui| {
            album_grid(
                ui,
                AlbumGrid {
                    salt: "albums",
                    reset,
                    detail,
                    sections: AlbumSections::BySort(sort),
                    size: self.settings.cover_size,
                },
                catalog,
                &mut self.art,
                indices,
                tile_context,
                actions,
            );
        });
    }

    fn artists_page(&mut self, ui: &mut Ui, role: ArtistRole, actions: &mut Vec<Action>) {
        let catalog = self.catalog.as_ref().unwrap();
        let browser = &mut self.artist_browsers[role as usize];
        let artist_sort = match role {
            ArtistRole::Album => &mut self.settings.artist_sort,
            ArtistRole::Track => &mut self.settings.track_artist_sort,
        };
        let title = "Artists";
        let plural = match role {
            ArtistRole::Album => "album artists",
            ArtistRole::Track => "artists",
        };
        let header = header_slot(ui);
        let mut reset = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let width = ui.available_width().clamp(120.0, 360.0);
            reset |= theme::search_field(
                ui,
                &mut browser.query,
                &format!("Search {plural}"),
                "artists-search",
                width,
            )
            .changed();
            ui.add_space(6.0);
            // The same buttons and direction as album sorting.
            let sort = *artist_sort;
            let random = sort == ArtistSort::Random;
            if theme::chip(ui, "Name", !random)
                .on_hover_text("Sort by name. Click again to reverse the order.")
                .clicked()
            {
                *artist_sort = match sort {
                    ArtistSort::Name => ArtistSort::ReverseName,
                    _ => ArtistSort::Name,
                };
                reset = true;
            }
            if theme::chip(ui, "Random", random)
                .on_hover_text("Show the artists in random order. Click again to reshuffle.")
                .clicked()
            {
                *artist_sort = ArtistSort::Random;
                reset = true;
            }
            ui.add_space(6.0);
            let (icon, label, tip, next) = match sort {
                ArtistSort::Name => (
                    Icon::ArrowUp,
                    "A to Z",
                    "Reverse the order",
                    ArtistSort::ReverseName,
                ),
                ArtistSort::ReverseName => (
                    Icon::ArrowDown,
                    "Z to A",
                    "Reverse the order",
                    ArtistSort::Name,
                ),
                ArtistSort::Random => (
                    Icon::Shuffle,
                    "Shuffle again",
                    "Shuffle the artists again",
                    ArtistSort::Random,
                ),
            };
            if theme::pill(ui, Some(icon), label, false)
                .on_hover_text(tip)
                .clicked()
            {
                *artist_sort = next;
                reset = true;
            }
            ui.add_space(10.0);
            let only = role == ArtistRole::Album;
            if theme::chip(ui, "Only album artists", only)
                .on_hover_text("Leave out artists who only appear on other artists’ albums")
                .clicked()
            {
                actions.push(Action::SetAlbumArtistsOnly(!only));
            }
        });
        if reset || browser.rows.is_none() {
            browser.rows = Some(catalog.artist_order(
                role,
                &browser.query,
                *artist_sort,
                browser.rows.as_deref(),
            ));
            if reset {
                ui.ctx().request_repaint();
            }
        }
        let order = browser.rows.as_deref().unwrap_or_default();
        let found = match role {
            ArtistRole::Album => count(order.len(), "album artist", "album artists"),
            ArtistRole::Track => count(order.len(), "artist", "artists"),
        };
        let cover_size = &mut self.settings.cover_size;
        page_header_in(ui, header, title, &found, |ui| {
            let options = CoverSize::ALL.map(|size| (size, size.label()));
            let names = ["Small pictures", "Medium pictures", "Large pictures"];
            theme::segmented_named(ui, "artist-size", cover_size, &options, &names);
        });
        ui.add_space(14.0);
        if order.is_empty() {
            centered_message(ui, false, &format!("No {plural} found"), "");
            return;
        }
        artist_grid(
            ui,
            "artist-cards",
            reset,
            catalog,
            &mut self.art,
            order,
            self.settings.cover_size,
            |_| role,
            actions,
        );
    }

    fn album_page(&mut self, ui: &mut Ui, id: u64, actions: &mut Vec<Action>) {
        let colors = theme::colors(ui.ctx());
        let now = self.now();
        let tile_context = TileContext {
            playing_album: self.playing_album(),
            playlist_actions: self.playlist_action_available(),
            favourites: &self.listening.albums,
        };
        let catalog = self.catalog.as_ref().unwrap();
        let Some(&index) = catalog.album_index.get(&id) else {
            centered_message(ui, false, "This album is no longer in your library", "");
            return;
        };
        let album = &catalog.albums[index];
        let texture = self
            .art
            .get(
                album.artwork,
                ArtSize::album_detail(ui.ctx().pixels_per_point()),
                &catalog.library,
            )
            .map(|image| image.0);
        let edition = catalog.album_edition(index);
        let mut facts = Vec::new();
        if let Some(edition) = &edition {
            facts.push(edition.clone());
        }
        if album.discs.len() > 1 {
            facts.push(count(album.discs.len(), "disc", "discs"));
        }
        facts.push(count(album.tracks.len(), "song", "songs"));
        facts.push(format_length(album.seconds));
        let meta = facts.join(" · ");
        let saved = album_saved(catalog, tile_context.favourites, index);
        let mut group_clicked = None;
        // Side by side on a wide page: the details beside the header and more
        // albums beside the songs. A narrow page puts both under the songs.
        const SIDE: f32 = 300.0;
        // Keep the header and the scrollable content aligned beside the floating bar.
        const SCROLL_GUTTER: f32 = 16.0;
        let content_width = (ui.available_width() - SCROLL_GUTTER).max(0.0);
        let narrow = content_width < 560.0 + SIDE;
        let others = more_albums(catalog, index);
        let page_height = ui.available_height();
        let mut clicks = HeaderClicks::default();
        ui.horizontal_top(|ui| {
            let width = if narrow {
                content_width
            } else {
                content_width - SIDE - 32.0 - ui.spacing().item_spacing.x
            };
            ui.allocate_ui_with_layout(
                vec2(width, page_height),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_width(width);
                    clicks = collection_header(
                        ui,
                        CollectionHeader {
                            eyebrow: "ALBUM",
                            title: &album.name,
                            favourite_artist: None,
                            link: Some(&album.artist),
                            meta: &meta,
                            description: "",
                        },
                        |ui, rect| theme::cover(ui.painter(), rect, texture, 10),
                        |ui| {
                            let genres = catalog.album_genres(index);
                            let tags = catalog.album_tags(index);
                            ui.add_space(2.0);
                            egui::ScrollArea::vertical()
                                .id_salt(("album-genres", album.id))
                                .max_height(64.0)
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        if album.year > 0
                                            && theme::tag(ui, &album.year.to_string())
                                                .on_hover_text("Browse this release year")
                                                .clicked()
                                        {
                                            group_clicked = Some(BrowseGroup::Year(album.year));
                                        }
                                        for genre in genres {
                                            if theme::tag(ui, genre)
                                                .on_hover_text(format!("Browse {genre}"))
                                                .clicked()
                                            {
                                                group_clicked =
                                                    Some(BrowseGroup::Genre(genre.to_owned()));
                                            }
                                        }
                                        for tag in tags {
                                            if theme::tag(ui, &format!("#{tag}"))
                                                .on_hover_text("Browse this tag")
                                                .clicked()
                                            {
                                                group_clicked =
                                                    Some(BrowseGroup::Tag(tag.to_owned()));
                                            }
                                        }
                                    });
                                });
                        },
                        |ui| {
                            collection_buttons(
                                ui,
                                &album.tracks,
                                CollectionOptions::Album {
                                    saved,
                                    id: album.id,
                                    playlist_action: tile_context.playlist_actions,
                                },
                                actions,
                            )
                        },
                    );
                },
            );
            if !narrow {
                ui.add_space(32.0);
                ui.allocate_ui_with_layout(
                    vec2(SIDE, page_height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(SIDE);
                        album_details(ui, catalog, index, edition.as_deref(), actions);
                    },
                );
            }
        });
        if let Some(group) = group_clicked {
            actions.push(Action::Go(Page::BrowseAlbums(group)));
        }
        if clicks.artist_link
            && let Some(a) = catalog.artist_by_name(&album.artist, ArtistRole::Album)
        {
            actions.push(Action::Go(Page::Artist(ArtistRole::Album, a.key.clone())));
        }
        ui.add_space(20.0);

        // Compilations get an artist column; one artist's album doesn't.
        let various = album
            .tracks
            .iter()
            .any(|&i| catalog::artist_label(&catalog.track(i).artist) != album.artist);
        let style = ListStyle {
            number: Number::Track,
            artist: various,
            album: false,
            year: false,
            added: false,
            removable: false,
        };
        let rows = &album.tracks;
        let sections = if album.discs.len() > 1 {
            album.discs.as_slice()
        } else {
            &[]
        };
        let mut footer = format!(
            "{} · {}",
            count(rows.len(), "song", "songs"),
            format_time(album.seconds)
        );
        if album.year > 0 {
            footer.push_str(&format!(" · Released {}", album.year));
        }
        let mut events = Vec::new();
        let mut tiles = Vec::new();
        let chosen = picked::bar(ui, &self.picked, false, tile_context.playlist_actions);
        events.extend(chosen.map(RowEvent::Together));
        egui::ScrollArea::vertical()
            .id_salt(("album-body", album.id))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width(content_width);
                let local = &self.listening.tracks;
                let songs = |ui: &mut Ui,
                             art: &mut Artwork,
                             prefs: &mut ColumnPrefs,
                             events: &mut Vec<RowEvent>| {
                    short_list(
                        ui,
                        ListContext {
                            playlist_actions: tile_context.playlist_actions,
                            catalog,
                            art,
                            prefs,
                            local,
                            now,
                            picked: &self.picked,
                            filter: None,
                            reset_scroll: false,
                            via_from: None,
                        },
                        rows,
                        sections,
                        style,
                        events,
                    );
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(&footer)
                                .font(regular(Size::SMALL))
                                .color(colors.muted),
                        );
                    });
                };
                if narrow {
                    songs(ui, &mut self.art, &mut self.settings.columns, &mut events);
                    ui.add_space(24.0);
                    ui.allocate_ui(vec2(ui.available_width().min(420.0), 0.0), |ui| {
                        album_details(ui, catalog, index, edition.as_deref(), actions);
                        ui.add_space(22.0);
                        album_more(
                            ui,
                            catalog,
                            &mut self.art,
                            index,
                            &others,
                            tile_context,
                            &mut tiles,
                            actions,
                        );
                    });
                } else if others.is_empty() {
                    songs(ui, &mut self.art, &mut self.settings.columns, &mut events);
                } else {
                    ui.horizontal_top(|ui| {
                        // The row adds its item spacing after the songs too.
                        let width =
                            ui.available_width() - SIDE - 32.0 - ui.spacing().item_spacing.x;
                        ui.allocate_ui(vec2(width, 0.0), |ui| {
                            ui.set_width(width);
                            ui.vertical(|ui| {
                                songs(ui, &mut self.art, &mut self.settings.columns, &mut events)
                            });
                        });
                        ui.add_space(32.0);
                        ui.allocate_ui(vec2(SIDE, 0.0), |ui| {
                            ui.set_width(SIDE);
                            ui.vertical(|ui| {
                                album_more(
                                    ui,
                                    catalog,
                                    &mut self.art,
                                    index,
                                    &others,
                                    tile_context,
                                    &mut tiles,
                                    actions,
                                )
                            });
                        });
                    });
                }
                ui.add_space(24.0);
            });
        row_actions(
            catalog,
            rows,
            None,
            events,
            &mut self.picked,
            (album.discs.len() > 1).then_some(false),
            actions,
        );
        tile_actions(catalog, tiles, actions);
    }

    fn artist_page(&mut self, ui: &mut Ui, role: ArtistRole, key: &str, actions: &mut Vec<Action>) {
        let now = self.now();
        let tile_context = TileContext {
            playing_album: self.playing_album(),
            playlist_actions: self.playlist_action_available(),
            favourites: &self.listening.albums,
        };
        let catalog = self.catalog.as_mut().unwrap();
        let discography = catalog.discography_order(
            key,
            self.settings.discography_sort,
            self.settings.discography_reversed,
            false,
        );
        let Some(artist) = catalog.artist_by_key(key, role) else {
            centered_message(ui, false, "This artist is no longer in your library", "");
            return;
        };
        let mut discography = discography.expect("current artist");
        let credits = artist.credits(role).unwrap();
        let album_count = discography.albums.len();
        let texture = artist_texture(
            &mut self.art,
            catalog,
            artist,
            credits.artwork,
            ArtSize::Grid,
        );
        let eyebrow = role.singular().to_uppercase();
        let meta = format!(
            "{} · {}",
            count(album_count, "album", "albums"),
            count(credits.tracks.len(), "song", "songs")
        );
        let clicks = collection_header(
            ui,
            CollectionHeader {
                eyebrow: &eyebrow,
                title: &artist.name,
                favourite_artist: artist
                    .credits(ArtistRole::Album)
                    .map(|_| self.listening.artists.contains(&artist.key)),
                link: None,
                meta: &meta,
                description: "",
            },
            |ui, rect| artist_picture(ui.painter(), rect, texture, &artist.name, 8),
            |_| (),
            |ui| {
                collection_buttons(
                    ui,
                    &credits.tracks,
                    CollectionOptions::Artist(catalog, credits),
                    actions,
                )
            },
        );
        if clicks.favourite {
            actions.push(Action::ToggleFavouriteArtist(artist.key.clone()));
        }
        ui.add_space(16.0);
        let id = ui.make_persistent_id(("artist-tabs", &catalog.library.owner));
        let current = ui.data(|data| data.get_temp(id)).unwrap_or_default();
        let tab = artist::tabs(ui, current, album_count, credits.tracks.len());
        if tab != current {
            self.discovery.leave();
            ui.data_mut(|data| data.insert_temp(id, tab));
        }
        ui.add_space(12.0);
        match tab {
            artist::Tab::About => {
                self.discovery.background(
                    ui,
                    &super::discovery::Subject::Artist(artist.name.clone()),
                    self.settings.background_info,
                    actions,
                );
                return;
            }
            artist::Tab::Similar => {
                self.discovery.discover(
                    ui,
                    catalog,
                    &mut self.art,
                    (role, key),
                    self.settings.shared_genres_only,
                    actions,
                );
                return;
            }
            artist::Tab::Albums | artist::Tab::Songs => (),
        }
        if tab == artist::Tab::Songs {
            let rows = &credits.tracks;
            self.song_filter.show(
                ui,
                ui.make_persistent_id((&catalog.library.owner, "artist-query")),
                "Search this artist’s songs",
                catalog,
                rows,
            );
            let mut events = Vec::new();
            library_list(
                ui,
                "artist-songs",
                ListContext {
                    playlist_actions: tile_context.playlist_actions,
                    catalog,
                    art: &mut self.art,
                    prefs: &mut self.settings.columns,
                    local: &self.listening.tracks,
                    now,
                    picked: &self.picked,
                    filter: Some(&self.song_filter),
                    reset_scroll: false,
                    via_from: None,
                },
                rows,
                &[],
                ListStyle {
                    number: Number::Index,
                    artist: true,
                    album: true,
                    year: true,
                    added: false,
                    removable: false,
                },
                None,
                &mut events,
            );
            row_actions(
                catalog,
                rows,
                self.song_filter.positions(),
                events,
                &mut self.picked,
                None,
                actions,
            );
            return;
        }
        let reset = album_sort_controls(
            ui,
            &mut self.settings.discography_sort,
            &mut self.settings.discography_reversed,
            false,
        );
        let sort = self.settings.discography_sort;
        if reset {
            discography = catalog
                .discography_order(
                    key,
                    sort,
                    self.settings.discography_reversed,
                    sort == AlbumSort::Random,
                )
                .expect("current artist");
        }
        ui.add_space(10.0);
        album_grid(
            ui,
            AlbumGrid {
                salt: "artist-albums",
                reset,
                detail: matches!(sort, AlbumSort::Added | AlbumSort::Rating).then_some(sort),
                sections: AlbumSections::ByCredit {
                    album_artist_count: discography.album_artist_count,
                },
                size: self.settings.cover_size,
            },
            catalog,
            &mut self.art,
            &discography.albums,
            tile_context,
            actions,
        );
    }

    fn playlists_page(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let catalog = self.catalog.as_mut().unwrap();
        let subtitle = count(catalog.playlist_count, "playlist", "playlists");
        page_header(ui, "Playlists", &subtitle, |_| ());
        if catalog.library.playlists.is_empty() {
            centered_message(ui, false, "No playlists in your library", "");
            return;
        }

        let old_view = self.playlists_list_view;
        let mut query_changed = false;
        ui.horizontal_wrapped(|ui| {
            let width = ui.available_width();
            query_changed = theme::search_field(
                ui,
                &mut self.playlists_query,
                "Search playlists",
                "playlists-query",
                (width - 144.0).clamp(120.0, 480.0),
            )
            .changed();
            theme::segmented(
                ui,
                "playlists-view",
                &mut self.playlists_list_view,
                &[(false, "Grid"), (true, "List")],
            );
        });
        let query = fold(&self.playlists_query);
        let words: Vec<_> = query.split_whitespace().collect();
        let matches: Vec<_> = catalog
            .library
            .playlists
            .iter()
            .enumerate()
            .filter_map(|(index, playlist)| {
                if words.is_empty() {
                    return Some(index);
                }
                let title = fold(&playlist.title);
                words
                    .iter()
                    .all(|word| title.contains(word))
                    .then_some(index)
            })
            .collect();
        ui.add_space(12.0);
        if matches.is_empty() {
            centered_message(ui, false, "No playlists match your search", "");
            return;
        }

        let list = self.playlists_list_view;
        let gap = 12.0;
        let width = (ui.available_width() - gap).max(1.0);
        let grid = grid::Metrics::fill(width, if list { width } else { 255.0 }, width, gap, 0.0);
        let reset = query_changed || old_view != list;
        let art = &mut self.art;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, gap);
            grid_scroll(ui, "playlists-overview", reset).show_rows(
                ui,
                76.0,
                matches.len().div_ceil(grid.columns),
                |ui, range| {
                    for row in range {
                        let start = row * grid.columns;
                        let end = (start + grid.columns).min(matches.len());
                        ui.horizontal(|ui| {
                            for &index in &matches[start..end] {
                                if playlist_card(ui, catalog, art, index, grid.tile) {
                                    actions.push(Action::Go(Page::Playlist(index)));
                                }
                            }
                        });
                    }
                },
            );
        });
    }

    fn playlist_page(&mut self, ui: &mut Ui, index: usize, actions: &mut Vec<Action>) {
        let now = self.now();
        let playlist_actions = self.playlist_action_available();
        let catalog = self.catalog.as_mut().unwrap();
        let Some(detail) = catalog.playlist_detail(index) else {
            let Some(playlist) = catalog.library.playlists.get(index) else {
                centered_message(ui, false, "This playlist is no longer in your library", "");
                return;
            };
            page_header(ui, &playlist.title, "Playlist folder", |_| ());
            // Each folder and playlist keeps its own scroll position.
            egui::ScrollArea::vertical()
                .id_salt(("playlist", playlist.id))
                .show(ui, |ui| {
                    for child in &playlist.tracks {
                        if let Some(index) = catalog.playlist_index(*child)
                            && catalog.library.playlists[index].id != playlist.id
                        {
                            let child = &catalog.library.playlists[index];
                            let icon = if child.folder {
                                Icon::Folder
                            } else {
                                Icon::Playlist
                            };
                            if nav_item(ui, Some(icon), &child.title, None, false).clicked() {
                                actions.push(Action::Go(Page::Playlist(index)));
                            }
                        }
                    }
                });
            return;
        };
        let rows = &detail.tracks;
        let subtitle = format!(
            "{} · {}",
            count(rows.len(), "song", "songs"),
            format_length(detail.seconds)
        );
        let playlist = &catalog.library.playlists[index];
        let art = &mut self.art;
        collection_header(
            ui,
            CollectionHeader {
                eyebrow: "PLAYLIST",
                title: &playlist.title,
                favourite_artist: None,
                link: None,
                meta: &subtitle,
                description: &playlist.description,
            },
            |ui, rect| playlist_cover(ui, rect, playlist.artwork, &detail.covers, art, catalog),
            |_| (),
            |ui| collection_buttons(ui, rows, CollectionOptions::Plain, actions),
        );
        ui.add_space(20.0);
        if rows.is_empty() {
            centered_message(ui, false, "This playlist is empty", "");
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
        // Each playlist keeps its own scroll position.
        ui.push_id(playlist.id, |ui| {
            self.song_filter.show(
                ui,
                ui.make_persistent_id((&catalog.library.owner, "playlist-query")),
                "Search this playlist by title, artist or album",
                catalog,
                rows,
            );
            library_list(
                ui,
                "playlist",
                ListContext {
                    playlist_actions,
                    catalog,
                    art: &mut self.art,
                    prefs: &mut self.settings.columns,
                    local: &self.listening.tracks,
                    now,
                    picked: &self.picked,
                    filter: Some(&self.song_filter),
                    reset_scroll: false,
                    via_from: None,
                },
                rows,
                &[],
                style,
                None,
                &mut events,
            )
        });
        row_actions(
            catalog,
            rows,
            self.song_filter.positions(),
            events,
            &mut self.picked,
            None,
            actions,
        );
    }

    fn queue_page(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let (_, playing) = self.now();
        let seconds: f64 = self.queue.items.iter().map(|e| e.track.seconds).sum();
        let subtitle = if self.queue.is_empty() {
            String::new()
        } else {
            format!(
                "{} · {}",
                count(self.queue.len(), "song", "songs"),
                format_length(seconds)
            )
        };
        let upcoming = self
            .queue
            .current
            .map_or(self.queue.len(), |c| self.queue.len() - c - 1);
        page_header(ui, "Queue", &subtitle, |ui| {
            if self.queue_scroll.browsing
                && self.queue.current.is_some()
                && theme::pill(ui, None, "Jump to current", false).clicked()
            {
                self.queue_scroll.resume();
            }
            ui.add_enabled_ui(upcoming > 0, |ui| {
                if theme::pill(ui, None, "Clear upcoming", false).clicked() {
                    actions.push(Action::QueueClear);
                }
            });
        });
        if self.queue.is_empty() {
            centered_message(
                ui,
                false,
                "The queue is empty",
                "Double-click a song, or use Play on an album or playlist.",
            );
            return;
        }
        let style = ListStyle {
            number: Number::Index,
            artist: true,
            album: true,
            year: false,
            added: false,
            removable: true,
        };
        let playlist_actions = self.playlist_action_available();
        let mut events = Vec::new();
        let chosen = picked::bar(ui, &self.picked, true, playlist_actions);
        events.extend(chosen.map(RowEvent::Together));
        header_row(ui, style, None, &mut self.settings.columns);
        let prefs = self.settings.columns;
        let local = &self.listening.tracks;
        ui.add_space(4.0);
        let current = self.queue.current;
        let catalog = self.catalog.as_ref();
        let several = self.picked.several();
        let items = &self.queue.items;
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("queue")
            .auto_shrink([false, false]);
        self.queue_scroll.input(ui, items.len(), ROW);
        if let Some(offset) = self
            .queue_scroll
            .follow(current, ui.available_height(), ROW)
        {
            scroll = scroll.vertical_scroll_offset(offset);
        }
        let drawn = ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            scroll.show_rows(ui, ROW, items.len(), |ui, range| {
                for row in range {
                    let entry = &items[row];
                    // Double-clicking a song picks it too; then it shows as playing.
                    let selected = self.picked.contains(entry.uid)
                        && (several.is_some() || current != Some(row));
                    let state = RowState {
                        current: current == Some(row),
                        playing,
                        selected,
                        several: several.filter(|_| selected),
                        dim: current.is_some_and(|c| row < c),
                        playlist_action: playlist_actions,
                        favourite: catalog
                            .map_or(Favourite::No, |c| favourite_of(c, local, entry.track.id)),
                        cover: None,
                        via: false,
                    };
                    let album_name = catalog
                        .and_then(|c| c.album_of(&entry.track))
                        .map(|album| album.name.as_str());
                    track_row(
                        ui,
                        row,
                        &entry.track,
                        row + 1,
                        style,
                        &prefs,
                        state,
                        album_name,
                        &mut events,
                    );
                }
                ui.add_space(24.0);
            })
        });
        self.queue_scroll.offset = drawn.inner.state.clamped_offset().y;
        let list = Listed {
            len: self.queue.len(),
            found: None,
            key: |row: usize| self.queue.items[row].uid,
        };
        for event in events {
            match event {
                RowEvent::Toggle => actions.push(Action::TogglePlay),
                RowEvent::Play(row) => actions.push(Action::QueueJump(row)),
                RowEvent::Remove(row) => actions.push(Action::QueueRemove(vec![row])),
                RowEvent::AddToPlaylist(id) => {
                    actions.push(Action::OpenPlaylistEdit(Selection::Song(id)))
                }
                RowEvent::Pick(row, how) => self.picked.pick(how, row, &list),
                RowEvent::Together(Together::Clear) => self.picked.clear(),
                RowEvent::Together(Together::Remove) => {
                    actions.push(Action::QueueRemove(self.picked.rows(&list)));
                }
                RowEvent::Together(choice) => {
                    if let Some(c) = catalog {
                        let rows = self.picked.rows(&list).into_iter();
                        let tracks =
                            rows.filter_map(|row| c.track_index(self.queue.items[row].track.id));
                        together(c, choice, tracks.collect(), None, actions);
                    }
                }
                RowEvent::Star(id) => actions.push(Action::ToggleFavouriteTrack(id)),
                RowEvent::Album(row) => {
                    if let Some(album) =
                        catalog.and_then(|c| c.album_of(&self.queue.items[row].track))
                    {
                        actions.push(Action::Go(Page::Album(album.id)));
                    }
                }
                RowEvent::Artist(row) => {
                    if let Some(c) = catalog
                        && let Some(a) =
                            c.artist_by_name(&self.queue.items[row].track.artist, ArtistRole::Track)
                    {
                        actions.push(Action::Go(Page::Artist(ArtistRole::Track, a.key.clone())));
                    }
                }
                RowEvent::Next(row) | RowEvent::Enqueue(row) => {
                    if let Some(c) = catalog
                        && let Some(&index) = c.by_id.get(&self.queue.items[row].track.id)
                    {
                        actions.push(Action::Enqueue {
                            tracks: vec![index],
                            next: matches!(event, RowEvent::Next(_)),
                        });
                    }
                }
            }
        }
        self.picked.settle(&list);
    }

    fn search_page(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let now = self.now();
        let tile_context = TileContext {
            playing_album: self.playing_album(),
            playlist_actions: self.playlist_action_available(),
            favourites: &self.listening.albums,
        };
        let role = self.artist_role();
        let catalog = self.catalog.as_ref().unwrap();
        let query = self.query.trim().to_owned();
        let results = match &self.search {
            Some((q, results)) if *q == query => results.clone(),
            _ => {
                let results = Arc::new(catalog.search(&query));
                self.search = Some((query.clone(), results.clone()));
                self.search_tab = SearchTab::All;
                self.search_shown = catalog::SEARCH_SONGS;
                results
            }
        };
        page_header(ui, &format!("Search “{query}”"), "", |_| ());
        let nothing = results.artists.is_empty()
            && results.albums.is_empty()
            && results.tracks.is_empty()
            && results.playlists.is_empty();
        if nothing {
            centered_message(
                ui,
                false,
                &format!("Nothing matches “{query}”"),
                "Try fewer or different words.",
            );
            return;
        }
        let tabs = [
            (SearchTab::All, "All", None),
            (SearchTab::Artists, "Artists", Some(results.artists.len())),
            (SearchTab::Albums, "Albums", Some(results.albums.len())),
            (SearchTab::Songs, "Songs", Some(results.tracks.len())),
            (
                SearchTab::Playlists,
                "Playlists",
                Some(results.playlists.len()),
            ),
        ];
        ui.horizontal(|ui| {
            for (tab, label, found) in tabs {
                // A kind with no matches has no tab, so every tab shows its count.
                if found == Some(0) && self.search_tab != tab {
                    continue;
                }
                let label = match found {
                    Some(found) => format!("{label}  {}", catalog::count(found, "", "").trim()),
                    None => label.to_owned(),
                };
                if theme::chip(ui, &label, self.search_tab == tab).clicked() {
                    self.search_tab = tab;
                }
            }
        });
        ui.add_space(14.0);
        let empty = |ui: &mut Ui, what: &str| {
            centered_message(ui, false, &format!("No {what} match “{query}”"), "");
        };
        let mut events = Vec::new();
        let mut tiles = Vec::new();
        let style = ListStyle {
            number: Number::Cover,
            artist: true,
            album: true,
            year: false,
            added: false,
            removable: false,
        };
        // The rows this tab shows: the first songs, all of them or none.
        const FIRST: [usize; 4] = [0, 1, 2, 3];
        let found = match self.search_tab {
            SearchTab::All => Some(&FIRST[..results.tracks.len().min(FIRST.len())]),
            SearchTab::Songs => None,
            _ => Some(&FIRST[..0]),
        };
        match self.search_tab {
            SearchTab::All => {
                let mut tab = None;
                let chosen = picked::bar(ui, &self.picked, false, tile_context.playlist_actions);
                events.extend(chosen.map(RowEvent::Together));
                egui::ScrollArea::vertical()
                    .id_salt(("search", &query))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let wide = ui.available_width() >= 760.0;
                        let top = |ui: &mut Ui, art: &mut Artwork, actions: &mut Vec<Action>| {
                            if let Some(top) = results.top {
                                search_heading(ui, "Top result", None, false);
                                top_result(ui, catalog, art, top, role, actions);
                            }
                        };
                        let songs =
                            |ui: &mut Ui,
                             art: &mut Artwork,
                             prefs: &mut ColumnPrefs,
                             events: &mut Vec<RowEvent>,
                             tab: &mut Option<SearchTab>| {
                                if results.tracks.is_empty() {
                                    return;
                                }
                                if search_heading(
                                    ui,
                                    "Songs",
                                    None,
                                    results.tracks.len() > FIRST.len(),
                                ) {
                                    *tab = Some(SearchTab::Songs);
                                }
                                let shown = results.tracks.len().min(FIRST.len());
                                let mut list = ListContext {
                                    playlist_actions: tile_context.playlist_actions,
                                    catalog,
                                    art,
                                    prefs,
                                    local: &self.listening.tracks,
                                    now,
                                    picked: &self.picked,
                                    filter: None,
                                    reset_scroll: false,
                                    via_from: Some(results.via_album_artist),
                                };
                                let prefs = ColumnPrefs {
                                    year: false,
                                    ..*list.prefs
                                };
                                ui.scope(|ui| {
                                    ui.spacing_mut().item_spacing.y = 0.0;
                                    for row in 0..shown {
                                        list_entry(
                                            ui,
                                            &mut list,
                                            &prefs,
                                            &results.tracks,
                                            &[],
                                            style,
                                            row,
                                            events,
                                        );
                                    }
                                });
                            };
                        if wide {
                            ui.horizontal_top(|ui| {
                                let left = (ui.available_width() * 0.38).clamp(300.0, 420.0);
                                ui.allocate_ui(vec2(left, 0.0), |ui| {
                                    ui.set_width(left);
                                    ui.vertical(|ui| top(ui, &mut self.art, actions));
                                });
                                ui.add_space(28.0);
                                ui.vertical(|ui| {
                                    songs(
                                        ui,
                                        &mut self.art,
                                        &mut self.settings.columns,
                                        &mut events,
                                        &mut tab,
                                    )
                                });
                            });
                        } else {
                            top(ui, &mut self.art, actions);
                            ui.add_space(20.0);
                            songs(
                                ui,
                                &mut self.art,
                                &mut self.settings.columns,
                                &mut events,
                                &mut tab,
                            );
                        }
                        if !results.artists.is_empty() {
                            ui.add_space(24.0);
                            if search_heading(ui, "Artists", None, results.artists.len() > 8) {
                                tab = Some(SearchTab::Artists);
                            }
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
                                for &index in results.artists.iter().take(8) {
                                    let artist = &catalog.artists[index];
                                    if artist_pill(ui, catalog, &mut self.art, artist) {
                                        let role = preferred_role(artist, role);
                                        actions.push(Action::Go(Page::Artist(
                                            role,
                                            artist.key.clone(),
                                        )));
                                    }
                                }
                            });
                        }
                        if !results.albums.is_empty() {
                            ui.add_space(24.0);
                            let found = results.albums.len();
                            let width = ui.available_width() - 4.0;
                            let min = self.settings.cover_size.min_width();
                            let metrics = grid::Metrics::fill(
                                width,
                                min,
                                min * 1.7,
                                20.0,
                                tile_text_height(ui, 2, false),
                            );
                            if search_heading(ui, "Albums", Some(found), found > metrics.columns) {
                                tab = Some(SearchTab::Albums);
                            }
                            let (row, _) = ui.allocate_exact_size(
                                vec2(width, metrics.row_height),
                                Sense::hover(),
                            );
                            for (column, &album) in
                                results.albums.iter().take(metrics.columns).enumerate()
                            {
                                let x = row.left() + column as f32 * (metrics.tile + metrics.gap);
                                let rect = Rect::from_min_size(
                                    pos2(x, row.top()),
                                    vec2(metrics.tile, metrics.row_height),
                                );
                                album_tile(
                                    ui,
                                    rect,
                                    catalog,
                                    &mut self.art,
                                    album,
                                    tile_context,
                                    2,
                                    None,
                                    &mut tiles,
                                );
                            }
                        }
                        if !results.playlists.is_empty() {
                            ui.add_space(24.0);
                            if search_heading(
                                ui,
                                "Playlists",
                                Some(results.playlists.len()),
                                results.playlists.len() > 6,
                            ) {
                                tab = Some(SearchTab::Playlists);
                            }
                            for &index in results.playlists.iter().take(6) {
                                if playlist_row(ui, catalog, &mut self.art, index) {
                                    actions.push(Action::Go(Page::Playlist(index)));
                                }
                            }
                        }
                        ui.add_space(24.0);
                    });
                if let Some(tab) = tab {
                    self.search_tab = tab;
                }
            }
            SearchTab::Artists if results.artists.is_empty() => empty(ui, "artists"),
            SearchTab::Artists => artist_grid(
                ui,
                "search-artists",
                false,
                catalog,
                &mut self.art,
                &results.artists,
                self.settings.cover_size,
                |artist| preferred_role(artist, role),
                actions,
            ),
            SearchTab::Albums if results.albums.is_empty() => empty(ui, "albums"),
            SearchTab::Albums => album_grid(
                ui,
                AlbumGrid {
                    salt: "search-albums",
                    reset: false,
                    detail: None,
                    sections: AlbumSections::None,
                    size: self.settings.cover_size,
                },
                catalog,
                &mut self.art,
                &results.albums,
                tile_context,
                actions,
            ),
            SearchTab::Songs if results.tracks.is_empty() => empty(ui, "songs"),
            SearchTab::Songs => {
                let playable = &results.tracks[..results.tracks.len().min(1_000)];
                let count = count(playable.len(), "song", "songs");
                let (play, shuffle) = (format!("Play {count}"), format!("Shuffle {count}"));
                ui.horizontal_wrapped(|ui| {
                    play_buttons_with_labels(ui, playable, actions, false, [&play, &shuffle]);
                    if playable.len() < results.tracks.len() {
                        ui.weak("First 1,000 matches");
                    }
                });
                ui.add_space(8.0);
                // Draws more songs whenever the end of the list comes into view.
                let shown = self.search_shown.min(results.tracks.len());
                let output = library_list(
                    ui,
                    "search-songs",
                    ListContext {
                        playlist_actions: tile_context.playlist_actions,
                        catalog,
                        art: &mut self.art,
                        prefs: &mut self.settings.columns,
                        local: &self.listening.tracks,
                        now,
                        picked: &self.picked,
                        filter: None,
                        reset_scroll: false,
                        via_from: Some(results.via_album_artist),
                    },
                    &results.tracks[..shown],
                    &[],
                    style,
                    None,
                    &mut events,
                );
                if output.end_in_view && shown < results.tracks.len() {
                    self.search_shown = shown + catalog::SEARCH_SONGS;
                    ui.ctx().request_repaint();
                }
            }
            SearchTab::Playlists if results.playlists.is_empty() => empty(ui, "playlists"),
            SearchTab::Playlists => {
                egui::ScrollArea::vertical()
                    .id_salt(("search-playlists", &query))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for &index in &results.playlists {
                            if playlist_row(ui, catalog, &mut self.art, index) {
                                actions.push(Action::Go(Page::Playlist(index)));
                            }
                        }
                    });
            }
        }
        tile_actions(catalog, tiles, actions);
        row_actions(
            catalog,
            &results.tracks,
            found,
            events,
            &mut self.picked,
            None,
            actions,
        );
    }

    // ---- now playing ------------------------------------------------------

    /// The star beside the playing song. iBroadcast favourites show filled
    /// and stay as they are; the star adds or removes a local favourite.
    fn favourite_star(&self, ui: &mut Ui, rect: Rect, track: u64, actions: &mut Vec<Action>) {
        let colors = theme::colors(ui.ctx());
        let remote = self
            .catalog
            .as_ref()
            .is_some_and(|c| c.library.favourite_tracks.contains(&track));
        let local = self.listening.tracks.contains(&track);
        let (tip, color) = if remote {
            (
                "Favourite in iBroadcast. Change it in iBroadcast.",
                colors.accent_text,
            )
        } else if local {
            (
                "Remove from Favourites on this computer",
                colors.accent_text,
            )
        } else {
            ("Add to Favourites on this computer", colors.muted)
        };
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
        let star = theme::icon_button(&mut child, Icon::Star(remote || local), 30.0, color, tip);
        star.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, remote || local, "Favourite")
        });
        if star.clicked() && !remote {
            actions.push(Action::ToggleFavouriteTrack(track));
        }
    }

    pub(super) fn now_playing(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let colors = theme::colors(ui.ctx());
        let snapshot = self.player.output.snapshot();
        let entry = self.queue.current_entry().cloned();
        let full = ui.max_rect();
        let left_w = (full.width() * 0.3).clamp(220.0, 360.0);
        let right_w = (full.width() * 0.26).clamp(190.0, 320.0);
        let left = Rect::from_min_size(full.min, vec2(left_w, full.height()));
        let right = Rect::from_min_max(pos2(full.right() - right_w, full.top()), full.max);
        let center = Rect::from_min_max(
            pos2(left.right() + 16.0, full.top()),
            pos2(right.left() - 16.0, full.bottom()),
        );
        ui.allocate_rect(full, Sense::hover());

        // Left: cover, title, artist and any playback note.
        let catalog = self.catalog.as_ref();
        let cover =
            Rect::from_min_size(pos2(left.left(), left.center().y - 30.0), Vec2::splat(60.0));
        match &entry {
            Some(entry) => {
                let track = &entry.track;
                let texture = catalog.and_then(|c| {
                    let artwork = c.album_of(track).map_or(track.artwork, |a| a.artwork);
                    self.art
                        .get(artwork, ArtSize::Small, &c.library)
                        .map(|image| image.0)
                });
                theme::cover(ui.painter(), cover, texture, 6);
                // The cover opens and closes Now playing.
                let open = self.now_open;
                let toggle = ui.interact(cover, Id::unique("np-cover"), Sense::click());
                toggle.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, true, open, "Now playing")
                });
                if open || toggle.hovered() {
                    ui.painter().rect_filled(
                        cover,
                        CornerRadius::same(6),
                        Color32::from_black_alpha(if open { 120 } else { 90 }),
                    );
                    let icon = if open {
                        Icon::ChevronDown
                    } else {
                        Icon::ExpandPlayer
                    };
                    paint_icon(
                        ui.painter(),
                        Rect::from_center_size(cover.center(), Vec2::splat(22.0)),
                        icon,
                        Color32::WHITE,
                    );
                }
                if open {
                    ui.painter().rect_stroke(
                        cover.expand(2.0),
                        CornerRadius::same(8),
                        Stroke::new(2.0, colors.accent_text),
                        egui::StrokeKind::Outside,
                    );
                }
                theme::focus_ring(ui, &toggle, cover, CornerRadius::same(6));
                let tip = if open {
                    "Close Now playing"
                } else {
                    "Open Now playing"
                };
                if toggle
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(tip)
                    .clicked()
                {
                    actions.push(Action::ToggleNowPlaying);
                }
                let x = cover.right() + 12.0;
                let width = left.right() - x - 8.0;
                let title = clipped(
                    ui.painter(),
                    pos2(x, cover.top() + 6.0),
                    &track.title,
                    strong(Size::LEAD),
                    colors.text,
                    width,
                );
                let title_click = ui.interact(title, Id::unique("np-title"), Sense::click());
                title_click.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Link,
                        true,
                        format!("Go to {}", track.album),
                    )
                });
                if title_click.hovered() {
                    ui.painter().hline(
                        title.x_range(),
                        title.bottom(),
                        Stroke::new(1.0, colors.text),
                    );
                }
                if title_click
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                    && let Some(album) = catalog.and_then(|c| c.album_of(track))
                {
                    actions.push(Action::Go(Page::Album(album.id)));
                }
                let (line, color) = match (&snapshot.phase, &snapshot.note) {
                    (Phase::Failed(error), _) => (error.to_string(), colors.error),
                    (_, Some(note)) => (note.clone(), colors.warn),
                    (Phase::Buffering, _) => ("Buffering…".to_owned(), colors.muted),
                    _ => (
                        catalog::artist_label(&track.artist).to_owned(),
                        colors.muted,
                    ),
                };
                let sub = clipped(
                    ui.painter(),
                    pos2(x, cover.top() + 27.0),
                    &line,
                    regular(Size::SMALL),
                    color,
                    width,
                );
                if color != colors.muted {
                    // Messages rarely fit on this line.
                    let status = ui.interact(sub, Id::unique("np-status"), Sense::hover());
                    status.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Status, true, line.clone())
                    });
                    status.on_hover_text(&line);
                } else if !matches!(snapshot.phase, Phase::Buffering) {
                    let artist_click = ui.interact(sub, Id::unique("np-artist"), Sense::click());
                    // Screen readers hear whom the link opens, like the title's album link.
                    artist_click.widget_info(|| {
                        let name = if line.is_empty() {
                            "Go to the artist".to_owned()
                        } else {
                            format!("Go to {line}")
                        };
                        egui::WidgetInfo::labeled(egui::Role::Link, true, name)
                    });
                    if artist_click.hovered() {
                        ui.painter().hline(
                            sub.x_range(),
                            sub.bottom(),
                            Stroke::new(1.0, colors.muted),
                        );
                    }
                    if artist_click
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                        && let Some(c) = catalog
                        && let Some(a) = c.artist_by_name(&track.artist, ArtistRole::Track)
                    {
                        actions.push(Action::Go(Page::Artist(ArtistRole::Track, a.key.clone())));
                    }
                }
                if !track.album.is_empty() {
                    clipped(
                        ui.painter(),
                        pos2(x, cover.top() + 44.0),
                        &track.album,
                        regular(Size::SMALL),
                        colors.faint,
                        width,
                    );
                }
            }
            None => {
                ui.painter()
                    .rect_filled(cover, CornerRadius::same(6), colors.surface);
                paint_icon(ui.painter(), cover.shrink(18.0), Icon::Note, colors.faint);
                ui.painter().text(
                    pos2(cover.right() + 12.0, cover.center().y),
                    Align2::LEFT_CENTER,
                    "Nothing playing",
                    regular(Size::BODY),
                    colors.faint,
                );
            }
        }

        // Centre: song actions, transport buttons and the position bar.
        let has_track = entry.is_some();
        let playlist_action = self.playlist_action_available()
            && entry.as_ref().is_some_and(|entry| {
                catalog.is_some_and(|catalog| catalog.track_index(entry.track.id).is_some())
            });
        let playing = matches!(
            snapshot.phase,
            Phase::Playing | Phase::Buffering | Phase::Recovering
        ) && !snapshot.paused;
        let cy = center.top() + 22.0;
        let seek_center = center.center().x;
        let outer_offset = 104.0;
        let action_step = 34.0;
        let action_width = action_step * f32::from(u8::from(has_track) + u8::from(playlist_action));
        // Shift the controls group just enough to fit on narrow windows.
        let cx = seek_center.max(center.left() + outer_offset + 16.0 + action_width);
        let button = |ui: &mut Ui,
                      x: f32,
                      size: f32,
                      icon: Icon,
                      color: Color32,
                      tip: &str,
                      enabled: bool| {
            let rect = Rect::from_center_size(pos2(x, cy), Vec2::splat(size));
            let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
            child
                .add_enabled_ui(enabled, |ui| theme::icon_button(ui, icon, size, color, tip))
                .inner
        };
        if let Some(entry) = &entry {
            let leading = cx - outer_offset - action_width;
            let star = Rect::from_center_size(pos2(leading, cy), Vec2::splat(30.0));
            self.favourite_star(ui, star, entry.track.id, actions);
            if playlist_action
                && button(
                    ui,
                    leading + action_step,
                    30.0,
                    Icon::PlaylistAdd,
                    colors.muted,
                    ADD_TO_PLAYLIST,
                    true,
                )
                .clicked()
            {
                actions.push(Action::OpenPlaylistEdit(Selection::Song(entry.track.id)));
            }
        }
        let shuffle_color = if self.settings.shuffle {
            colors.accent_text
        } else {
            colors.muted
        };
        let shuffled = self.settings.shuffle;
        let shuffle = button(
            ui,
            cx - outer_offset,
            32.0,
            Icon::Shuffle,
            shuffle_color,
            "Shuffle",
            true,
        );
        shuffle.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, shuffled, "Shuffle")
        });
        if shuffle.clicked() {
            actions.push(Action::SetShuffle(!shuffled));
        }
        if button(
            ui,
            cx - 54.0,
            36.0,
            Icon::Previous,
            colors.text,
            "Previous",
            has_track,
        )
        .clicked()
        {
            actions.push(Action::Previous);
        }
        if play_button(
            ui,
            Id::unique("np-play"),
            pos2(cx, cy),
            42.0,
            playing,
            has_track || !self.queue.is_empty(),
            matches!(snapshot.phase, Phase::Buffering | Phase::Recovering),
        ) {
            actions.push(Action::TogglePlay);
        }
        if button(
            ui,
            cx + 54.0,
            36.0,
            Icon::Next,
            colors.text,
            "Next",
            has_track,
        )
        .clicked()
        {
            actions.push(Action::Next);
        }
        let (repeat_icon, repeat_color, repeat_tip) = match self.settings.repeat {
            Repeat::Off => (Icon::Repeat, colors.muted, "Repeat"),
            Repeat::All => (Icon::Repeat, colors.accent_text, "Repeat all"),
            Repeat::One => (Icon::RepeatOne, colors.accent_text, "Repeat one"),
        };
        let repeating = self.settings.repeat != Repeat::Off;
        let repeat = button(
            ui,
            cx + outer_offset,
            32.0,
            repeat_icon,
            repeat_color,
            repeat_tip,
            true,
        );
        repeat.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, repeating, repeat_tip)
        });
        if repeat.clicked() {
            actions.push(Action::CycleRepeat);
        }
        for (on, x) in [
            (self.settings.shuffle, cx - outer_offset),
            (self.settings.repeat != Repeat::Off, cx + outer_offset),
        ] {
            if on {
                ui.painter()
                    .circle_filled(pos2(x, cy + 15.0), 1.8, colors.accent_text);
            }
        }

        let bar_y = center.bottom() - 14.0;
        let label_w = 46.0;
        let bar_width = (center.width() - 2.0 * label_w - 16.0).min(640.0);
        let bar = Rect::from_center_size(pos2(seek_center, bar_y), vec2(bar_width, 4.0));
        self.seek_bar(
            ui,
            Id::unique("seek"),
            bar,
            &snapshot,
            entry.as_ref(),
            actions,
        );

        // Right: stream quality, queue and volume.
        let vy = right.center().y;
        let volume_bar =
            Rect::from_min_size(pos2(right.right() - 100.0, vy - 2.0), vec2(96.0, 4.0));
        let shown_volume = if self.settings.muted {
            0.0
        } else {
            self.settings.volume
        };
        let (volume, release, dragging) = slider(
            ui,
            Id::unique("volume"),
            "Volume",
            volume_bar,
            shown_volume,
            0.05,
            true,
        );
        if dragging || release.is_some() {
            self.settings.volume = volume;
            self.settings.muted = false;
        }
        let silent = self.settings.muted || self.settings.volume < 0.01;
        let level = if silent {
            Icon::Muted
        } else if self.settings.volume < 0.5 {
            Icon::Volume(1)
        } else {
            Icon::Volume(2)
        };
        let mute_rect =
            Rect::from_center_size(pos2(volume_bar.left() - 20.0, vy), Vec2::splat(30.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(mute_rect));
        if theme::icon_button(
            &mut child,
            level,
            30.0,
            colors.muted,
            if silent { "Unmute" } else { "Mute" },
        )
        .clicked()
        {
            self.settings.muted = !silent;
            // Dragged down to nothing, there is no earlier volume to return to.
            if silent && self.settings.volume < 0.01 {
                self.settings.volume = 0.5;
            }
        }
        let queue_rect =
            Rect::from_center_size(pos2(mute_rect.left() - 22.0, vy), Vec2::splat(30.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(queue_rect));
        let on_queue = self.page == Page::Queue || self.settings.queue_panel;
        if on_queue {
            ui.painter()
                .rect_filled(queue_rect, CornerRadius::same(8), colors.surface_hi);
        }
        let tip = if cfg!(target_os = "macos") {
            "Up next (⌘U)"
        } else {
            "Up next (Ctrl+U)"
        };
        let queue_button = theme::icon_button(
            &mut child,
            Icon::Queue,
            30.0,
            if on_queue {
                colors.accent_text
            } else {
                colors.muted
            },
            tip,
        );
        queue_button.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, on_queue, "Up next")
        });
        if queue_button.clicked() {
            actions.push(if self.page == Page::Queue {
                Action::Back
            } else {
                Action::ToggleQueuePanel
            });
        }
        let mini_rect =
            Rect::from_center_size(pos2(queue_rect.left() - 17.0, vy), Vec2::splat(30.0));
        let mut mini_ui = ui.new_child(UiBuilder::new().max_rect(mini_rect));
        if theme::icon_button(
            &mut mini_ui,
            Icon::MiniPlayer,
            30.0,
            colors.muted,
            "Mini player",
        )
        .clicked()
        {
            actions.push(Action::ToggleMiniPlayer);
        }
        let format = self
            .queue
            .current_entry()
            .map(|entry| format_name(&entry.track.mime))
            .unwrap_or_default();
        let route = match snapshot.route {
            Some(Route::Direct(Quality::Original)) => {
                match (
                    snapshot.source_bits,
                    snapshot.source_rate,
                    format.is_empty(),
                ) {
                    (_, _, true) => "Original".to_owned(),
                    (Some(bits), Some(rate), false) => format!("{format} {bits}/{}", khz(rate)),
                    _ => format!("{format} · Original"),
                }
            }
            Some(Route::Hls(q)) => format!("{} · HLS", quality_label(q)),
            Some(Route::Direct(q)) => quality_label(q).to_owned(),
            // Before a stream opens, such as a restored queue or the moment
            // between two songs, the pill shows the chosen quality, so it can
            // be changed and the controls beside it do not move.
            None => quality_label(self.settings.quality()).to_owned(),
        };
        let streaming = snapshot.route.is_some();
        if has_track && !route.is_empty() {
            // A narrow window drops the detail before it drops the pill, which
            // is also the quality menu.
            let short = match snapshot.route {
                Some(Route::Hls(q)) => quality_label(q),
                Some(Route::Direct(Quality::Original)) if !format.is_empty() => &format,
                _ => &route,
            };
            let fitting = [route.as_str(), short].into_iter().find_map(|text| {
                let galley =
                    ui.painter()
                        .layout_no_wrap(text.to_owned(), strong(Size::MICRO), colors.muted);
                let badge = Rect::from_min_size(
                    pos2(mini_rect.left() - 8.0 - galley.size().x - 18.0, vy - 12.0),
                    vec2(galley.size().x + 18.0, 24.0),
                );
                (badge.left() >= right.left()).then_some((galley, badge))
            });
            if let Some((galley, badge)) = fitting {
                let rate = snapshot
                    .source_rate
                    .map(|rate| {
                        format!(
                            "{} kHz → {} kHz output",
                            khz(rate),
                            khz(self.player.output.rate)
                        )
                    })
                    .unwrap_or_else(|| format!("{} kHz output", khz(self.player.output.rate)));
                let stored = self
                    .queue
                    .current_entry()
                    .map(|entry| entry.track.mime.as_str())
                    .unwrap_or("");
                let response = ui
                    .interact(badge, Id::unique("active-stream"), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Button,
                        true,
                        format!("Streaming quality: {route}"),
                    )
                });
                let open =
                    egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
                let response = if open {
                    response
                } else if streaming {
                    response.on_hover_text(format!(
                        "{route} · {rate}\nStored file: {stored}\nClick to change the streaming quality."
                    ))
                } else {
                    response.on_hover_text(format!(
                        "{route} when this song starts\nStored file: {stored}\nClick to change the streaming quality."
                    ))
                };
                let fill = if response.hovered() || open {
                    colors.surface_hi
                } else {
                    colors.surface
                };
                ui.painter()
                    .rect_filled(badge, CornerRadius::same(12), fill);
                ui.painter().rect_stroke(
                    badge,
                    CornerRadius::same(12),
                    Stroke::new(1.0, colors.line),
                    egui::StrokeKind::Inside,
                );
                ui.painter().galley(
                    badge.min + vec2(9.0, 12.0 - galley.size().y / 2.0),
                    galley,
                    colors.text,
                );
                theme::focus_ring(ui, &response, badge, CornerRadius::same(12));
                let premium = self.catalog.as_ref().is_some_and(|c| c.library.premium);
                let current = self.settings.quality();
                egui::Popup::menu(&response).show(|ui| {
                    ui.set_min_width(170.0);
                    ui.label(
                        RichText::new("STREAMING QUALITY")
                            .font(strong(Size::MICRO))
                            .color(colors.faint),
                    );
                    ui.add_enabled_ui(premium, |ui| {
                        for quality in super::QUALITIES {
                            if ui
                                .selectable_label(current == quality, quality_label(quality))
                                .clicked()
                            {
                                actions.push(Action::SetQuality(quality));
                                ui.close();
                            }
                        }
                    });
                    if !premium {
                        ui.label(
                            RichText::new("Higher qualities need iBroadcast Premium.")
                                .font(regular(Size::SMALL))
                                .color(colors.muted),
                        );
                    }
                });
            }
        }
    }
}

pub(super) fn playback_interruption(
    snapshot: &tagcast_player::audio::Snapshot,
) -> Option<&Failure> {
    match &snapshot.phase {
        Phase::Failed(Failure::Auth | Failure::Security | Failure::Cancelled) => None,
        Phase::Failed(failure)
            if !snapshot.device_error
                && (failure.temporary()
                    || *failure == Failure::SeekUnavailable
                    || snapshot.recovery_cause.is_some()) =>
        {
            Some(failure)
        }
        _ => None,
    }
}

pub(super) fn recovery_details(
    snapshot: &tagcast_player::audio::Snapshot,
    error: &Failure,
) -> String {
    match &snapshot.recovery_cause {
        Some(cause) => format!("Automatic recovery after {cause}. Playback then stopped.\n{error}"),
        None => error.to_string(),
    }
}

pub(super) fn recovery_options(ui: &mut Ui, key: u64, actions: &mut Vec<Action>) {
    for (label, from_start) in [("Try again", false), ("From the beginning", true)] {
        if ui.button(label).clicked() {
            actions.push(Action::RetryPlayback { key, from_start });
            ui.close_kind(egui::UiKind::Menu);
        }
    }
}

/// The short name of a file type, like "FLAC" for "audio/flac".
pub(super) fn format_name(mime: &str) -> String {
    let kind = mime
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let kind = kind.strip_prefix("x-").unwrap_or(&kind);
    match kind {
        "" => String::new(),
        "mpeg" | "mp3" => "MP3".to_owned(),
        "mp4" | "m4a" | "aac" => "AAC".to_owned(),
        "ogg" | "vorbis" => "Ogg".to_owned(),
        "wav" | "wave" => "WAV".to_owned(),
        "aiff" => "AIFF".to_owned(),
        other => other.to_ascii_uppercase(),
    }
}

/// The distinct format names of some MIME types, in their first order.
/// Variants such as audio/flac and audio/x-flac share one name.
fn format_names<'a>(types: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for name in types.into_iter().map(format_name) {
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// A sample rate in kHz, like "44.1" or "48".
fn khz(rate: u32) -> String {
    if rate.is_multiple_of(1000) {
        (rate / 1000).to_string()
    } else {
        format!("{:.1}", f64::from(rate) / 1000.0)
    }
}

/// A thin horizontal slider. Returns the fraction to show and, when the user lets go, the chosen fraction.
/// The round play and pause button. `size` is its diameter; `waiting` draws
/// a turning ring while the stream buffers.
pub(super) fn play_button(
    ui: &mut Ui,
    id: Id,
    center: egui::Pos2,
    size: f32,
    playing: bool,
    enabled: bool,
    waiting: bool,
) -> bool {
    let colors = theme::colors(ui.ctx());
    let scale = size / 42.0;
    let rect = Rect::from_center_size(center, Vec2::splat(size));
    let response = ui.interact(rect, id, Sense::click());
    let label = if playing { "Pause" } else { "Play" };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    theme::focus_ring(ui, &response, rect, CornerRadius::same((size / 2.0) as u8));
    let fill = if !enabled {
        colors.surface_hi
    } else if response.hovered() {
        colors.play.lerp_to_gamma(colors.bg, 0.22)
    } else {
        colors.play
    };
    ui.painter().circle_filled(center, 20.0 * scale, fill);
    let icon = if playing { Icon::Pause } else { Icon::Play };
    let nudge = if playing { 0.0 } else { 1.5 * scale };
    paint_icon(
        ui.painter(),
        Rect::from_center_size(center + vec2(nudge, 0.0), Vec2::splat(18.0 * scale)),
        icon,
        theme::control_ink(colors.bar, fill),
    );
    if waiting {
        let t = ui.input(|i| i.time) as f32;
        let points: Vec<_> = (0..=16)
            .map(|i| center + Vec2::angled(t * 5.0 + i as f32 * 0.1) * 23.5 * scale)
            .collect();
        ui.painter().add(egui::Shape::line(
            points,
            Stroke::new(2.0, colors.accent_text),
        ));
    }
    enabled && response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

impl App {
    /// The position bar with the elapsed and total time either side of it.
    /// Releasing it after a drag or click asks to seek there.
    pub(super) fn seek_bar(
        &self,
        ui: &mut Ui,
        id: Id,
        bar: Rect,
        snapshot: &tagcast_player::audio::Snapshot,
        entry: Option<&super::queue::Entry>,
        actions: &mut Vec<Action>,
    ) {
        let colors = theme::colors(ui.ctx());
        let has_track = entry.is_some();
        let duration = snapshot
            .duration
            .or_else(|| entry.map(|e| e.track.seconds).filter(|s| *s > 0.0));
        // The total shows the length the track lists show. The stream's own
        // length can differ by a second and still drives the bar.
        let listed = entry.map(|e| e.track.seconds).filter(|s| *s > 0.0);
        let position = self.seeking.map_or(snapshot.position, |(target, _)| target);
        let can_seek = has_track
            && duration.is_some()
            && matches!(
                snapshot.phase,
                Phase::Playing | Phase::Buffering | Phase::Recovering
            );
        let fraction = duration.map_or(0.0, |d| (position / d).clamp(0.0, 1.0) as f32);
        // Ten seconds, like the arrow keys elsewhere in the window.
        let step = duration.map_or(0.0, |d| (10.0 / d).min(1.0) as f32);
        let (shown, release, _) = slider(ui, id, "Position", bar, fraction, step, can_seek);
        let shown_position = duration.map_or(position, |d| f64::from(shown) * d);
        let y = bar.center().y;
        ui.painter().text(
            pos2(bar.left() - 10.0, y),
            Align2::RIGHT_CENTER,
            if has_track {
                format_time(shown_position)
            } else {
                String::new()
            },
            regular(Size::SMALL),
            colors.muted,
        );
        ui.painter().text(
            pos2(bar.right() + 10.0, y),
            Align2::LEFT_CENTER,
            match (has_track, listed.or(duration)) {
                (true, Some(d)) => format_time(d),
                (true, None) => "–:––".into(),
                _ => String::new(),
            },
            regular(Size::SMALL),
            colors.muted,
        );
        if let (Some(fraction), Some(duration)) = (release, duration) {
            actions.push(Action::Seek(f64::from(fraction) * duration));
        }
    }
}

fn slider(
    ui: &mut Ui,
    id: Id,
    label: &str,
    bar: Rect,
    fraction: f32,
    step: f32,
    enabled: bool,
) -> (f32, Option<f32>, bool) {
    let colors = theme::colors(ui.ctx());
    let hit = bar.expand2(vec2(6.0, 9.0));
    let sense = if enabled {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let response = ui.interact(hit, id, sense);
    response.widget_info(|| egui::WidgetInfo::slider(enabled, f64::from(fraction), label));
    let mut shown = fraction;
    let mut release = None;
    if enabled {
        use egui::accesskit::Action as Request;
        ui.ctx().accesskit_node_builder(id, |node| {
            node.set_min_numeric_value(0.0);
            node.set_max_numeric_value(1.0);
            node.set_numeric_value_step(f64::from(step));
            node.add_action(Request::Increment);
            node.add_action(Request::Decrement);
        });
        let focused = response.has_focus();
        if focused {
            // The arrow keys change the value here instead of moving focus.
            let arrows = egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            };
            ui.memory_mut(|memory| memory.set_focus_lock_filter(id, arrows));
        }
        let steps = ui.input(|input| {
            let count = |keys: [egui::Key; 2], request| {
                let pressed: usize = keys.map(|key| input.num_presses(key)).into_iter().sum();
                let asked = input.num_accesskit_action_requests(id, request);
                (if focused { pressed } else { 0 } + asked) as f32
            };
            count(
                [egui::Key::ArrowRight, egui::Key::ArrowUp],
                Request::Increment,
            ) - count(
                [egui::Key::ArrowLeft, egui::Key::ArrowDown],
                Request::Decrement,
            )
        });
        if steps != 0.0 {
            shown = (fraction + steps * step).clamp(0.0, 1.0);
            release = Some(shown);
        }
        theme::focus_ring(ui, &response, hit, CornerRadius::same(6));
    }
    if enabled && let Some(pointer) = response.interact_pointer_pos() {
        let f = ((pointer.x - bar.left()) / bar.width()).clamp(0.0, 1.0);
        if response.dragged() || response.is_pointer_button_down_on() {
            shown = f;
        }
        if response.drag_stopped() || response.clicked() {
            shown = f;
            release = Some(f);
        }
    }
    let active = enabled && (response.hovered() || response.dragged());
    let painter = ui.painter();
    painter.rect_filled(bar, CornerRadius::same(2), colors.line);
    let filled = Rect::from_min_max(
        bar.min,
        pos2(bar.left() + bar.width() * shown, bar.bottom()),
    );
    painter.rect_filled(
        filled,
        CornerRadius::same(2),
        if active {
            colors.accent_text
        } else {
            colors.text.gamma_multiply(0.85)
        },
    );
    if active {
        painter.circle_filled(pos2(filled.right(), bar.center().y), 6.0, colors.play);
    }
    let dragging = enabled && response.dragged();
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand);
    }
    (shown, release, dragging)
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

fn scroll_navigation(ui: &mut Ui, room: f32, draw: impl FnOnce(&mut Ui)) {
    let navigation = egui::ScrollArea::vertical()
        .id_salt("library-navigation")
        .auto_shrink([false, false])
        .max_height(room)
        .min_scrolled_height(room)
        .show(ui, |ui| {
            draw(ui);
            let items = ui.min_rect();
            if items.height() > room {
                ui.add_space(16.0);
            }
            items.bottom()
        });
    let visible = navigation.inner_rect;
    let more = navigation.inner - visible.bottom();
    if more > 1.0 && visible.height() > 20.0 {
        // The scroll area already fades its edges. The arrow tells the user
        // which way to scroll while there are still options out of view.
        let ink = theme::colors(ui.ctx())
            .muted
            .gamma_multiply((more / 16.0).min(1.0));
        let center = pos2(visible.center().x, visible.bottom() - 8.0);
        paint_icon(
            &ui.painter().with_clip_rect(visible),
            Rect::from_center_size(center, Vec2::splat(12.0)),
            Icon::ChevronDown,
            ink,
        );
    }
}

/// The space between sidebar groups.
const GROUP_GAP: f32 = 12.0;

fn section_label(ui: &mut Ui, text: &str) {
    let colors = theme::colors(ui.ctx());
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(
            RichText::new(text)
                .font(strong(Size::MICRO))
                .color(colors.faint),
        );
    });
    ui.add_space(2.0);
}

pub(super) fn nav_item(
    ui: &mut Ui,
    icon: Option<Icon>,
    label: &str,
    count: Option<usize>,
    selected: bool,
) -> egui::Response {
    let colors = theme::colors(ui.ctx());
    let lead = if icon.is_some() { 26.0 } else { 0.0 };
    nav_item_with(ui, lead, label, count, selected, |ui, rect| {
        if let Some(icon) = icon {
            let color = if selected {
                colors.accent_text
            } else {
                colors.muted
            };
            let r =
                Rect::from_center_size(pos2(rect.left() + 8.0, rect.center().y), Vec2::splat(16.0));
            paint_icon(ui.painter(), r, icon, color);
        }
    })
}

/// A sidebar row. `lead` is the room `paint_lead` gets before the label.
fn nav_item_with(
    ui: &mut Ui,
    lead: f32,
    label: &str,
    count: Option<usize>,
    selected: bool,
    paint_lead: impl FnOnce(&Ui, Rect),
) -> egui::Response {
    let colors = theme::colors(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    theme::follow_focus(&response);
    let enabled = ui.is_enabled();
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, label));
    if ui.is_rect_visible(rect) {
        let fill = if selected {
            colors.surface_hi
        } else if response.hovered() {
            colors.surface
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
        let mut x = rect.left() + 10.0;
        if lead > 0.0 {
            paint_lead(
                ui,
                Rect::from_min_max(pos2(x, rect.top()), pos2(x + lead, rect.bottom())),
            );
            x += lead;
        }
        let painter = ui.painter();
        let count_text = count.map(|n| catalog::count(n, "", "").trim().to_owned());
        let count_w = count_text
            .as_ref()
            .map_or(0.0, |t| t.len() as f32 * 7.0 + 10.0);
        clipped(
            painter,
            pos2(x, rect.center().y - 9.0),
            label,
            if selected {
                strong(Size::BODY)
            } else {
                regular(Size::BODY)
            },
            if selected { colors.text } else { colors.muted },
            rect.right() - x - count_w - 8.0,
        );
        if let Some(text) = count_text {
            painter.text(
                pos2(rect.right() - 10.0, rect.center().y),
                Align2::RIGHT_CENTER,
                text,
                regular(Size::SMALL),
                colors.faint,
            );
        }
        theme::focus_ring(ui, &response, rect, CornerRadius::same(7));
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Colours for playlists without their own artwork. Picked by playlist id,
/// so a playlist keeps its colour.
const PLAYLIST_COLOURS: [Color32; 8] = [
    Color32::from_rgb(226, 88, 52),
    Color32::from_rgb(64, 112, 216),
    Color32::from_rgb(46, 139, 106),
    Color32::from_rgb(212, 154, 42),
    Color32::from_rgb(138, 85, 216),
    Color32::from_rgb(200, 65, 75),
    Color32::from_rgb(42, 155, 176),
    Color32::from_rgb(201, 80, 138),
];

/// An overview card. Album collages are still only loaded inside a playlist.
fn playlist_card(
    ui: &mut Ui,
    catalog: &mut Catalog,
    art: &mut Artwork,
    index: usize,
    width: f32,
) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 76.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return false;
    }
    let id = catalog.library.playlists[index].id;
    let response = ui.interact(rect, Id::unique(("playlist-card", id)), Sense::click());
    let subtitle = if catalog.library.playlists[index].folder {
        "Playlist folder".to_owned()
    } else {
        let (songs, seconds) = catalog.playlist_stats(index);
        format!(
            "{} · {}",
            count(songs, "song", "songs"),
            format_length(seconds)
        )
    };
    let playlist = &catalog.library.playlists[index];
    let colors = theme::colors(ui.ctx());
    let painter = ui.painter();
    let radius = CornerRadius::same(9);
    let fill = if response.hovered() {
        colors.surface_hi
    } else {
        colors.surface
    };
    painter.rect(
        rect,
        radius,
        fill,
        Stroke::new(1.0, colors.line),
        egui::StrokeKind::Inside,
    );
    let cover = Rect::from_min_size(rect.min + vec2(10.0, 10.0), Vec2::splat(56.0));
    playlist_thumb(ui, cover, playlist, art, catalog);

    let left = cover.right() + 12.0;
    let room = (rect.right() - left - 12.0).max(0.0);
    let mut title = egui::text::LayoutJob::simple(
        playlist.title.clone(),
        strong(Size::BODY),
        colors.text,
        room,
    );
    title.wrap.max_rows = 2;
    let title = painter.layout_job(title);
    let subtitle_font = regular(Size::SMALL);
    let subtitle_height = ui.fonts_mut(|fonts| fonts.row_height(&subtitle_font));
    let top = rect.center().y - (title.size().y + 3.0 + subtitle_height) / 2.0;
    let subtitle_top = top + title.size().y + 3.0;
    painter.galley(pos2(left, top), title, colors.text);
    clipped(
        painter,
        pos2(left, subtitle_top),
        &subtitle,
        subtitle_font,
        colors.muted,
        room,
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            true,
            format!("{} · {subtitle}", playlist.title),
        )
    });
    theme::follow_focus(&response);
    theme::focus_ring(ui, &response, rect, radius);
    response
        .on_hover_text(&playlist.title)
        .on_hover_cursor(CursorIcon::PointingHand)
        .clicked()
}

/// A playlist's artwork, folder icon or fallback colour.
fn playlist_thumb(ui: &Ui, rect: Rect, playlist: &Playlist, art: &mut Artwork, catalog: &Catalog) {
    let colors = theme::colors(ui.ctx());
    let painter = ui.painter();
    if playlist.folder {
        painter.rect_filled(rect, CornerRadius::same(5), colors.surface_hi);
        let icon = Rect::from_center_size(rect.center(), Vec2::splat(rect.width() * 0.58));
        paint_icon(painter, icon, Icon::Folder, colors.muted);
        return;
    }
    if playlist.artwork != 0
        && let Some((texture, _)) = art.get(playlist.artwork, ArtSize::Small, &catalog.library)
    {
        painter.add(
            egui::epaint::RectShape::filled(rect, 5, Color32::WHITE)
                .with_texture(texture, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))),
        );
        return;
    }
    let colour = PLAYLIST_COLOURS[(playlist.id % PLAYLIST_COLOURS.len() as u64) as usize];
    painter.rect_filled(rect, CornerRadius::same(5), colour);
}

fn artist_texture(
    art: &mut Artwork,
    catalog: &Catalog,
    artist: &Artist,
    cover: u64,
    size: ArtSize,
) -> Option<(egui::TextureId, Rect)> {
    let image = |art: &mut Artwork, id| {
        let (texture, [width, height]) = art.get(id, size, &catalog.library)?;
        let side = width.min(height) as f32;
        let size = vec2(side / width as f32, side / height as f32);
        Some((texture, Rect::from_center_size(pos2(0.5, 0.5), size)))
    };
    if let Some(&portrait) = catalog.library.artist_portraits.get(&artist.key) {
        let texture = image(art, portrait);
        if texture.is_some() || !art.unavailable(portrait, size) {
            return texture;
        }
    }
    image(art, cover)
}

fn artist_card(
    ui: &mut Ui,
    rect: Rect,
    artist: &Artist,
    role: ArtistRole,
    texture: Option<(egui::TextureId, Rect)>,
) -> bool {
    let colors = theme::colors(ui.ctx());
    let id = ui.make_persistent_id(("artist-card", &artist.key));
    let response = ui.interact(rect, id, Sense::click());
    let credits = artist.credits(role).unwrap();
    let albums = count(credits.albums.len(), "album", "albums");
    let songs = count(credits.tracks.len(), "song", "songs");
    let subtitle = match role {
        ArtistRole::Album => &albums,
        ArtistRole::Track => &songs,
    };
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            ui.is_enabled(),
            format!("{} · {subtitle}", artist.name),
        )
    });
    // Round pictures without a card, so artists read differently from albums.
    let active = response.hovered() || response.has_focus();
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, CornerRadius::same(14), colors.surface);
    }
    let pad = 8.0;
    let width = (rect.width() - 2.0 * pad).max(1.0);
    let image = Rect::from_min_size(rect.min + vec2(pad, pad), Vec2::splat(width));
    let radius = (width / 2.0).min(255.0) as u8;
    artist_picture(painter, image, texture, &artist.name, radius);
    let name = theme::line(
        painter,
        &artist.name,
        strong(Size::BODY),
        colors.text,
        width,
    );
    painter.galley(
        pos2(rect.center().x - name.size().x / 2.0, image.bottom() + 9.0),
        name,
        colors.text,
    );
    painter.text(
        pos2(rect.center().x, image.bottom() + 29.0),
        Align2::CENTER_TOP,
        subtitle,
        regular(Size::SMALL),
        colors.muted,
    );
    theme::focus_ring(ui, &response, rect, CornerRadius::same(14));
    response
        .on_hover_text(format!("{} · {albums} · {songs}", artist.name))
        .on_hover_cursor(CursorIcon::PointingHand)
        .clicked()
}

/// Draw the playlist art at the displayed size, using album covers as a fallback.
fn playlist_cover(
    ui: &Ui,
    rect: Rect,
    custom: u64,
    covers: &[u64],
    art: &mut Artwork,
    catalog: &Catalog,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let pixels_per_point = ui.ctx().pixels_per_point();
    let mut picture = |id, area: Rect| {
        let pixels = area.size().max_elem() * pixels_per_point;
        let mut size = match pixels {
            pixels if pixels <= ArtSize::Small as u32 as f32 => ArtSize::Small,
            pixels if pixels <= ArtSize::Grid as u32 as f32 => ArtSize::Grid,
            _ => ArtSize::Detail,
        };
        let mut texture = art.get(id, size, &catalog.library);
        if texture.is_none() && size != ArtSize::Small && art.unavailable(id, size) {
            size = ArtSize::Small;
            texture = art.get(id, size, &catalog.library);
        }
        (texture, art.unavailable(id, size))
    };
    if custom != 0 {
        let (texture, unavailable) = picture(custom, rect);
        if texture.is_some() || !unavailable {
            paint_playlist_tile(ui, rect, texture, false);
            return;
        }
    }
    let mut tile = |area, id| {
        let (texture, _) = picture(id, area);
        paint_playlist_tile(ui, area, texture, covers.len() > 1);
    };
    let (left, right) = rect.split_left_right_at_fraction(0.5);
    let (top_left, bottom_left) = left.split_top_bottom_at_fraction(0.5);
    let (top_right, bottom_right) = right.split_top_bottom_at_fraction(0.5);
    match covers {
        [] => paint_playlist_tile(ui, rect, None, false),
        [one] => tile(rect, *one),
        [a, b] => {
            tile(left, *a);
            tile(right, *b);
        }
        [a, b, c] => {
            tile(left, *a);
            tile(top_right, *b);
            tile(bottom_right, *c);
        }
        [a, b, c, d, ..] => {
            tile(top_left, *a);
            tile(top_right, *b);
            tile(bottom_left, *c);
            tile(bottom_right, *d);
        }
    }
}

fn paint_playlist_tile(
    ui: &Ui,
    area: Rect,
    texture: Option<(egui::TextureId, [usize; 2])>,
    mosaic: bool,
) {
    let (area, radius) = if mosaic {
        (area.shrink(0.5), 3)
    } else {
        (area, 6)
    };
    let painter = ui.painter();
    if let Some((texture, [w, h])) = texture {
        let pixels = vec2(w as f32, h as f32);
        let scale = (area.width() / pixels.x).max(area.height() / pixels.y);
        let uv = Rect::from_center_size(pos2(0.5, 0.5), area.size() / (pixels * scale));
        painter.add(
            egui::epaint::RectShape::filled(area, radius, Color32::WHITE).with_texture(texture, uv),
        );
    } else {
        let colors = theme::colors(ui.ctx());
        painter.rect_filled(area, radius, colors.surface);
        let icon =
            Rect::from_center_size(area.center(), Vec2::splat(area.size().min_elem() * 0.44));
        paint_icon(painter, icon, Icon::Playlist, colors.muted);
    }
}

fn artist_picture(
    painter: &egui::Painter,
    rect: Rect,
    texture: Option<(egui::TextureId, Rect)>,
    name: &str,
    radius: u8,
) {
    match texture {
        Some((texture, uv)) => {
            painter.add(
                egui::epaint::RectShape::filled(rect, CornerRadius::same(radius), Color32::WHITE)
                    .with_texture(texture, uv),
            );
        }
        None => {
            painter.rect_filled(
                rect,
                CornerRadius::same(radius),
                theme::tint(name).gamma_multiply(0.6),
            );
            let initial: String = name
                .chars()
                .find(|c| c.is_alphanumeric())
                .unwrap_or('?')
                .to_uppercase()
                .collect();
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                initial,
                strong((rect.width() * 0.4).min(54.0)),
                theme::COVER_INK,
            );
        }
    }
}

#[cfg(test)]
mod grid_tests {
    use super::*;

    #[test]
    fn the_quality_pill_names_formats_and_rates_briefly() {
        assert_eq!(format_name("audio/flac"), "FLAC");
        assert_eq!(format_name("audio/x-flac"), "FLAC");
        assert_eq!(format_name("audio/mpeg"), "MP3");
        assert_eq!(format_name("audio/mp4"), "AAC");
        assert_eq!(format_name(""), "");
        assert_eq!(khz(44_100), "44.1");
        assert_eq!(khz(48_000), "48");
        assert_eq!(khz(88_200), "88.2");
    }

    #[test]
    fn album_details_name_each_format_once() {
        assert_eq!(
            format_names(["audio/flac", "audio/x-flac", "audio/mpeg", "", "audio/mp3"]),
            ["FLAC", "MP3"]
        );
        assert!(format_names([""]).is_empty());
    }

    #[test]
    fn disc_headings_do_not_change_playback_row_indices() {
        let sections = [
            DiscSection {
                start: 0,
                number: 1,
                encoded: true,
            },
            DiscSection {
                start: 2,
                number: 2,
                encoded: true,
            },
        ];
        assert_eq!(list_row(&sections, 0), ListRow::Disc(1));
        assert_eq!(list_row(&sections, 3), ListRow::Disc(2));
        assert_eq!(
            list_row(&sections, 4),
            ListRow::Track {
                position: 2,
                encoded: true
            }
        );
        assert_eq!(
            list_row(&[], 4),
            ListRow::Track {
                position: 4,
                encoded: false
            }
        );
    }

    #[test]
    fn changing_order_discards_the_previous_scroll_position() {
        let ctx = egui::Context::default();
        let show = |offset, reset| {
            let mut first_row = 0;
            ctx.run_ui(egui::RawInput::default(), |ui| {
                let mut scroll = grid_scroll(ui, "test-albums", reset).max_height(150.0);
                if let Some(offset) = offset {
                    scroll = scroll.vertical_scroll_offset(offset);
                }
                first_row = scroll.show_rows(ui, 60.0, 100, |_, rows| rows.start).inner;
            })
            .drop_without_applying_deltas();
            first_row
        };
        assert!(show(Some(800.0), false) > 0);
        assert!(show(None, false) > 0);
        assert_eq!(show(None, true), 0);
        assert_eq!(show(None, false), 0);
    }
}

#[cfg(test)]
mod header_tests {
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
    fn toolbar_buttons_click_only_when_enabled() {
        for enabled in [true, false] {
            let ctx = egui::Context::default();
            theme::install(&ctx);
            let mut clicked = false;
            let mut frame = |events| {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 200.0))),
                    events,
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    clicked |= toolbar_button(
                        ui,
                        pos2(40.0, TOOLBAR_LINE),
                        Icon::Back,
                        "Back",
                        "Back",
                        enabled,
                        false,
                    )
                    .clicked();
                });
                output.textures_delta.clear();
            };
            let pos = pos2(40.0, TOOLBAR_LINE);
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(Vec::new());
            frame(vec![egui::Event::PointerMoved(pos)]);
            frame(vec![button(true)]);
            frame(vec![button(false)]);
            assert_eq!(clicked, enabled);
        }
    }

    #[test]
    fn library_search_uses_both_shortcuts_with_or_without_the_sidebar() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let id = Id::unique("library-search");
        let scopes = [
            ("sidebar", pos2(12.0, 86.0), 212.0),
            (
                "toolbar",
                pos2(230.0, TOOLBAR_LINE - 17.0 + TOOLBAR_SEARCH_INSET),
                320.0,
            ),
        ];
        let modifiers = [
            egui::Modifiers {
                mac_cmd: true,
                command: true,
                ..Default::default()
            },
            egui::Modifiers {
                ctrl: true,
                command: true,
                ..Default::default()
            },
        ];
        for (binding, modifiers) in [egui::Key::F, egui::Key::K]
            .into_iter()
            .flat_map(|key| modifiers.map(|mods| (key, mods)))
        {
            for initial in [0, 1] {
                let mut query = String::new();
                let mut draw = |placement: usize, events: Vec<egui::Event>| {
                    let input = egui::RawInput {
                        events,
                        ..Default::default()
                    };
                    ctx.run_ui(input, |ui| {
                        let focus = ui.input_mut(super::super::search_shortcut);
                        let (scope, origin, width) = scopes[placement];
                        ui.scope_builder(
                            UiBuilder::new()
                                .id_salt(scope)
                                .max_rect(Rect::from_min_size(origin, vec2(width, 34.0))),
                            |ui| {
                                let searching = !query.is_empty();
                                library_search_input(ui, &mut query, searching, focus)
                            },
                        );
                    })
                    .drop_without_applying_deltas();
                    (ctx.memory(|memory| memory.has_focus(id)), query.clone())
                };
                draw(initial, vec![]);
                assert_eq!(
                    draw(
                        initial,
                        vec![key(binding, modifiers), egui::Event::Text("Amber".into())]
                    ),
                    (true, "Amber".into())
                );
                assert_eq!(
                    draw(1 - initial, vec![egui::Event::Text(" Lines".into())]),
                    (true, "Amber Lines".into())
                );
                assert_eq!(
                    draw(
                        1 - initial,
                        vec![key(egui::Key::Escape, egui::Modifiers::NONE)]
                    ),
                    (false, "Amber Lines".into())
                );
            }
        }
    }

    #[test]
    fn library_navigation_keeps_the_focused_row_in_view() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let frame = |key: Option<bool>, time| {
            let events = key
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key: egui::Key::Tab,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .collect();
            let input = egui::RawInput {
                events,
                time: Some(time),
                ..Default::default()
            };
            let mut last = (false, false);
            let mut output = ctx.run_ui(input, |ui| {
                scroll_navigation(ui, 86.0, |ui| {
                    for label in ["Home", "Browse", "Playlists", "Songs", "Albums"] {
                        let item = nav_item(ui, None, label, None, false);
                        if label == "Albums" {
                            last = (item.has_focus(), ui.clip_rect().contains_rect(item.rect));
                        }
                    }
                });
            });
            output.textures_delta.clear();
            (
                last,
                output
                    .shapes
                    .iter()
                    .any(|entry| matches!(&entry.shape, egui::Shape::Path(path) if path.points.len() == 3)),
            )
        };
        let (_, more) = frame(None::<bool>, 0.0);
        assert!(more, "the opening view shows the scroll cue");
        for index in 0..5 {
            frame(Some(true), f64::from(index) + 1.0);
            frame(Some(false), f64::from(index) + 1.5);
        }
        let (last, more) = frame(None, 6.0);
        assert_eq!(last, (true, true));
        assert!(!more, "the cue is gone once the last row is in view");
    }

    #[test]
    fn a_failed_resume_offers_recovery_and_explains_the_automatic_attempt() {
        let mut snapshot = tagcast_player::audio::Output::new(48_000).snapshot();
        snapshot.phase = Phase::Playing;
        snapshot.note = Some(Failure::SeekUnavailable.to_string());
        assert!(playback_interruption(&snapshot).is_none());
        snapshot.phase = Phase::Failed(Failure::SeekUnavailable);
        snapshot.recovery_cause = Some(Failure::Network);
        let error = playback_interruption(&snapshot).unwrap();
        assert_eq!(*error, Failure::SeekUnavailable);
        assert!(recovery_details(&snapshot, error).contains("Automatic recovery"));
        snapshot.phase = Phase::Failed(Failure::Auth);
        assert!(playback_interruption(&snapshot).is_none());
    }

    const SONG_COLUMNS: ListStyle = ListStyle {
        number: Number::Cover,
        artist: true,
        album: true,
        year: true,
        added: true,
        removable: false,
    };

    #[test]
    fn songs_drop_year_and_date_added_as_space_runs_out() {
        let songs = SONG_COLUMNS;
        let mut prefs = ColumnPrefs::default();
        let narrow = Columns::new(0.0, NARROW_LIST - 1.0, songs, &prefs);
        let wide = Columns::new(0.0, NARROW_LIST, songs, &prefs);
        assert!(narrow.year.is_none());
        assert!(narrow.added.is_some());
        assert!(wide.year.is_some());
        assert!(
            Columns::new(0.0, NARROW_DATE, songs, &prefs)
                .added
                .is_some()
        );

        let width = NARROW_DATE - 1.0;
        let automatic = Columns::new(0.0, width, songs, &prefs);
        assert!(automatic.added.is_none());
        prefs.pin_added = true;
        let pinned = Columns::new(0.0, width, songs, &prefs);
        assert!(pinned.added.is_some());
        assert!(automatic.title.span() > pinned.title.span());
        assert!(automatic.artist.unwrap().span() > pinned.artist.unwrap().span());
        assert!(Columns::new(0.0, width, songs, &prefs).year.is_none());
        let preferences: ColumnPrefs = serde_json::from_str(r#"{"added":false}"#).unwrap();
        assert!(!preferences.added && !preferences.pin_added);

        prefs.added = false;
        assert!(Columns::new(0.0, width, songs, &prefs).added.is_none());
        assert!(
            Columns::new(0.0, NARROW_LIST - 1.0, songs, &prefs)
                .year
                .is_none()
        );
        prefs.year = false;
        assert!(Columns::new(0.0, NARROW_LIST, songs, &prefs).year.is_none());

        let playlist = ListStyle {
            added: false,
            ..songs
        };
        assert!(
            Columns::new(0.0, NARROW_LIST - 1.0, playlist, &ColumnPrefs::default())
                .year
                .is_some()
        );
    }

    #[test]
    fn keyboard_opens_the_column_menu_and_returns_focus_on_escape() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.enable_accesskit();
        let mut prefs = ColumnPrefs::default();
        let mut frame = |key: Option<egui::Key>| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(520.0, 320.0))),
                events: key
                    .into_iter()
                    .map(|key| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .collect(),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                header_row(ui, SONG_COLUMNS, Some((SongSort::Added, true)), &mut prefs);
            });
            output.textures_delta.clear();
            output.platform_output.accesskit_update.unwrap()
        };
        let name = "Choose song columns";
        let focused = |update: egui::accesskit::TreeUpdate| {
            update
                .nodes
                .iter()
                .any(|(id, node)| *id == update.focus && node.label() == Some(name))
        };
        let initial = frame(None);
        assert!(
            initial
                .nodes
                .iter()
                .any(|(_, node)| node.value() == Some("Sorted by Date Added ↓"))
        );
        let found = (0..8).any(|_| {
            frame(Some(egui::Key::Tab));
            focused(frame(None))
        });
        assert!(found, "Tab reaches {name}");
        frame(Some(egui::Key::Enter));
        let menu = frame(None);
        for option in ["Keep Date Added on narrow lists", "Sort by Date Added"] {
            assert!(
                menu.nodes
                    .iter()
                    .any(|(_, node)| node.label() == Some(option)),
                "missing {option}"
            );
        }
        frame(Some(egui::Key::Escape));
        assert!(focused(frame(None)));
        assert!(!egui::Popup::is_any_open(&ctx));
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

#[cfg(test)]
mod row_tests {
    use super::*;
    use tagcast_player::account::Track;

    struct Frame {
        labels: Vec<(String, Rect)>,
        focus: Option<String>,
        events: Vec<RowEvent>,
        /// The filled and outlined boxes, from back to front.
        boxes: Vec<egui::epaint::RectShape>,
    }

    impl Frame {
        fn find(&self, label: &str) -> Option<Rect> {
            self.labels
                .iter()
                .find(|(name, _)| name == label)
                .map(|(_, rect)| *rect)
        }
    }

    /// Three rows under a sortable header, the second one current.
    struct Rows {
        ctx: egui::Context,
        columns: ColumnPrefs,
        playing: bool,
        starred: Option<usize>,
        picked: Vec<usize>,
    }

    impl Rows {
        fn new(playing: bool) -> Self {
            let ctx = egui::Context::default();
            theme::install(&ctx);
            ctx.enable_accesskit();
            Self {
                ctx,
                columns: ColumnPrefs::default(),
                playing,
                starred: None,
                picked: Vec::new(),
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> Frame {
            self.frame_with(egui::Modifiers::NONE, events)
        }

        fn frame_with(
            &mut self,
            modifiers: egui::Modifiers,
            mut events: Vec<egui::Event>,
        ) -> Frame {
            events.insert(0, egui::Event::ModifiersChanged(modifiers));
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 300.0))),
                events,
                ..Default::default()
            };
            let style = ListStyle {
                number: Number::Index,
                artist: true,
                album: true,
                year: false,
                added: false,
                removable: false,
            };
            let mut row_events = Vec::new();
            let mut output = self.ctx.run_ui(raw, |ui| {
                let sort = Some((SongSort::Title, false));
                header_row(ui, style, sort, &mut self.columns);
                for (row, title) in ["One", "Two", "Three"].into_iter().enumerate() {
                    let track = Track {
                        title: title.into(),
                        artist: "An Artist".into(),
                        ..track(row as u64 + 1)
                    };
                    let state = RowState {
                        current: row == 1,
                        playing: self.playing,
                        selected: self.picked.contains(&row),
                        several: (self.picked.len() > 1 && self.picked.contains(&row))
                            .then_some(self.picked.len()),
                        dim: false,
                        playlist_action: true,
                        favourite: if self.starred == Some(row) {
                            Favourite::Local
                        } else {
                            Favourite::No
                        },
                        cover: None,
                        via: false,
                    };
                    track_row(
                        ui,
                        row,
                        &track,
                        row + 1,
                        style,
                        &self.columns,
                        state,
                        None,
                        &mut row_events,
                    );
                }
            });
            output.textures_delta.clear();
            let update = output.platform_output.accesskit_update.unwrap();
            let label = |node: &egui::accesskit::Node| node.label().map(str::to_owned);
            Frame {
                focus: update
                    .nodes
                    .iter()
                    .find(|(id, _)| *id == update.focus)
                    .and_then(|(_, node)| label(node)),
                labels: update
                    .nodes
                    .iter()
                    .filter_map(|(_, node)| {
                        let b = node.bounds()?;
                        let rect = Rect::from_min_max(
                            pos2(b.x0 as f32, b.y0 as f32),
                            pos2(b.x1 as f32, b.y1 as f32),
                        );
                        Some((label(node)?, rect))
                    })
                    .collect(),
                events: row_events,
                boxes: output
                    .shapes
                    .into_iter()
                    .filter_map(|entry| match entry.shape {
                        egui::Shape::Rect(shape) => Some(shape),
                        _ => None,
                    })
                    .collect(),
            }
        }

        fn press(&mut self, key: egui::Key) -> Frame {
            let pressed = self.frame(vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]);
            Frame {
                events: pressed.events,
                ..self.frame(Vec::new())
            }
        }

        fn click(&mut self, pos: egui::Pos2, button: egui::PointerButton) -> Frame {
            self.click_with(egui::Modifiers::NONE, pos, button)
        }

        fn click_with(
            &mut self,
            modifiers: egui::Modifiers,
            pos: egui::Pos2,
            button: egui::PointerButton,
        ) -> Frame {
            self.frame_with(modifiers, vec![egui::Event::PointerMoved(pos)]);
            let [down, up] = [true, false].map(|pressed| egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            });
            self.frame_with(modifiers, vec![down]);
            let clicked = self.frame_with(modifiers, vec![up]);
            Frame {
                events: clicked.events,
                ..self.frame(Vec::new())
            }
        }

        fn tab_to(&mut self, label: &str) {
            for _ in 0..20 {
                if self.press(egui::Key::Tab).focus.as_deref() == Some(label) {
                    return;
                }
            }
            panic!("{label} never took focus");
        }
    }

    fn track(id: u64) -> Track {
        Track {
            id,
            title: String::new(),
            artist: String::new(),
            album: "Album".into(),
            album_id: 0,
            disc: 0,
            number: id,
            seconds: 60.0,
            replay_gain: None,
            path: String::new(),
            mime: String::new(),
            artwork: 0,
            year: 0,
            added: 0,
            album_artist: String::new(),
            search: String::new(),
        }
    }

    const PLAYING: &str = "Two, An Artist, playing";

    #[test]
    fn the_icon_of_the_current_song_pauses_and_resumes_it() {
        for (playing, name) in [(true, "Pause Two"), (false, "Resume Two")] {
            let mut rows = Rows::new(playing);
            let label = if playing {
                PLAYING
            } else {
                "Two, An Artist, paused"
            };
            let row = rows.frame(Vec::new()).find(label).unwrap();
            let hovered = rows.frame(vec![egui::Event::PointerMoved(row.center())]);
            let icon = hovered.find(name).expect("shown on hover");
            let clicked = rows.click(icon.center(), egui::PointerButton::Primary);
            assert_eq!(clicked.events, [RowEvent::Toggle]);
        }
        let mut rows = Rows::new(true);
        let row = rows.frame(Vec::new()).find("One, An Artist").unwrap();
        let hovered = rows.frame(vec![egui::Event::PointerMoved(row.center())]);
        let icon = hovered.find("Play One").unwrap();
        let clicked = rows.click(icon.center(), egui::PointerButton::Primary);
        assert_eq!(clicked.events, [RowEvent::Play(0)]);
    }

    #[test]
    fn songs_play_and_open_their_menu_from_the_keyboard() {
        let mut rows = Rows::new(true);
        rows.tab_to("Three, An Artist");
        assert_eq!(
            rows.press(egui::Key::Space).events,
            [RowEvent::Pick(2, Pick::Only)],
            "Space selects"
        );
        assert_eq!(rows.press(egui::Key::Enter).events, [RowEvent::Play(2)]);
        assert_eq!(rows.press(egui::Key::Tab).focus.as_deref(), Some("More"));
        let menu = rows.press(egui::Key::Enter);
        assert!(menu.events.is_empty());
        assert!(menu.find("Play next").is_some());
        let closed = rows.press(egui::Key::Escape);
        assert!(closed.find("Play next").is_none());
        assert_eq!(closed.focus.as_deref(), Some("More"));
    }

    #[test]
    fn command_and_shift_clicks_pick_songs_also_on_links_and_buttons() {
        let left = egui::PointerButton::Primary;
        let mut rows = Rows::new(true);
        let row = rows.frame(Vec::new()).find("One, An Artist").unwrap();
        let hovered = rows.frame(vec![egui::Event::PointerMoved(row.center())]);
        let play = hovered.find("Play One").unwrap().center();
        // The artist's name starts where the title column ends.
        let artist = (0..row.width() as usize)
            .map(|x| pos2(row.left() + x as f32, row.center().y - 2.0))
            .step_by(20)
            .find(|pos| rows.click(*pos, left).events == [RowEvent::Artist(0)])
            .expect("the artist is a link");
        for pos in [play, artist, row.center()] {
            for (modifiers, how) in [
                (egui::Modifiers::COMMAND, Pick::Toggle),
                (egui::Modifiers::SHIFT, Pick::Through),
            ] {
                // A pause, so that the next two clicks count as a double-click.
                for _ in 0..40 {
                    rows.frame(Vec::new());
                }
                // It does not play the song.
                for _ in 0..2 {
                    let clicked = rows.click_with(modifiers, pos, left);
                    assert_eq!(clicked.events, [RowEvent::Pick(0, how)]);
                }
            }
        }
    }

    #[test]
    fn shift_and_an_arrow_pick_the_next_song_along() {
        let mut rows = Rows::new(true);
        rows.tab_to("One, An Artist");
        let press = |rows: &mut Rows, key| {
            let modifiers = egui::Modifiers::SHIFT;
            let pressed = egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            };
            let events = rows.frame_with(modifiers, vec![pressed]).events;
            let next = rows.frame_with(modifiers, Vec::new());
            assert!(next.events.is_empty(), "one row at a time");
            (events, next.focus)
        };
        let (only, through) = (
            |row| RowEvent::Pick(row, Pick::Only),
            |row| RowEvent::Pick(row, Pick::Through),
        );
        let (events, focus) = press(&mut rows, egui::Key::ArrowDown);
        assert_eq!(events, [only(0), through(1)]);
        assert_eq!(focus.as_deref(), Some(PLAYING));
        rows.picked = vec![0, 1];
        let (events, focus) = press(&mut rows, egui::Key::ArrowDown);
        assert_eq!(events, [through(2)]);
        assert_eq!(focus.as_deref(), Some("Three, An Artist"));
        rows.picked = vec![0, 1, 2];
        assert!(
            press(&mut rows, egui::Key::ArrowDown).0.is_empty(),
            "the end"
        );
        assert_eq!(press(&mut rows, egui::Key::ArrowUp).0, [through(1)]);
        assert_eq!(press(&mut rows, egui::Key::ArrowUp).0, [through(0)]);
        let (events, focus) = press(&mut rows, egui::Key::ArrowUp);
        assert!(events.is_empty());
        assert_eq!(focus.as_deref(), Some("One, An Artist"), "not the header");
        // An arrow alone only moves focus.
        assert!(rows.press(egui::Key::ArrowDown).events.is_empty());

        // A click does not take focus, but the arrows go on from there.
        let mut rows = Rows::new(true);
        let row = rows.frame(Vec::new()).find("Three, An Artist").unwrap();
        let title = pos2(row.left() + 60.0, row.center().y);
        let clicked = rows.click(title, egui::PointerButton::Primary);
        assert_eq!((clicked.events, clicked.focus), (vec![only(2)], None));
        rows.picked = vec![2];
        let (events, focus) = press(&mut rows, egui::Key::ArrowUp);
        assert_eq!(events, [through(1)]);
        assert_eq!(focus.as_deref(), Some(PLAYING));
    }

    #[test]
    fn picking_with_arrows_scrolls_through_a_long_list() {
        let ids = 1..=200_u64;
        let library = serde_json::json!({"library": {
            "artists": {},
            "albums": {"10": {"name": "Album", "artist_id": 0, "tracks": ids.clone().collect::<Vec<_>>()}},
            "tracks": ids.map(|id| (id.to_string(), serde_json::json!({
                "title": format!("Song {id}"), "album_id": 10,
                "track": id, "file": format!("/128/a/{id}"),
            }))).collect::<serde_json::Map<_, _>>(),
        }});
        let library = tagcast_player::account::Library::parse(&library).unwrap();
        let catalog = Catalog::with_ignore_the(library, false);
        // A search in the list leaves every second song.
        let rows: Vec<usize> = (0..200).collect();
        let filter = SongFilter {
            query: "song".into(),
            matches: rows.iter().copied().step_by(2).collect(),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut art = Artwork::new(ctx.clone());
        let mut columns = ColumnPrefs::default();
        let mut picked = Picked::default();
        let mut frame = |modifiers, key: Option<egui::Key>| {
            let mut events = vec![egui::Event::ModifiersChanged(modifiers)];
            events.extend(key.map(|key| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }));
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 300.0))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw, |ui| {
                let mut events = Vec::new();
                let context = ListContext {
                    catalog: &catalog,
                    art: &mut art,
                    prefs: &mut columns,
                    local: &[],
                    now: (None, false),
                    playlist_actions: true,
                    picked: &picked,
                    filter: Some(&filter),
                    reset_scroll: false,
                    via_from: None,
                };
                let style = ListStyle {
                    number: Number::Index,
                    artist: true,
                    album: true,
                    year: false,
                    added: false,
                    removable: false,
                };
                library_list(ui, "long", context, &rows, &[], style, None, &mut events);
                picked.next_frame();
                let found = filter.positions();
                row_actions(
                    &catalog,
                    &rows,
                    found,
                    events,
                    &mut picked,
                    None,
                    &mut Vec::new(),
                );
            });
            output.textures_delta.clear();
            let list = Listed {
                len: rows.len(),
                found: None,
                key: |row: usize| catalog.track(rows[row]).id,
            };
            picked.rows(&list)
        };
        let shift = egui::Modifiers::SHIFT;
        // The first song comes after the buttons in the header.
        for _ in 0..20 {
            if !frame(shift, Some(egui::Key::ArrowDown)).is_empty() {
                break;
            }
            frame(egui::Modifiers::NONE, Some(egui::Key::Tab));
        }
        for _ in 1..30 {
            frame(shift, Some(egui::Key::ArrowDown));
        }
        let picked: Vec<usize> = (0..=60).step_by(2).collect();
        assert_eq!(frame(shift, None), picked);
        for _ in 0..25 {
            frame(shift, Some(egui::Key::ArrowUp));
        }
        assert_eq!(frame(shift, None), picked[..=5]);
    }

    #[test]
    fn the_menu_of_a_picked_song_is_for_all_of_them() {
        let right = egui::PointerButton::Secondary;
        let mut rows = Rows::new(true);
        rows.picked = vec![0, 2];
        let row = rows.frame(Vec::new()).find("One, An Artist").unwrap();
        let menu = rows.click(row.center(), right);
        assert!(menu.find("Go to artist").is_none());
        let item = menu.find("Add 2 songs to playlist…").unwrap();
        let clicked = rows.click(item.center(), egui::PointerButton::Primary);
        assert_eq!(
            clicked.events,
            [RowEvent::Together(Together::AddToPlaylist)]
        );
        // The menu of another song is only for that one.
        let other = rows.frame(Vec::new()).find(PLAYING).unwrap();
        let menu = rows.click(other.center(), right);
        assert!(menu.find("Go to artist").is_some());
        assert!(menu.find("Add to queue").is_some());
    }

    #[test]
    fn picked_songs_are_queued_in_list_order_without_hidden_ones() {
        let library = serde_json::json!({"library": {
            "artists": {"1": {"name": "An Artist"}},
            "albums": {"10": {"name": "Album", "artist_id": 1, "tracks": [1, 2, 3, 4]}},
            "tracks": (1..=4).map(|id| (id.to_string(), serde_json::json!({
                "title": format!("Song {id}"), "artist_id": 1, "album_id": 10,
                "track": id, "file": format!("/128/a/{id}"),
            }))).collect::<serde_json::Map<_, _>>(),
        }});
        let library = tagcast_player::account::Library::parse(&library).unwrap();
        let catalog = Catalog::with_ignore_the(library, false);
        let id = |index: usize| catalog.track(index).id;
        let rows = [3, 2, 1, 0];
        let mut picked = Picked::default();
        let mut apply = |found: Option<&[usize]>, events| {
            let mut actions = Vec::new();
            row_actions(
                &catalog,
                &rows,
                found,
                events,
                &mut picked,
                None,
                &mut actions,
            );
            actions
        };
        let pick = |row, how| RowEvent::Pick(row, how);
        let picks = vec![
            pick(3, Pick::Only),
            pick(0, Pick::Toggle),
            pick(1, Pick::Toggle),
        ];
        assert!(apply(None, picks).is_empty());
        let queued = apply(None, vec![RowEvent::Together(Together::Next)]);
        let [Action::Enqueue { tracks, next: true }] = &queued[..] else {
            panic!("one action for all songs");
        };
        assert_eq!(tracks, &[3, 2, 0]);
        let search: &[usize] = &[1, 2, 3];
        let added = apply(
            Some(search),
            vec![RowEvent::Together(Together::AddToPlaylist)],
        );
        let [Action::OpenPlaylistEdit(selection)] = &added[..] else {
            panic!("one action for all songs");
        };
        assert_eq!(selection, &Selection::Songs(vec![id(2), id(0)]));
        let one = apply(
            Some(&[0]),
            vec![RowEvent::Together(Together::AddToPlaylist)],
        );
        let [Action::OpenPlaylistEdit(selection)] = &one[..] else {
            panic!("one action");
        };
        assert_eq!(selection, &Selection::Song(id(3)));
        assert!(apply(Some(&[]), vec![RowEvent::Together(Together::Play)]).is_empty());
        apply(None, vec![RowEvent::Together(Together::Clear)]);
        assert!(!picked.contains(id(3)));
    }

    #[test]
    fn the_focus_ring_shows_on_a_picked_song() {
        let mut rows = Rows::new(true);
        rows.tab_to("One, An Artist");
        rows.picked = vec![0];
        let frame = rows.frame(Vec::new());
        let row = frame.find("One, An Artist").unwrap();
        let colors = theme::colors(&rows.ctx);
        let on_row = |shape: &&egui::epaint::RectShape| shape.rect == row;
        let boxes: Vec<_> = frame.boxes.iter().filter(on_row).collect();
        let fill = boxes.iter().position(|b| b.fill == colors.surface_hi);
        let ring = boxes.iter().position(|b| b.stroke.width == 2.0);
        assert!(fill.is_some() && fill < ring, "the ring is on top");
    }

    #[test]
    fn focus_stays_on_its_song_when_buttons_appear_above_it() {
        let mut rows = Rows::new(true);
        rows.tab_to(PLAYING);
        rows.starred = Some(0);
        rows.frame(Vec::new());
        assert_eq!(rows.frame(Vec::new()).focus.as_deref(), Some(PLAYING));
        let first = rows.frame(Vec::new());
        let first = first.find("One, An Artist, favourite").unwrap();
        rows.frame(vec![egui::Event::PointerMoved(first.center())]);
        assert_eq!(rows.frame(Vec::new()).focus.as_deref(), Some(PLAYING));
    }

    #[test]
    fn right_clicking_a_column_name_opens_the_column_menu() {
        let mut rows = Rows::new(false);
        let title = rows.frame(Vec::new()).find("Sort by TITLE ↑").unwrap();
        let open = rows.click(title.center(), egui::PointerButton::Secondary);
        assert!(open.find("Reset column widths").is_some());
    }

    #[test]
    fn sliders_answer_the_arrow_keys_when_focused() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut value = 0.5;
        let mut frame = |key: Option<egui::Key>| {
            let events = key.map(|key| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            });
            let raw = egui::RawInput {
                events: events.into_iter().collect(),
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw, |ui| {
                let bar = Rect::from_min_size(pos2(20.0, 20.0), vec2(100.0, 4.0));
                let (_, release, _) =
                    slider(ui, Id::unique("volume"), "Volume", bar, value, 0.05, true);
                value = release.unwrap_or(value);
            });
            output.textures_delta.clear();
            value
        };
        assert_eq!(frame(Some(egui::Key::ArrowRight)), 0.5, "not focused yet");
        frame(Some(egui::Key::Tab));
        frame(None);
        assert_eq!(frame(Some(egui::Key::ArrowRight)), 0.55);
        assert_eq!(frame(Some(egui::Key::ArrowUp)), 0.6);
        for _ in 0..20 {
            frame(Some(egui::Key::ArrowLeft));
        }
        assert_eq!(frame(None), 0.0);
    }
}

#[cfg(test)]
mod tile_tests {
    use super::*;
    use serde_json::json;
    use tagcast_player::account::Library;

    /// Two albums side by side; the first has two discs that are shown as one.
    fn catalog() -> Catalog {
        Catalog::new(
            Library::parse(&json!({
                "library": {
                    "artists": {"1": {"name": "An Artist"}, "2": {"name": "Other"}},
                    "albums": {
                        "10": {"name": "One Album", "artist_id": 1, "year": 1998, "disc": 1,
                               "tracks": [101]},
                        "20": {"name": "One Album", "artist_id": 1, "year": 1998, "disc": 2,
                               "tracks": [201]},
                        "30": {"name": "Second", "artist_id": 2, "year": 2001, "tracks": [301]}
                    },
                    "tracks": {
                        "101": {"title": "One", "artist_id": 1, "album_id": 10, "track": 1,
                                "file": "/128/a/101", "uploaded_on": "2020-06-01"},
                        "201": {"title": "Two", "artist_id": 1, "album_id": 20, "track": 1,
                                "file": "/128/a/201", "uploaded_on": "2020-06-01"},
                        "301": {"title": "Three", "artist_id": 2, "album_id": 30, "track": 1,
                                "file": "/128/a/301", "uploaded_on": "2021-01-01"}
                    }
                }
            }))
            .unwrap(),
        )
    }

    #[test]
    fn a_starred_disc_stars_the_album_it_is_shown_in() {
        let c = catalog();
        let merged = c.album_index[&10];
        assert_eq!(c.album_index[&20], merged, "both discs show as one album");
        let other = c.album_index[&30];
        assert!(album_saved(&c, &[20], merged));
        assert!(album_saved(&c, &[10, 30], other));
        assert!(!album_saved(&c, &[30, 999], merged));
        assert!(!album_saved(&c, &[], other));
    }

    #[test]
    fn tile_commands_use_the_existing_queue_and_favourite_actions() {
        let c = catalog();
        let slot = c.album_index[&30];
        let album = &c.albums[slot];
        let mut actions = Vec::new();
        tile_actions(
            &c,
            vec![
                TileEvent::Favourite(slot),
                TileEvent::Play(slot, true),
                TileEvent::Enqueue(slot, true),
                TileEvent::Enqueue(slot, false),
                TileEvent::Artist(slot),
            ],
            &mut actions,
        );
        assert!(matches!(actions[0], Action::ToggleFavourite(id) if id == album.id));
        assert!(matches!(
            &actions[1],
            Action::Play { tracks, start: None, shuffle: Some(true) } if tracks == &album.tracks
        ));
        assert!(matches!(&actions[2], Action::Enqueue { next: true, .. }));
        assert!(matches!(&actions[3], Action::Enqueue { next: false, .. }));
        let artist = c.artist_by_name("Other", ArtistRole::Album).unwrap();
        assert!(matches!(
            &actions[4],
            Action::Go(Page::Artist(ArtistRole::Album, key)) if key == &artist.key
        ));
    }

    /// What one frame of two album tiles shows to a screen reader.
    struct Frame {
        nodes: Vec<(String, Rect)>,
        focus: Option<String>,
        events: Vec<TileEvent>,
    }

    impl Frame {
        fn find(&self, label: &str) -> Option<Rect> {
            self.nodes
                .iter()
                .find(|(name, _)| name == label)
                .map(|(_, rect)| *rect)
        }
    }

    struct Harness {
        ctx: egui::Context,
        art: Artwork,
        catalog: Catalog,
        favourites: Vec<u64>,
    }

    impl Harness {
        fn new() -> Self {
            let ctx = egui::Context::default();
            theme::install(&ctx);
            ctx.enable_accesskit();
            Self {
                art: Artwork::new(ctx.clone()),
                ctx,
                catalog: catalog(),
                favourites: Vec::new(),
            }
        }

        fn frame(&mut self, input: Vec<egui::Event>) -> Frame {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0))),
                events: input,
                ..Default::default()
            };
            let mut events = Vec::new();
            let mut output = self.ctx.run_ui(raw, |ui| {
                let context = TileContext {
                    playing_album: None,
                    playlist_actions: true,
                    favourites: &self.favourites,
                };
                for (column, id) in [10, 30].into_iter().enumerate() {
                    let rect = Rect::from_min_size(
                        pos2(20.0 + column as f32 * 200.0, 20.0),
                        vec2(160.0, 220.0),
                    );
                    let slot = self.catalog.album_index[&id];
                    album_tile(
                        ui,
                        rect,
                        &self.catalog,
                        &mut self.art,
                        slot,
                        context,
                        2,
                        None,
                        &mut events,
                    );
                }
            });
            output.textures_delta.clear();
            let update = output.platform_output.accesskit_update.expect("accesskit");
            let label = |node: &egui::accesskit::Node| node.label().map(str::to_owned);
            let focus = update
                .nodes
                .iter()
                .find(|(id, _)| *id == update.focus)
                .and_then(|(_, node)| label(node));
            let nodes = update
                .nodes
                .iter()
                .filter_map(|(_, node)| {
                    let bounds = node.bounds()?;
                    let rect = Rect::from_min_max(
                        pos2(bounds.x0 as f32, bounds.y0 as f32),
                        pos2(bounds.x1 as f32, bounds.y1 as f32),
                    );
                    Some((label(node)?, rect))
                })
                .collect();
            Frame {
                nodes,
                focus,
                events,
            }
        }

        /// Presses a key and returns the next frame, with what the key did.
        fn press(&mut self, key: egui::Key, modifiers: egui::Modifiers) -> Frame {
            let pressed = self.frame(vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }]);
            Frame {
                events: pressed.events,
                ..self.frame(Vec::new())
            }
        }

        /// Moves down the open menu until `item` has focus.
        fn arrow_to(&mut self, item: &str) {
            for _ in 0..8 {
                let frame = self.press(egui::Key::ArrowDown, egui::Modifiers::NONE);
                if frame.focus.as_deref() == Some(item) {
                    return;
                }
            }
            panic!("{item} never took focus");
        }

        fn click(&mut self, pos: egui::Pos2, button: egui::PointerButton) -> Frame {
            let event = |pressed| egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![egui::Event::PointerMoved(pos)]);
            self.frame(vec![event(true)]);
            let clicked = self.frame(vec![event(false)]);
            let shown = self.frame(Vec::new());
            Frame {
                events: clicked.events,
                ..shown
            }
        }
    }

    const MORE: &str = "More options for One Album";

    #[test]
    fn tab_reaches_the_more_button_between_tiles() {
        let mut h = Harness::new();
        assert!(
            h.frame(Vec::new()).find(MORE).is_none(),
            "hidden until used"
        );
        let tile = h.press(egui::Key::Tab, egui::Modifiers::NONE);
        assert_eq!(tile.focus.as_deref(), Some("One Album by An Artist"));
        assert!(tile.find(MORE).is_some(), "focus shows the button");
        let more = h.press(egui::Key::Tab, egui::Modifiers::NONE);
        assert_eq!(more.focus.as_deref(), Some(MORE));
        let next = h.press(egui::Key::Tab, egui::Modifiers::NONE);
        assert_eq!(next.focus.as_deref(), Some("Second by Other"));
        assert!(next.find(MORE).is_none());
        assert!(next.find("More options for Second").is_some());
        let back = h.press(egui::Key::Tab, egui::Modifiers::SHIFT);
        assert_eq!(back.focus.as_deref(), Some("One Album by An Artist"));
    }

    #[test]
    fn the_more_button_opens_the_menu_without_opening_the_album() {
        let mut h = Harness::new();
        h.press(egui::Key::Tab, egui::Modifiers::NONE);
        h.press(egui::Key::Tab, egui::Modifiers::NONE);
        h.frame(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        let menu = h.frame(Vec::new());
        assert!(menu.events.is_empty(), "Enter on ⋯ does not open the album");
        for item in [
            "Play",
            "Shuffle",
            "Play next",
            "Add to queue",
            "Go to artist",
        ] {
            assert!(menu.find(item).is_some(), "{item} is in the menu");
        }
        let add = menu.find("Add to Favourites").expect("menu is open");
        let clicked = h.click(add.center(), egui::PointerButton::Primary);
        let slot = h.catalog.album_index[&10];
        assert!(matches!(clicked.events[..], [TileEvent::Favourite(s)] if s == slot));
        assert!(
            clicked.find("Add to Favourites").is_none(),
            "the menu closes"
        );
    }

    #[test]
    fn album_tile_playlist_command_selects_the_whole_album() {
        let mut h = Harness::new();
        h.press(egui::Key::Tab, egui::Modifiers::NONE);
        h.press(egui::Key::Tab, egui::Modifiers::NONE);
        let opened = h.press(egui::Key::Enter, egui::Modifiers::NONE);
        assert!(opened.find(ADD_TO_PLAYLIST).is_some());
        h.arrow_to(ADD_TO_PLAYLIST);
        let chosen = h.press(egui::Key::Enter, egui::Modifiers::NONE);

        let mut actions = Vec::new();
        tile_actions(&h.catalog, chosen.events, &mut actions);
        assert!(matches!(
            actions.as_slice(),
            [Action::OpenPlaylistEdit(Selection::Album(id))]
                if *id == h.catalog.albums[h.catalog.album_index[&20]].id
        ));
    }

    #[test]
    fn escape_closes_the_menu_and_returns_focus_to_its_button() {
        let items = ["Play", "Shuffle", "Play next", "Add to queue"];
        let mut h = Harness::new();
        h.press(egui::Key::Tab, egui::Modifiers::NONE);
        h.press(egui::Key::Tab, egui::Modifiers::NONE);
        // Straight after opening it, and after moving into it.
        for move_in in [None, Some(egui::Key::ArrowDown), Some(egui::Key::Tab)] {
            let open = h.press(egui::Key::Enter, egui::Modifiers::NONE);
            assert!(open.find("Play next").is_some(), "the menu is open");
            if let Some(key) = move_in {
                let inside = h.press(key, egui::Modifiers::NONE);
                let focus = inside.focus.as_deref().unwrap_or_default();
                assert!(items.contains(&focus), "{key:?} moved to {focus:?}");
            }
            let closed = h.press(egui::Key::Escape, egui::Modifiers::NONE);
            assert!(closed.find("Play next").is_none(), "Escape closes it");
            assert_eq!(closed.focus.as_deref(), Some(MORE), "after {move_in:?}");
            assert!(closed.events.is_empty());
        }
        let next = h.press(egui::Key::Tab, egui::Modifiers::NONE);
        assert_eq!(next.focus.as_deref(), Some("Second by Other"));
    }

    #[test]
    fn choosing_an_item_from_the_keyboard_keeps_focus_on_the_button() {
        let mut h = Harness::new();
        let slot = h.catalog.album_index[&10];
        h.press(egui::Key::Tab, egui::Modifiers::NONE);
        h.press(egui::Key::Tab, egui::Modifiers::NONE);
        for (item, key) in [
            ("Play next", egui::Key::Enter),
            ("Add to Favourites", egui::Key::Space),
        ] {
            h.press(egui::Key::Enter, egui::Modifiers::NONE);
            h.arrow_to(item);
            let chosen = h.press(key, egui::Modifiers::NONE);
            assert!(chosen.find("Play next").is_none(), "{item} closes the menu");
            assert_eq!(chosen.focus.as_deref(), Some(MORE), "after {item}");
            match chosen.events[..] {
                [TileEvent::Enqueue(s, true)] if item == "Play next" => assert_eq!(s, slot),
                [TileEvent::Favourite(s)] if item == "Add to Favourites" => assert_eq!(s, slot),
                _ => panic!("{item} sent the wrong command"),
            }
        }
        // Go to artist leaves the page, so focus is not pulled back to the tile.
        h.press(egui::Key::Enter, egui::Modifiers::NONE);
        h.arrow_to("Go to artist");
        let gone = h.press(egui::Key::Enter, egui::Modifiers::NONE);
        assert!(matches!(gone.events[..], [TileEvent::Artist(s)] if s == slot));
        assert_ne!(gone.focus.as_deref(), Some(MORE));
    }

    #[test]
    fn right_click_names_the_favourite_by_its_current_state() {
        let mut h = Harness::new();
        // The second disc is starred, which stars the album it is shown in.
        h.favourites = vec![20];
        let tile = h.frame(Vec::new()).find("One Album by An Artist").unwrap();
        let menu = h.click(tile.center(), egui::PointerButton::Secondary);
        assert!(
            menu.events.is_empty(),
            "right-click does not open the album"
        );
        assert!(menu.find("Remove from Favourites").is_some());
        assert!(menu.find("Add to Favourites").is_none());
    }

    #[test]
    fn clicking_a_tile_still_opens_its_album() {
        let mut h = Harness::new();
        let tile = h.frame(Vec::new()).find("Second by Other").unwrap();
        let clicked = h.click(tile.center(), egui::PointerButton::Primary);
        let slot = h.catalog.album_index[&30];
        assert!(matches!(clicked.events[..], [TileEvent::Open(s)] if s == slot));
    }
}
