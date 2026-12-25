//! The now-playing bar, and what it says when playback stops.

use super::*;

pub(in crate::gui) fn playback_interruption(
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

pub(in crate::gui) fn recovery_details(
    snapshot: &tagcast_player::audio::Snapshot,
    error: &Failure,
) -> String {
    match &snapshot.recovery_cause {
        Some(cause) => format!("Automatic recovery after {cause}. Playback then stopped.\n{error}"),
        None => error.to_string(),
    }
}

pub(in crate::gui) fn recovery_options(ui: &mut Ui, key: u64, actions: &mut Vec<Action>) {
    for (label, from_start) in [("Try again", false), ("From the beginning", true)] {
        if ui.button(label).clicked() {
            actions.push(Action::RetryPlayback { key, from_start });
            ui.close_kind(egui::UiKind::Menu);
        }
    }
    ui.separator();
    if ui
        .button("Copy playback details")
        .on_hover_text("For a report about the problem. They name no song or account.")
        .clicked()
    {
        actions.push(Action::CopyPlaybackDetails);
        ui.close_kind(egui::UiKind::Menu);
    }
}

/// What helps to look into a playback problem, without the song or the account.
pub(in crate::gui) fn playback_details(
    snapshot: &tagcast_player::audio::Snapshot,
    track: Option<&Track>,
) -> String {
    let mut lines = vec![format!(
        "{APP_NAME} {} on {} {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    )];
    lines.push(match &snapshot.phase {
        Phase::Failed(error) => format!("Problem: {error}"),
        phase => format!("Playback: {phase:?}"),
    });
    let stream = match snapshot.route {
        Some(Route::Direct(quality)) => format!("direct, {}", quality.value()),
        Some(Route::Hls(quality)) => format!("segmented, {}", quality.value()),
        None => "none".to_owned(),
    };
    lines.push(format!("Stream: {stream}"));
    if let Some(mime) = track.map(|track| track.mime.as_str())
        && !mime.is_empty()
    {
        let rate = snapshot
            .source_rate
            .map_or(String::new(), |rate| format!(", {} kHz", khz(rate)));
        lines.push(format!("File: {mime}{rate}"));
    }
    let length = snapshot.duration.map_or(String::new(), |length| {
        format!(" of {}", format_time(length))
    });
    lines.push(format!(
        "Position: {}{length}",
        format_time(snapshot.position)
    ));
    lines.push(match &snapshot.recovery_cause {
        Some(cause) => format!(
            "Automatic attempts: {}, last one after: {cause}",
            snapshot.recoveries
        ),
        None => "Automatic attempts: none".to_owned(),
    });
    lines.join("\n")
}

/// The short name of a file type, like "FLAC" for "audio/flac".
pub(in crate::gui) fn format_name(mime: &str) -> String {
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
pub(super) fn format_names<'a>(types: impl IntoIterator<Item = &'a str>) -> Vec<String> {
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
pub(in crate::gui) fn play_button(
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

impl App {
    pub(in crate::gui) fn playback_recovery(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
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

    pub(in crate::gui) fn now_playing(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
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
                let open = self.account.now_open;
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
                theme::full_text(ui, title, &track.title, strong(Size::LEAD), width);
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
                    theme::full_text(ui, sub, &line, regular(Size::SMALL), width);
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
                    let album = clipped(
                        ui.painter(),
                        pos2(x, cover.top() + 44.0),
                        &track.album,
                        regular(Size::SMALL),
                        colors.faint,
                        width,
                    );
                    theme::full_text(ui, album, &track.album, regular(Size::SMALL), width);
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
        let on_queue = self.account.page == Page::Queue || self.settings.queue_panel;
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
            actions.push(if self.account.page == Page::Queue {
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
                        for quality in crate::gui::QUALITIES {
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

    /// The position bar with the elapsed and total time either side of it.
    /// Releasing it after a drag or click asks to seek there.
    pub(in crate::gui) fn seek_bar(
        &self,
        ui: &mut Ui,
        id: Id,
        bar: Rect,
        snapshot: &tagcast_player::audio::Snapshot,
        entry: Option<&crate::gui::queue::Entry>,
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

#[cfg(test)]
mod tests {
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

    #[test]
    fn copied_playback_details_name_the_problem_but_not_the_song() {
        let mut snapshot = tagcast_player::audio::Output::new(48_000).snapshot();
        snapshot.phase = Phase::Failed(Failure::Network);
        snapshot.route = Some(Route::Direct(Quality::Original));
        snapshot.position = 83.0;
        snapshot.duration = Some(296.0);
        snapshot.source_rate = Some(44_100);
        snapshot.recoveries = 3;
        snapshot.recovery_cause = Some(Failure::Http(503));
        let track: Track = serde_json::from_value(serde_json::json!({
            "id": 987_654, "title": "Private title", "artist": "Private artist",
            "album": "Private album", "album_id": 1, "disc": 1, "number": 1,
            "seconds": 296.0, "path": "/128/secret/file", "mime": "audio/flac"
        }))
        .unwrap();
        let details = playback_details(&snapshot, Some(&track));
        let (_, rest) = details.split_once('\n').unwrap();
        assert_eq!(
            rest,
            "Problem: The iBroadcast connection was interrupted\n\
             Stream: direct, orig\n\
             File: audio/flac, 44.1 kHz\n\
             Position: 1:23 of 4:56\n\
             Automatic attempts: 3, last one after: iBroadcast returned HTTP 503"
        );
        for private in ["Private", "secret", "987654"] {
            assert!(!details.contains(private));
        }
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
