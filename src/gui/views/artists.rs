//! The Artists page and the page of one artist.

use super::*;

/// A rounded pill for an artist in the search results: picture, name and roles.
pub(super) fn artist_pill(
    ui: &mut Ui,
    catalog: &Catalog,
    art: &mut Artwork,
    artist: &Artist,
) -> bool {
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

/// A grid of round artist pictures. `role_of` picks the page an artist opens in.
#[allow(clippy::too_many_arguments)]
pub(super) fn artist_grid(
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

pub(super) fn artist_texture(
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
    let name_at = pos2(rect.center().x - name.size().x / 2.0, image.bottom() + 9.0);
    let shown = Rect::from_min_size(name_at, name.size());
    painter.galley(name_at, name, colors.text);
    theme::full_text(ui, shown, &artist.name, strong(Size::BODY), width);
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

pub(super) fn artist_picture(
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

impl App {
    pub(in crate::gui) fn artists_page(
        &mut self,
        ui: &mut Ui,
        role: ArtistRole,
        actions: &mut Vec<Action>,
    ) {
        let catalog = self.catalog.as_ref().unwrap();
        let browser = &mut self.account.artist_browsers[role as usize];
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

    pub(in crate::gui) fn artist_page(
        &mut self,
        ui: &mut Ui,
        role: ArtistRole,
        key: &str,
        actions: &mut Vec<Action>,
    ) {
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
                    &crate::gui::discovery::Subject::Artist(artist.name.clone()),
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
            self.account.song_filter.show(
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
                    picked: &self.account.picked,
                    filter: Some(&self.account.song_filter),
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
                self.account.song_filter.positions(),
                events,
                &mut self.account.picked,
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
}
