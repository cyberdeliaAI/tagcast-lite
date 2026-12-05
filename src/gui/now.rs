//! Track details, lyrics and the current play queue.

use std::{
    sync::{Arc, mpsc::Sender},
    thread,
    time::{Duration, Instant},
};

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, Layout, Rect, RichText, Sense, Stroke,
    Ui, UiBuilder, Vec2, pos2, vec2,
};
use tagcast_player::{
    CancellationToken, Failure,
    account::{Http, Track},
    audio::Snapshot,
    lyrics::{self, Line, Lyrics, Query},
    transport::{Quality, Route},
};

use super::{
    Action, App, Message, Page,
    artwork::ArtSize,
    catalog::{self, ArtistRole, format_time},
    quality_label,
    theme::{self, Colors, Icon, Size, clipped, paint_icon, regular, strong},
};

const NOW_QUEUE_ROW: f32 = 50.0;

pub(super) enum LyricsStatus {
    Loading,
    Ready(Arc<Lyrics>),
    Failed(String),
}

/// What the view remembers between frames.
#[derive(Default)]
pub(super) struct NowState {
    pub queue_scroll: super::queue_scroll::QueueScroll,
    track: Option<u64>,
    /// Whether the lookup for this song was the wider one.
    wide: bool,
    pub lyrics: Option<LyricsStatus>,
    follow: bool,
    /// When the listener last scrolled the lyrics; following waits a moment after.
    scrolled: Option<Instant>,
}

impl NowState {
    pub fn new() -> Self {
        Self {
            follow: true,
            ..Self::default()
        }
    }

    /// Discard lyrics that arrive after the queue moves to a different song.
    pub fn lyrics_ready(&mut self, track: u64, result: Result<Lyrics, Failure>) {
        if self.track != Some(track) {
            return;
        }
        self.lyrics = Some(match result {
            Ok(lyrics) => LyricsStatus::Ready(Arc::new(lyrics)),
            Err(failure) => LyricsStatus::Failed(failure.to_string()),
        });
    }
}

/// What LRCLIB is asked about a song.
fn query_for(track: &Track, album: &str) -> Query {
    Query {
        title: track.title.clone(),
        artist: catalog::artist_label(&track.artist).to_owned(),
        album: album.to_owned(),
        seconds: track.seconds,
    }
}

/// Looks lyrics up in the background, from the local copy when there is one.
fn look_up(
    send: Sender<(u64, Message)>,
    generation: u64,
    track: u64,
    query: Query,
    ctx: egui::Context,
) {
    thread::Builder::new()
        .name("lyrics".into())
        .spawn(move || {
            let result = match lyrics::cached(&query) {
                Some(lyrics) => Ok(lyrics),
                None => Http::new().and_then(|http| {
                    let found = lyrics::fetch(&http, &CancellationToken::new(), &query)?;
                    lyrics::store(&query, &found);
                    Ok(found)
                }),
            };
            let _ = send.send((generation, Message::Lyrics { track, result }));
            ctx.request_repaint();
        })
        .ok();
}

/// A flat background colour from the cover, kept dark (or light) enough that
/// all text on it keeps at least 4.5:1 contrast.
pub(super) fn tint(cover: Option<Color32>, colors: Colors) -> Color32 {
    let Some(cover) = cover else {
        return colors.bg;
    };
    let mut share = 0.45;
    loop {
        let candidate = colors.bg.lerp_to_gamma(cover, share);
        let readable = [colors.text, colors.muted, colors.accent_text]
            .into_iter()
            .all(|ink| theme::contrast(ink, candidate) >= 4.5);
        if readable || share <= 0.02 {
            return if readable { candidate } else { colors.bg };
        }
        share -= 0.04;
    }
}

impl App {
    pub(super) fn now_tint(&self) -> Color32 {
        let colors = theme::colors(&self.ctx);
        let cover = self.queue.current_entry().and_then(|entry| {
            let catalog = self.catalog.as_ref()?;
            let artwork = catalog
                .album_of(&entry.track)
                .map_or(entry.track.artwork, |album| album.artwork);
            self.art.tint(artwork)
        });
        tint(cover, colors)
    }

