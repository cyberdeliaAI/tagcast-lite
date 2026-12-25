//! The Up next panel and the Queue page.

use super::*;

impl App {
    pub(in crate::gui) fn queue_preview(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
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
                let title = clipped(
                    ui.painter(),
                    pos2(x, rect.center().y - 18.0),
                    &track.title,
                    strong(Size::BODY),
                    colors.accent_text,
                    width,
                );
                theme::full_text(ui, title, &track.title, strong(Size::BODY), width);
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
                        let title = clipped(
                            painter,
                            pos2(x, rect.center().y - 17.0),
                            &track.title,
                            regular(Size::BODY),
                            colors.text,
                            text_width,
                        );
                        theme::full_text(ui, title, &track.title, regular(Size::BODY), text_width);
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

    pub(in crate::gui) fn queue_page(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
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
        let chosen = picked::bar(ui, &self.account.picked, true, playlist_actions);
        events.extend(chosen.map(RowEvent::Together));
        header_row(ui, style, None, &mut self.settings.columns);
        let prefs = self.settings.columns;
        let local = &self.listening.tracks;
        ui.add_space(4.0);
        let current = self.queue.current;
        let catalog = self.catalog.as_ref();
        let several = self.account.picked.several();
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
                    let selected = self.account.picked.contains(entry.uid)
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
                RowEvent::Pick(row, how) => self.account.picked.pick(how, row, &list),
                RowEvent::Together(Together::Clear) => self.account.picked.clear(),
                RowEvent::Together(Together::Remove) => {
                    actions.push(Action::QueueRemove(self.account.picked.rows(&list)));
                }
                RowEvent::Together(choice) => {
                    if let Some(c) = catalog {
                        let rows = self.account.picked.rows(&list).into_iter();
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
        self.account.picked.settle(&list);
    }
}
