//! The Playlists page and the page of one playlist.

use super::*;

/// A playlist in the search results: its tile, title and song count.
pub(super) fn playlist_row(
    ui: &mut Ui,
    catalog: &Catalog,
    art: &mut Artwork,
    index: usize,
) -> bool {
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

impl App {
    pub(in crate::gui) fn playlists_page(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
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
                &mut self.account.playlists_query,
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
        let query = fold(&self.account.playlists_query);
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

    pub(in crate::gui) fn playlist_page(
        &mut self,
        ui: &mut Ui,
        index: usize,
        actions: &mut Vec<Action>,
    ) {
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
            self.account.song_filter.show(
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
                    picked: &self.account.picked,
                    filter: Some(&self.account.song_filter),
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
            self.account.song_filter.positions(),
            events,
            &mut self.account.picked,
            None,
            actions,
        );
    }
}