    pub(super) fn now_view(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let colors = theme::colors(ui.ctx());
        let Some(entry) = self.queue.current_entry().cloned() else {
            self.now_header(ui, actions);
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new("Nothing is playing")
                        .font(regular(Size::LEAD))
                        .color(colors.muted),
                );
            });
            return;
        };
        let track = entry.track.clone();
        let album = self.catalog.as_ref().and_then(|c| c.album_of(&track));
        let album_name = album.map_or(track.album.clone(), |a| a.name.clone());

        if self.now.track != Some(track.id) {
            self.now.track = Some(track.id);
            self.now.wide = false;
            self.now.lyrics = None;
            self.now.scrolled = None;
        }
        if self.settings.lyrics && self.now.lyrics.is_none() {
            self.now.lyrics = Some(LyricsStatus::Loading);
            let query = query_for(&track, &album_name);
            look_up(
                self.send.clone(),
                self.generation,
                track.id,
                query,
                ui.ctx().clone(),
            );
        }

        let snapshot = self.player.output.snapshot();
        self.now_header(ui, actions);
        let viewport = ui.available_rect_before_wrap();
        egui::ScrollArea::vertical()
            .id_salt("now-page")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let width = ui.available_width();
                // Reserve enough height for the lyrics controls and the source credit.
                let lyrics_height = (viewport.height() * 0.46).clamp(230.0, 320.0);
                let cover_limit = (viewport.height() * 0.43).clamp(110.0, 240.0);
                if width >= 660.0 {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 20.0;
                        let song_width = (width - 20.0) * 0.52;
                        ui.allocate_ui_with_layout(
                            vec2(song_width, 0.0),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_width(song_width);
                                self.now_song(
                                    ui,
                                    &track,
                                    &album_name,
                                    &snapshot,
                                    cover_limit,
                                    actions,
                                );
                            },
                        );
                        self.now_panel(
                            ui,
                            vec2(width - song_width - 20.0, lyrics_height),
                            &snapshot,
                            actions,
                        );
                    });
                } else {
                    self.now_song(ui, &track, &album_name, &snapshot, cover_limit, actions);
                    ui.add_space(12.0);
                    self.now_panel(ui, vec2(width, lyrics_height), &snapshot, actions);
                }
                ui.add_space(16.0);
                let height =
                    (viewport.height() - (ui.cursor().top() - ui.min_rect().top())).max(200.0);
                ui.allocate_ui_with_layout(
                    vec2(width, height),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(width);
                        self.now_queue(ui, actions);
                    },
                );
            });
    }

    fn now_song(
        &mut self,
        ui: &mut Ui,
        track: &Track,
        album_name: &str,
        snapshot: &Snapshot,
        cover_limit: f32,
        actions: &mut Vec<Action>,
    ) {
        let colors = theme::colors(ui.ctx());
        ui.label(
            RichText::new("NOW PLAYING")
                .font(strong(Size::MICRO))
                .color(colors.accent_text),
        );
        ui.add(
            egui::Label::new(
                RichText::new(&track.title)
                    .font(strong(Size::TITLE))
                    .color(colors.text),
            )
            .wrap(),
        );
        ui.add_space(10.0);
        ui.horizontal_top(|ui| {
            let width = ui.available_width();
            ui.spacing_mut().item_spacing.x = 16.0;
            let side = (width * 0.41).clamp(78.0, cover_limit);
            let (cover, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
            let texture = self.catalog.as_ref().and_then(|catalog| {
                let artwork = catalog
                    .album_of(track)
                    .map_or(track.artwork, |album| album.artwork);
                let size = ArtSize::album_detail(ui.ctx().pixels_per_point()).max(ArtSize::Grid);
                self.art
                    .get(artwork, size, &catalog.library)
                    .map(|image| image.0)
            });
            theme::cover(ui.painter(), cover, texture, 8, album_name);
            let text_width = (width - side - 16.0).max(1.0);
            ui.allocate_ui_with_layout(vec2(text_width, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(text_width);
                self.now_details(ui, track, album_name, snapshot, actions);
            });
        });
    }

    fn now_header(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let colors = theme::colors(ui.ctx());
        ui.horizontal(|ui| {
            if theme::pill(ui, Some(Icon::ChevronDown), "Back to library", false)
                .on_hover_text(if cfg!(target_os = "macos") {
                    "Back to library (Esc or ⌘L)"
                } else {
                    "Back to library (Esc or Ctrl+L)"
                })
                .clicked()
            {
                actions.push(Action::ToggleNowPlaying);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let fullscreen = ui.ctx().input(|i| i.viewport().fullscreen == Some(true));
                let tip = if fullscreen {
                    "Leave full screen"
                } else {
                    "Full screen"
                };
                if theme::icon_button(ui, Icon::Fullscreen, 30.0, colors.muted, tip).clicked() {
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fullscreen));
                }
                ui.label(
                    RichText::new("Esc to close")
                        .font(regular(Size::SMALL))
                        .color(colors.muted),
                );
            });
        });
        ui.add_space(12.0);
    }

    fn now_details(
        &mut self,
        ui: &mut Ui,
        track: &Track,
        album_name: &str,
        snapshot: &Snapshot,
        actions: &mut Vec<Action>,
    ) {
        let colors = theme::colors(ui.ctx());
        let catalog = self.catalog.as_ref();
        let album = catalog.and_then(|c| c.album_of(track));
        let album_id = album.map(|a| a.id);
        let year = album.map_or(track.year, |a| a.year);
        let artist_key = catalog
            .and_then(|c| c.artist_by_name(&track.artist, ArtistRole::Track))
            .map(|a| a.key.clone());
        let remote = catalog.is_some_and(|c| c.library.favourite_tracks.contains(&track.id));
        let artist = catalog::artist_label(&track.artist);
        let link = ui.add(
            egui::Label::new(
                RichText::new(artist)
                    .font(strong(Size::HEADING))
                    .color(colors.accent_text),
            )
            .wrap()
            .sense(Sense::click()),
        );
        if link.hovered() {
            ui.painter().hline(
                link.rect.x_range(),
                link.rect.bottom(),
                Stroke::new(1.0, colors.accent_text),
            );
        }
        if link.on_hover_cursor(CursorIcon::PointingHand).clicked()
            && let Some(key) = &artist_key
        {
            actions.push(Action::Go(Page::Artist(ArtistRole::Track, key.clone())));
        }
        let link = ui.add(
            egui::Label::new(
                RichText::new(album_name)
                    .font(regular(Size::LEAD))
                    .color(colors.muted),
            )
            .wrap()
            .sense(Sense::click()),
        );
        if link.hovered() {
            ui.painter().hline(
                link.rect.x_range(),
                link.rect.bottom(),
                Stroke::new(1.0, colors.muted),
            );
        }
        if link.on_hover_cursor(CursorIcon::PointingHand).clicked()
            && let Some(id) = album_id
        {
            actions.push(Action::Go(Page::Album(id)));
        }
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            if year > 0 {
                theme::tag(ui, &year.to_string());
            }
            let format = super::views::format_name(&track.mime);
            if !format.is_empty() {
                theme::tag(ui, &format);
            }
            let stream = match snapshot.route {
                Some(Route::Direct(Quality::Original)) => "Stream: Original".to_owned(),
                Some(Route::Direct(q)) => format!("Stream: {}", quality_label(q)),
                Some(Route::Hls(q)) => format!("Stream: {} · HLS", quality_label(q)),
                None => String::new(),
            };
            if !stream.is_empty() {
                theme::tag(ui, &stream);
            }
        });
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            let local = self.listening.tracks.contains(&track.id);
            let (tip, color) = if remote {
                ("Favourite in iBroadcast", colors.accent_text)
            } else if local {
                (
                    "Remove from Favourites on this computer",
                    colors.accent_text,
                )
            } else {
                ("Add to Favourites on this computer", colors.text)
            };
            let star = theme::icon_button(
                ui,
                Icon::Star(remote || local),
                theme::PILL_HEIGHT,
                color,
                tip,
            );
            star.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Button, true, remote || local, "Favourite")
            });
            if star.clicked() && !remote {
                actions.push(Action::ToggleFavouriteTrack(track.id));
            }
            let more = theme::icon_button(ui, Icon::More, theme::PILL_HEIGHT, colors.text, "More");
            egui::Popup::menu(&more).show(|ui| {
                ui.set_min_width(170.0);
                if let Some(id) = album_id
                    && ui.button("Go to album").clicked()
                {
                    actions.push(Action::Go(Page::Album(id)));
                    ui.close();
                }
                if let Some(key) = &artist_key
                    && ui.button("Go to artist").clicked()
                {
                    actions.push(Action::Go(Page::Artist(ArtistRole::Track, key.clone())));
                    ui.close();
                }
                if ui.button("Show Up next").clicked() {
                    actions.push(Action::OpenUpNext);
                    ui.close();
                }
            });
        });
    }

    fn now_panel(
        &mut self,
        ui: &mut Ui,
        size: Vec2,
        snapshot: &Snapshot,
        actions: &mut Vec<Action>,
    ) {
        let colors = theme::colors(ui.ctx());
        let fill = colors.bar.gamma_multiply(0.75);
        let border = Stroke::new(1.0, colors.line);
        if !self.settings.lyrics {
            ui.allocate_ui_with_layout(vec2(size.x, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(size.x);
                egui::Frame::new()
                    .fill(fill)
                    .stroke(border)
                    .corner_radius(16)
                    .inner_margin(14)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("LYRICS")
                                    .font(strong(Size::MICRO))
                                    .color(colors.muted),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if theme::pill(ui, None, "Turn on lyrics", true).clicked() {
                                    actions.push(Action::SetLyrics(true));
                                }
                            });
                        });
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(
                                "Lyrics come from LRCLIB. The lookup sends the song’s title, artist, album and length.",
                            )
                            .font(regular(Size::SMALL))
                            .color(colors.muted),
                        );
                    });
            });
            return;
        }
        let (panel, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect(
            panel,
            CornerRadius::same(16),
            fill,
            border,
            egui::StrokeKind::Inside,
        );
        let inner = panel.shrink(18.0);
        let mut ui = ui.new_child(
            UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::top_down(Align::Min)),
        );
        let ui = &mut ui;
        let synced =
            matches!(&self.now.lyrics, Some(LyricsStatus::Ready(lyrics)) if lyrics.synced());
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("LYRICS")
                    .font(strong(Size::MICRO))
                    .color(colors.muted),
            );
            if synced {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut follow = self.now.follow;
                    if theme::toggle(ui, &mut follow, "Follow").changed() {
                        self.now.follow = follow;
                        self.now.scrolled = None;
                    }
                    ui.label(
                        RichText::new("Follow")
                            .font(regular(Size::SMALL))
                            .color(colors.muted),
                    );
                });
            }
        });
        ui.add_space(14.0);
        self.now_lyrics(ui, snapshot, actions);
    }

    fn now_lyrics(&mut self, ui: &mut Ui, snapshot: &Snapshot, actions: &mut Vec<Action>) {
        let colors = theme::colors(ui.ctx());
        let footer = 26.0;
        let body = Rect::from_min_max(
            ui.cursor().min,
            pos2(ui.max_rect().right(), ui.max_rect().bottom() - footer),
        );
        let mut area = ui.new_child(UiBuilder::new().max_rect(body));
        area.shrink_clip_rect(body);
        let message = |ui: &mut Ui, icon: Option<Icon>, title: &str, body: &str| {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                if let Some(icon) = icon {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
                    paint_icon(ui.painter(), rect, icon, colors.muted);
                    ui.add_space(6.0);
                }
                ui.label(
                    RichText::new(title)
                        .font(strong(Size::LEAD))
                        .color(colors.text),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(body)
                        .font(regular(Size::SMALL))
                        .color(colors.muted),
                );
            });
        };
        match &self.now.lyrics {
            None | Some(LyricsStatus::Loading) => {
                area.add_space(24.0);
                area.vertical_centered(|ui| {
                    ui.add(egui::Spinner::new().size(20.0).color(colors.accent_text));
                    ui.label(
                        RichText::new("Looking for lyrics…")
                            .font(regular(Size::SMALL))
                            .color(colors.muted),
                    );
                });
            }
            Some(LyricsStatus::Failed(error)) => {
                message(&mut area, None, "Lyrics could not be loaded", error);
                area.add_space(10.0);
                area.vertical_centered(|ui| {
                    if theme::pill(ui, None, "Try again", false).clicked() {
                        actions.push(Action::FindLyrics(self.now.wide));
                    }
                });
            }
            Some(LyricsStatus::Ready(lyrics)) => match lyrics.as_ref() {
                Lyrics::Synced(lines) => {
                    let lines = lines.clone();
                    self.synced_lines(&mut area, &lines, snapshot.position, actions);
                }
                Lyrics::Plain(lines) => {
                    egui::ScrollArea::vertical()
                        .id_salt("plain-lyrics")
                        .auto_shrink([false, false])
                        .show(&mut area, |ui| {
                            for line in lines {
                                ui.label(
                                    RichText::new(line)
                                        .font(regular(Size::LEAD))
                                        .color(colors.text),
                                );
                            }
                        });
                }
                Lyrics::Instrumental => message(
                    &mut area,
                    Some(Icon::Note),
                    "Instrumental",
                    "LRCLIB marks this recording as instrumental.",
                ),
                Lyrics::Missing if !self.now.wide => {
                    message(
                        &mut area,
                        None,
                        "No lyrics found",
                        "LRCLIB has no lyrics that fit this song.",
                    );
                    area.add_space(10.0);
                    area.vertical_centered(|ui| {
                        if theme::pill(ui, None, "Try a wider search", false)
                            .on_hover_text(
                                "Search without the album, edition notes and featured artists",
                            )
                            .clicked()
                        {
                            actions.push(Action::FindLyrics(true));
                        }
                    });
                }
                Lyrics::Missing => message(
                    &mut area,
                    None,
                    "No lyrics found",
                    "A wider search found nothing either.",
                ),
            },
        }
        // The source, always under the lyrics.
        let line = Rect::from_min_max(
            pos2(ui.max_rect().left(), ui.max_rect().bottom() - footer),
            ui.max_rect().max,
        );
        ui.painter()
            .hline(line.x_range(), line.top(), Stroke::new(1.0, colors.line));
        let mut footer_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(line.translate(vec2(0.0, 6.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        footer_ui.spacing_mut().item_spacing.x = 0.0;
        footer_ui.label(
            RichText::new("Lyrics from ")
                .font(regular(Size::SMALL))
                .color(colors.muted),
        );
        footer_ui.hyperlink_to(
            RichText::new("LRCLIB").font(regular(Size::SMALL)),
            "https://lrclib.net",
        );
        footer_ui.label(
            RichText::new(" · Not stored in iBroadcast")
                .font(regular(Size::SMALL))
                .color(colors.muted),
        );
    }

    /// Timed lines: the current one large and bright, past ones dim and the
    /// next ones in between. Click a line to play from there.
    fn synced_lines(
        &mut self,
        ui: &mut Ui,
        lines: &[Line],
        position: f64,
        actions: &mut Vec<Action>,
    ) {
        let colors = theme::colors(ui.ctx());
        let current = lyrics::current_line(lines, position);
        let rect = ui.max_rect();
        // Scrolling by hand pauses following for a few seconds.
        if ui.rect_contains_pointer(rect) && ui.input(|i| i.smooth_scroll_delta.y != 0.0) {
            self.now.scrolled = Some(Instant::now());
        }
        let follow = self.now.follow
            && self
                .now
                .scrolled
                .is_none_or(|at| at.elapsed() > Duration::from_secs(4));
        egui::ScrollArea::vertical()
            .id_salt("synced-lyrics")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(rect.height() * 0.3);
                for (index, line) in lines.iter().enumerate() {
                    let (font, color) = match current {
                        Some(at) if at == index => (strong(Size::HEADING), colors.text),
                        Some(at) if index < at => (regular(Size::LEAD), colors.faint),
                        _ => (regular(Size::LEAD), colors.muted),
                    };
                    let text = if line.text.is_empty() {
                        "♪"
                    } else {
                        &line.text
                    };
                    let response = ui.add(
                        egui::Label::new(RichText::new(text).font(font).color(color))
                            .wrap()
                            .sense(Sense::click()),
                    );
                    if Some(index) == current && follow {
                        response.scroll_to_me(Some(Align::Center));
                    }
                    if response
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(format!("Play from {}", format_time(line.start)))
                        .clicked()
                    {
                        actions.push(Action::Seek(line.start));
                    }
                    ui.add_space(8.0);
                }
                ui.add_space(rect.height() * 0.4);
            });
        ui.ctx().request_repaint_after(Duration::from_millis(250));
    }

    fn now_queue(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let colors = theme::colors(ui.ctx());
        let current = self.queue.current;
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("Play queue")
                    .font(strong(Size::HEADING))
                    .color(colors.text),
            );
            if let Some(row) = current {
                ui.label(
                    RichText::new(format!("Track {} of {}", row + 1, self.queue.len()))
                        .font(regular(Size::SMALL))
                        .color(colors.muted),
                );
            }
            if self.now.queue_scroll.browsing
                && theme::pill(ui, None, "Jump to current", false).clicked()
            {
                self.now.queue_scroll.resume();
            }
        });
        ui.add_space(6.0);
        let scroll = &mut self.now.queue_scroll;
        scroll.input(ui, self.queue.len(), NOW_QUEUE_ROW);
        let mut area = egui::ScrollArea::vertical()
            .id_salt("now-queue")
            .auto_shrink([false, false]);
        if let Some(offset) = scroll.follow(current, ui.available_height(), NOW_QUEUE_ROW) {
            area = area.vertical_scroll_offset(offset);
        }
        let drawn = ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            area.show_rows(ui, NOW_QUEUE_ROW, self.queue.len(), |ui, range| {
                for index in range {
                    ui.push_id(self.queue.items[index].uid, |ui| {
                        self.now_queue_row(ui, index, actions)
                    });
                }
            })
        });
        self.now.queue_scroll.offset = drawn.inner.state.clamped_offset().y;
    }

    fn now_queue_row(&mut self, ui: &mut Ui, index: usize, actions: &mut Vec<Action>) {
        let colors = theme::colors(ui.ctx());
        let catalog = self.catalog.as_ref();
        let entry = &self.queue.items[index];
        let track = &entry.track;
        let active = self.queue.current == Some(index);
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), NOW_QUEUE_ROW), Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::Role::ListItem,
                true,
                active,
                format!("{}. {} · {}", index + 1, track.title, track.artist),
            )
        });
        let painter = ui.painter();
        if active || response.hovered() {
            painter.rect_filled(
                rect.shrink2(vec2(0.0, 1.0)),
                6,
                if active {
                    colors.surface_hi
                } else {
                    colors.surface
                },
            );
        }
        let marker = pos2(rect.left() + 15.0, rect.center().y);
        if active {
            paint_icon(
                painter,
                Rect::from_center_size(marker, Vec2::splat(18.0)),
                Icon::BarsStill,
                colors.accent_text,
            );
        } else {
            painter.text(
                marker,
                Align2::CENTER_CENTER,
                (index + 1).to_string(),
                regular(Size::MICRO),
                colors.muted,
            );
        }
        let cover =
            Rect::from_center_size(pos2(rect.left() + 54.0, rect.center().y), Vec2::splat(38.0));
        let album = catalog.and_then(|c| c.album_of(track));
        let texture = catalog
            .and_then(|c| {
                self.art.get(
                    album.map_or(track.artwork, |a| a.artwork),
                    ArtSize::Small,
                    &c.library,
                )
            })
            .map(|t| t.0);
        theme::cover(painter, cover, texture, 4, &track.album);
        let x = cover.right() + 10.0;
        let width = (rect.right() - x - 90.0).max(1.0);
        clipped(
            painter,
            pos2(x, rect.center().y - 17.0),
            &track.title,
            strong(Size::BODY),
            if active {
                colors.accent_text
            } else {
                colors.text
            },
            width,
        );
        let artist = catalog::artist_label(&track.artist);
        let album = album.map_or(track.album.as_str(), |a| a.name.as_str());
        let detail = if album.is_empty() {
            artist.to_owned()
        } else {
            format!("{artist} · {album}")
        };
        clipped(
            painter,
            pos2(x, rect.center().y + 2.0),
            &detail,
            regular(Size::SMALL),
            colors.muted,
            width,
        );
        if track.seconds > 0.0 {
            ui.painter().text(
                pos2(rect.right() - 38.0, rect.center().y),
                Align2::RIGHT_CENTER,
                format_time(track.seconds),
                regular(Size::SMALL),
                colors.muted,
            );
        }
        theme::focus_ring_inside(ui, &response, rect, CornerRadius::same(6));
        let enter = response.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        if enter
            || response
                .on_hover_text("Double-click to play")
                .double_clicked()
        {
            actions.push(Action::QueueJump(index));
        }
        let menu_rect = Rect::from_center_size(
            pos2(rect.right() - 16.0, rect.center().y),
            Vec2::splat(28.0),
        );
        let mut controls = ui.new_child(UiBuilder::new().max_rect(menu_rect));
        let more = theme::icon_button(
            &mut controls,
            Icon::More,
            28.0,
            colors.muted,
            &format!("Actions for track {}: {}", index + 1, track.title),
        );
        egui::Popup::menu(&more).show(|ui| {
            if ui.button("Play now").clicked() {
                actions.push(Action::QueueJump(index));
                ui.close();
            }
            if ui.button("Remove from queue").clicked() {
                actions.push(Action::QueueRemove(index));
                ui.close();
            }
        });
    }

    /// Asks LRCLIB again for the playing song, the wider way when `wide`.
    pub(super) fn find_lyrics(&mut self, wide: bool) {
        let Some(entry) = self.queue.current_entry().cloned() else {
            return;
        };
        let album = self
            .catalog
            .as_ref()
            .and_then(|c| c.album_of(&entry.track))
            .map_or(entry.track.album.clone(), |a| a.name.clone());
        let mut query = query_for(&entry.track, &album);
        if wide {
            query = query.wider();
        }
        self.now.track = Some(entry.track.id);
        self.now.wide = wide;
        self.now.lyrics = Some(LyricsStatus::Loading);
        look_up(
            self.send.clone(),
            self.generation,
            entry.track.id,
            query,
            self.ctx.clone(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tint_keeps_text_readable() {
        for palette in super::super::appearance::presets() {
            for dark in [false, true] {
                let colors = palette.colors(dark);
                for cover in [
                    Color32::from_rgb(60, 130, 210),
                    Color32::WHITE,
                    Color32::from_rgb(250, 220, 40),
                    Color32::BLACK,
                ] {
                    let background = tint(Some(cover), colors);
                    if background == colors.bg {
                        continue;
                    }
                    for ink in [colors.text, colors.muted, colors.accent_text] {
                        assert!(
                            theme::contrast(ink, background) >= 4.5,
                            "{cover:?} dark: {dark}"
                        );
                    }
                }
                assert_eq!(tint(None, colors), colors.bg);
            }
        }
    }
}
