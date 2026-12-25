//! Song tables: columns, rows, their menus, and what clicks on them do.

use super::*;

pub(super) const ROW: f32 = 34.0;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Number {
    Track,
    Index,
    /// The album cover instead of a number, for lists where a row number says little.
    Cover,
}

/// The columns a table can show. The user's `ColumnPrefs` can hide some of them.
#[derive(Clone, Copy)]
pub(super) struct ListStyle {
    pub(super) number: Number,
    pub(super) artist: bool,
    pub(super) album: bool,
    pub(super) year: bool,
    pub(super) added: bool,
    pub(super) removable: bool,
}

/// Which optional song columns show, and how the flexible ones share the width.
#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(in crate::gui) struct ColumnPrefs {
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
pub(super) enum RowEvent {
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
pub(super) enum Favourite {
    No,
    Local,
    /// Marked in iBroadcast; Lite shows it but does not change it.
    Remote,
}

pub(super) fn favourite_of(catalog: &Catalog, local: &[u64], track: u64) -> Favourite {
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

pub(super) struct RowState {
    pub(super) current: bool,
    pub(super) playing: bool,
    pub(super) selected: bool,
    /// The number of picked songs, if this is one of several.
    pub(super) several: Option<usize>,
    pub(super) dim: bool,
    pub(super) playlist_action: bool,
    pub(super) favourite: Favourite,
    /// For `Number::Cover`: the cover, once it has loaded.
    pub(super) cover: Option<egui::TextureId>,
    /// Found by search only through the album artist.
    pub(super) via: bool,
}

pub(super) fn header_row(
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
pub(super) fn track_row(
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
    let title = theme::clipped_split(
        &painter,
        pos2(title_range.min, y - 8.5),
        &track.title,
        split,
        title_font.clone(),
        title_color,
        colors.faint,
        title_range.span(),
    );
    theme::full_text(ui, title, &track.title, title_font, title_range.span());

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
        let response = (enabled && buttons)
            .then(|| ui.interact(shown.expand(2.0), id.with(key), Sense::click()));
        theme::full_text(ui, shown, label, font.clone(), range.span());
        let Some(response) = response else {
            return false;
        };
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
pub(in crate::gui) struct SongFilter {
    owner: Option<Id>,
    query: String,
    matches: Vec<usize>,
    reset_scroll: bool,
}

impl SongFilter {
    pub(in crate::gui) fn show(
        &mut self,
        ui: &mut Ui,
        id: Id,
        hint: &str,
        catalog: &Catalog,
        tracks: &[usize],
    ) {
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

    pub(in crate::gui) fn positions(&self) -> Option<&[usize]> {
        (!self.query.trim().is_empty()).then_some(&self.matches)
    }
}

/// What a song table needs from the app besides its rows.
pub(super) struct ListContext<'a> {
    pub(super) catalog: &'a Catalog,
    pub(super) art: &'a mut Artwork,
    pub(super) prefs: &'a mut ColumnPrefs,
    /// Songs starred on this computer.
    pub(super) local: &'a [u64],
    pub(super) now: (Option<u64>, bool),
    pub(super) playlist_actions: bool,
    pub(super) picked: &'a Picked,
    pub(super) filter: Option<&'a SongFilter>,
    pub(super) reset_scroll: bool,
    /// Search results: rows from here on matched only through the album artist.
    pub(super) via_from: Option<usize>,
}

/// Draws one display row of a song table: a disc heading or a song.
#[allow(clippy::too_many_arguments)]
pub(super) fn list_entry(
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

pub(super) struct ListOutput {
    /// The column header the user clicked to sort by.
    pub(super) sorted: Option<SongSort>,
    /// The last row is on screen.
    pub(super) end_in_view: bool,
}

/// A virtualised song table, with the bar for several picked songs under it.
/// Row events refer to positions in `rows`.
#[allow(clippy::too_many_arguments)]
pub(super) fn library_list(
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
pub(super) fn short_list(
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
pub(super) fn row_actions(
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
pub(super) fn together(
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

#[cfg(test)]
mod tests {
    use super::*;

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
        /// Text drawn in full, without an ellipsis.
        whole: Vec<String>,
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
        artist: &'static str,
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
                artist: "An Artist",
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
                        artist: self.artist.into(),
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
                whole: output
                    .shapes
                    .iter()
                    .filter_map(|entry| match &entry.shape {
                        egui::Shape::Text(text) if !text.galley.elided => {
                            Some(text.galley.text().to_owned())
                        }
                        _ => None,
                    })
                    .collect(),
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
    fn a_shortened_link_shows_its_full_text_and_still_opens() {
        const LONG: &str = "An Artist with a name that is much too long for the column it is in";
        let mut rows = Rows::new(true);
        rows.artist = LONG;
        let left = egui::PointerButton::Primary;
        let row = rows
            .frame(Vec::new())
            .labels
            .iter()
            .find(|(label, _)| label.starts_with("One, "))
            .unwrap()
            .1;
        let artist = (0..row.width() as usize)
            .map(|x| pos2(row.left() + x as f32, row.center().y - 2.0))
            .step_by(20)
            .find(|pos| rows.click(*pos, left).events == [RowEvent::Artist(0)])
            .expect("the artist is a link");
        let shown = |frame: Frame| frame.whole.iter().any(|text| text == LONG);
        rows.frame(vec![egui::Event::PointerMoved(pos2(1.0, 290.0))]);
        assert!(!shown(rows.frame(Vec::new())));
        rows.frame(vec![egui::Event::PointerMoved(artist)]);
        assert!((0..90).any(|_| shown(rows.frame(Vec::new()))));
        assert_eq!(rows.click(artist, left).events, [RowEvent::Artist(0)]);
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
}
