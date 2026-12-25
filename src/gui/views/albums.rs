//! The Albums page and the page of one album.

use super::*;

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
                    crate::gui::discovery::Subject::Album(album.artist.clone(), album.name.clone()),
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

impl App {
    pub(in crate::gui) fn albums_page(
        &mut self,
        ui: &mut Ui,
        group: Option<&BrowseGroup>,
        actions: &mut Vec<Action>,
    ) {
        let colors = theme::colors(ui.ctx());
        let tile_context = TileContext {
            playing_album: self.playing_album(),
            playlist_actions: self.playlist_action_available(),
            favourites: &self.listening.albums,
        };
        let catalog = self.catalog.as_mut().unwrap();
        let selected = group.map(|group| {
            let selected = &mut self.account.browse.album_rows;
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
                        if let Some(error) = &self.account.library_error {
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

    pub(in crate::gui) fn album_page(&mut self, ui: &mut Ui, id: u64, actions: &mut Vec<Action>) {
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
        let chosen = picked::bar(
            ui,
            &self.account.picked,
            false,
            tile_context.playlist_actions,
        );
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
                            picked: &self.account.picked,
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
            &mut self.account.picked,
            (album.discs.len() > 1).then_some(false),
            actions,
        );
        tile_actions(catalog, tiles, actions);
    }
}
