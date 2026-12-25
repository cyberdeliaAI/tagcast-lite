//! Album covers in a grid, with their menus.

use super::*;

pub(super) const GAP: f32 = 14.0;

pub(super) enum TileEvent {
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
pub(super) struct TileContext<'a> {
    /// The album of the song that is playing.
    pub(super) playing_album: Option<u64>,
    pub(super) playlist_actions: bool,
    /// Albums starred on this computer.
    pub(super) favourites: &'a [u64],
}

/// Whether an album is starred on this computer. A starred disc of a merged
/// album stars the whole album, as on the album page.
pub(super) fn album_saved(catalog: &Catalog, favourites: &[u64], album_index: usize) -> bool {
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
pub(super) fn tile_text_height(ui: &Ui, rows: usize, detail: bool) -> f32 {
    let (title, small) = ui.fonts_mut(|fonts| {
        (
            fonts.row_height(&strong(Size::BODY)),
            fonts.row_height(&regular(Size::SMALL)),
        )
    });
    8.0 + title * rows as f32 + 3.0 + small + if detail { 2.0 + small } else { 0.0 }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn album_tile(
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

pub(super) fn grid_scroll(ui: &Ui, salt: &str, reset: bool) -> egui::ScrollArea {
    if reset {
        let id = ui.make_persistent_id(egui::IdSalt::new(salt));
        egui::scroll_area::State::default().store(ui.ctx(), id);
    }
    egui::ScrollArea::vertical()
        .id_salt(salt)
        .auto_shrink([false, false])
}

pub(super) struct AlbumGrid {
    pub(super) salt: &'static str,
    pub(super) reset: bool,
    pub(super) detail: Option<AlbumSort>,
    pub(super) sections: AlbumSections,
    pub(super) size: CoverSize,
}

pub(super) enum AlbumSections {
    None,
    BySort(AlbumSort),
    ByCredit { album_artist_count: usize },
}

pub(super) fn album_sort_controls(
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

pub(super) fn album_grid(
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

pub(super) fn tile_actions(catalog: &Catalog, events: Vec<TileEvent>, actions: &mut Vec<Action>) {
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

#[cfg(test)]
mod tests {
    use super::*;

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
