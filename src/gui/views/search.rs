//! The search page.

use super::*;

/// Which part of the search results is showing.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::gui) enum SearchTab {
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
pub(super) fn artist_roles(artist: &Artist) -> String {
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

impl App {
    pub(in crate::gui) fn search_page(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let now = self.now();
        let tile_context = TileContext {
            playing_album: self.playing_album(),
            playlist_actions: self.playlist_action_available(),
            favourites: &self.listening.albums,
        };
        let role = self.artist_role();
        let catalog = self.catalog.as_ref().unwrap();
        let query = self.account.query.trim().to_owned();
        let results = match &self.account.search {
            Some((q, results)) if *q == query => results.clone(),
            _ => {
                let results = Arc::new(catalog.search(&query));
                self.account.search = Some((query.clone(), results.clone()));
                self.account.search_tab = SearchTab::All;
                self.account.search_shown = catalog::SEARCH_SONGS;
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
                if found == Some(0) && self.account.search_tab != tab {
                    continue;
                }
                let label = match found {
                    Some(found) => format!("{label}  {}", catalog::count(found, "", "").trim()),
                    None => label.to_owned(),
                };
                if theme::chip(ui, &label, self.account.search_tab == tab).clicked() {
                    self.account.search_tab = tab;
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
        let found = match self.account.search_tab {
            SearchTab::All => Some(&FIRST[..results.tracks.len().min(FIRST.len())]),
            SearchTab::Songs => None,
            _ => Some(&FIRST[..0]),
        };
        match self.account.search_tab {
            SearchTab::All => {
                let mut tab = None;
                let chosen = picked::bar(
                    ui,
                    &self.account.picked,
                    false,
                    tile_context.playlist_actions,
                );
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
                                    picked: &self.account.picked,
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
                    self.account.search_tab = tab;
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
                let shown = self
                    .account
                    .search_shown
                    .max(catalog::SEARCH_SONGS)
                    .min(results.tracks.len());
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
                        picked: &self.account.picked,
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
                    self.account.search_shown = shown + catalog::SEARCH_SONGS;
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
            &mut self.account.picked,
            None,
            actions,
        );
    }
}
