//! The Home page.

use super::*;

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

impl App {
    /// The start page: recent albums and ways into the library.
    pub(in crate::gui) fn home_page(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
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
            .account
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
            self.account.home_picks = None;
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
}
