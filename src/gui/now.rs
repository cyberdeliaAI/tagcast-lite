//! The Now playing view: a large cover on a tint taken from it, the song's
//! details, and a panel with lyrics or the next songs.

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
    audio::{Phase, SCOPE},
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

/// Which tab the panel beside the song shows.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum NowTab {
    Lyrics,
    #[default]
    UpNext,
}

pub(super) enum LyricsStatus {
    Loading,
    Ready(Arc<Lyrics>),
    Failed(String),
}

/// What the view remembers between frames.
#[derive(Default)]
pub(super) struct NowState {
    pub tab: NowTab,
    /// The listener picked the tab for this song, so loading lyrics doesn't switch it.
    tab_chosen: bool,
    /// The song the lyrics and tab belong to.
    track: Option<u64>,
    /// Whether the lookup for this song was the wider one.
    wide: bool,
    pub lyrics: Option<LyricsStatus>,
    follow: bool,
    /// When the listener last scrolled the lyrics; following waits a moment after.
    scrolled: Option<Instant>,
    bars: Vec<f32>,
    samples: Vec<f32>,
    frame: Option<Instant>,
}

impl NowState {
    pub fn new() -> Self {
        Self {
            follow: true,
            ..Self::default()
        }
    }

    /// Lyrics arrived for `track`. Synced lyrics open the Lyrics tab unless
    /// the listener chose a tab.
    pub fn lyrics_ready(&mut self, track: u64, result: Result<Lyrics, Failure>) {
        if self.track != Some(track) {
            return;
        }
        self.lyrics = Some(match result {
            Ok(lyrics) => {
                if lyrics.synced() && !self.tab_chosen {
                    self.tab = NowTab::Lyrics;
                }
                LyricsStatus::Ready(Arc::new(lyrics))
            }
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

/// Signal strength in `bands` frequency bands from low to high, 0 to 1.
fn spectrum(samples: &[f32], rate: f32, bands: usize) -> Vec<f32> {
    let n = samples.len();
    if n < 256 {
        return vec![0.0; bands];
    }
    let (low, high) = (60.0_f32, 12_000.0_f32.min(rate * 0.45));
    (0..bands)
        .map(|band| {
            let frequency = low * (high / low).powf(band as f32 / (bands - 1).max(1) as f32);
            // The Goertzel algorithm: one frequency, no FFT needed.
            let coefficient = 2.0 * (std::f32::consts::TAU * frequency / rate).cos();
            let (mut s1, mut s2) = (0.0_f32, 0.0_f32);
            for (i, &sample) in samples.iter().enumerate() {
                let window = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (n - 1) as f32).cos();
                let s0 = sample * window + coefficient * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            let power = (s1 * s1 + s2 * s2 - coefficient * s1 * s2).max(0.0);
            let magnitude = power.sqrt() / n as f32 * 4.0;
            let decibels = 20.0 * magnitude.max(1e-6).log10();
            ((decibels + 60.0) / 54.0).clamp(0.0, 1.0)
        })
        .collect()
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
        let artwork = album.map_or(track.artwork, |a| a.artwork);

        // A new song starts on Up next until its lyrics say otherwise.
        if self.now.track != Some(track.id) {
            self.now.track = Some(track.id);
            self.now.tab = NowTab::UpNext;
            self.now.tab_chosen = false;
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

        self.now_header(ui, actions);
        let full = ui.available_rect_before_wrap();
        // Cover, details and panel side by side once the details keep 320 points.
        let wide = full.width() >= 880.0;
        let panel_width = 340.0;
        let cover_size = if wide {
            ((full.width() - panel_width - 72.0) * 0.48)
                .clamp(160.0, 380.0)
                .min(full.height() - 40.0)
        } else {
            (full.height() * 0.45)
                .min(full.width() * 0.4)
                .clamp(140.0, 300.0)
        };
        let snapshot = self.player.output.snapshot();
        let playing =
            matches!(snapshot.phase, Phase::Playing | Phase::Buffering) && !snapshot.paused;

        // The cover, the details and, on a wide window, the panel side by side.
        let top = if wide {
            full.center().y - cover_size / 2.0
        } else {
            full.top() + 8.0
        };
        let cover = Rect::from_min_size(pos2(full.left(), top), Vec2::splat(cover_size));
        let size = ArtSize::album_detail(ui.ctx().pixels_per_point()).max(ArtSize::Grid);
        let texture = self
            .catalog
            .as_ref()
            .and_then(|c| self.art.get(artwork, size, &c.library))
            .map(|image| image.0);
        for (spread, alpha) in [(18.0, 30), (10.0, 40), (4.0, 50)] {
            ui.painter().rect_filled(
                cover.translate(vec2(0.0, 8.0)).expand(spread),
                CornerRadius::same(18),
                Color32::from_black_alpha(alpha),
            );
        }
        theme::cover(ui.painter(), cover, texture, 12, &track.album);

        let details_left = cover.right() + 36.0;
        let details_right = if wide {
            full.right() - panel_width - 36.0
        } else {
            full.right()
        };
        let details = Rect::from_min_max(
            pos2(details_left, cover.top()),
            pos2(details_right.max(details_left + 120.0), cover.bottom()),
        );
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(details)
                .layout(Layout::top_down(Align::Min)),
        );
        self.now_details(&mut child, &track, &album_name, playing, &snapshot, actions);

        let panel = if wide {
            let height = cover_size.max(400.0).min(full.height());
            let top = (cover.center().y - height / 2.0).max(full.top());
            Rect::from_min_size(
                pos2(full.right() - panel_width, top),
                vec2(panel_width, height.min(full.bottom() - top)),
            )
        } else {
            Rect::from_min_max(pos2(full.left(), cover.bottom() + 24.0), full.max)
        };
        if panel.height() > 120.0 {
            let mut child = ui.new_child(UiBuilder::new().max_rect(panel));
            self.now_panel(&mut child, panel, &snapshot, actions);
        }
        ui.allocate_rect(full, Sense::hover());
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

    #[allow(clippy::too_many_arguments)]
    fn now_details(
        &mut self,
        ui: &mut Ui,
        track: &Track,
        album_name: &str,
        playing: bool,
        snapshot: &tagcast_player::audio::Snapshot,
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
        let visualiser = self.settings.visualiser;
        // Room for the visualiser and buttons below the text.
        let block = 26.0 + 120.0 + 70.0 + if visualiser { 60.0 } else { 0.0 } + 90.0;
        ui.add_space(((ui.available_height() - block) / 2.0).max(0.0));
        let position = self.queue.current.map_or(0, |c| c + 1);
        let eyebrow = format!("NOW PLAYING · TRACK {position} OF {}", self.queue.len());
        ui.label(
            RichText::new(eyebrow)
                .font(strong(Size::MICRO))
                .color(colors.accent_text),
        );
        ui.add_space(6.0);
        let width = ui.available_width();
        let title = theme::lines(
            ui.painter(),
            &track.title,
            strong(Size::HERO),
            colors.text,
            width,
            2,
        );
        let (slot, response) = ui.allocate_exact_size(title.size(), Sense::hover());
        if title.elided {
            response.on_hover_text(&track.title);
        }
        ui.painter().galley(slot.min, title, colors.text);
        ui.add_space(6.0);
        let artist = catalog::artist_label(&track.artist);
        let link = ui.add(
            egui::Label::new(
                RichText::new(artist)
                    .font(strong(Size::HEADING))
                    .color(colors.accent_text),
            )
            .truncate()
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
        let line = if year > 0 {
            format!("{album_name} · {year}")
        } else {
            album_name.to_owned()
        };
        let link = ui.add(
            egui::Label::new(
                RichText::new(line)
                    .font(regular(Size::LEAD))
                    .color(colors.muted),
            )
            .truncate()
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
        ui.horizontal(|ui| {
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
        if visualiser {
            ui.add_space(16.0);
            self.now_bars(ui, playing);
        }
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

    /// About 20 bars that follow the sound. Only runs while shown.
    fn now_bars(&mut self, ui: &mut Ui, playing: bool) {
        const BARS: usize = 20;
        let colors = theme::colors(ui.ctx());
        let (rect, _) = ui.allocate_exact_size(vec2(BARS as f32 * 14.0, 44.0), Sense::hover());
        let now = Instant::now();
        let step = self
            .now
            .frame
            .map_or(0.0, |last| now.duration_since(last).as_secs_f32().min(0.1));
        self.now.frame = Some(now);
        self.now.bars.resize(BARS, 0.0);
        let levels = if playing {
            self.player.output.scope(&mut self.now.samples);
            let samples = &self.now.samples[self.now.samples.len().saturating_sub(SCOPE)..];
            spectrum(samples, self.player.output.rate as f32, BARS)
        } else {
            vec![0.0; BARS]
        };
        for (bar, level) in self.now.bars.iter_mut().zip(levels) {
            // Rise at once, fall back slowly.
            *bar = level.max(*bar - step * 1.6);
        }
        for (index, level) in self.now.bars.iter().enumerate() {
            let height = 4.0 + level * (rect.height() - 4.0);
            let x = rect.left() + index as f32 * 14.0;
            let bar = Rect::from_min_max(
                pos2(x, rect.bottom() - height),
                pos2(x + 9.0, rect.bottom()),
            );
            ui.painter().rect_filled(
                bar,
                CornerRadius::same(2),
                colors.accent_text.gamma_multiply(0.85),
            );
        }
        if playing || self.now.bars.iter().any(|bar| *bar > 0.0) {
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }
    }

    fn now_panel(
        &mut self,
        ui: &mut Ui,
        panel: Rect,
        snapshot: &tagcast_player::audio::Snapshot,
        actions: &mut Vec<Action>,
    ) {
        let colors = theme::colors(ui.ctx());
        ui.painter().rect(
            panel,
            CornerRadius::same(16),
            colors.bar.gamma_multiply(0.75),
            Stroke::new(1.0, colors.line),
            egui::StrokeKind::Inside,
        );
        let inner = panel.shrink(18.0);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(inner));
        let ui = &mut ui;
        let synced =
            matches!(&self.now.lyrics, Some(LyricsStatus::Ready(lyrics)) if lyrics.synced());
        ui.horizontal(|ui| {
            let mut tab = self.now.tab;
            if theme::segmented(
                ui,
                "now-tab",
                &mut tab,
                &[(NowTab::Lyrics, "Lyrics"), (NowTab::UpNext, "Up next")],
            ) {
                self.now.tab = tab;
                self.now.tab_chosen = true;
            }
            if self.now.tab == NowTab::Lyrics && synced {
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
        match self.now.tab {
            NowTab::Lyrics => self.now_lyrics(ui, snapshot, actions),
            NowTab::UpNext => self.now_up_next(ui, actions),
        }
    }

    fn now_lyrics(
        &mut self,
        ui: &mut Ui,
        snapshot: &tagcast_player::audio::Snapshot,
        actions: &mut Vec<Action>,
    ) {
        let colors = theme::colors(ui.ctx());
        let footer = 26.0;
        let body = Rect::from_min_max(
            ui.cursor().min,
            pos2(ui.max_rect().right(), ui.max_rect().bottom() - footer),
        );
        let mut area = ui.new_child(UiBuilder::new().max_rect(body));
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
        if !self.settings.lyrics {
            message(
                &mut area,
                None,
                "Lyrics are off",
                "Lyrics come from LRCLIB (lrclib.net), an outside service. Tagcast Lite \
                 sends it the title, artist, album and length of the song playing.",
            );
            area.add_space(12.0);
            area.vertical_centered(|ui| {
                if theme::pill(ui, None, "Turn on lyrics", true).clicked() {
                    actions.push(Action::SetLyrics(true));
                }
            });
            return;
        }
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

    fn now_up_next(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let colors = theme::colors(ui.ctx());
        let start = self
            .queue
            .current
            .map_or(0, |c| c + 1)
            .min(self.queue.len());
        let upcoming = &self.queue.items[start..];
        if upcoming.is_empty() {
            ui.label(
                RichText::new("Nothing after this song.")
                    .font(regular(Size::SMALL))
                    .color(colors.muted),
            );
        }
        let catalog = self.catalog.as_ref();
        for (offset, entry) in upcoming.iter().take(3).enumerate() {
            let track = &entry.track;
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::ListItem,
                    true,
                    format!("{}, {}", track.title, track.artist),
                )
            });
            if response.hovered() {
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(8),
                    colors.surface.gamma_multiply(0.6),
                );
            }
            let cover = Rect::from_min_size(
                pos2(rect.left() + 6.0, rect.center().y - 19.0),
                Vec2::splat(38.0),
            );
            let texture = catalog.and_then(|c| {
                let artwork = c.album_of(track).map_or(track.artwork, |a| a.artwork);
                self.art
                    .get(artwork, ArtSize::Small, &c.library)
                    .map(|image| image.0)
            });
            theme::cover(ui.painter(), cover, texture, 5, &track.album);
            let x = cover.right() + 10.0;
            let width = rect.right() - x - 52.0;
            clipped(
                ui.painter(),
                pos2(x, rect.center().y - 17.0),
                &track.title,
                regular(Size::BODY),
                colors.text,
                width,
            );
            clipped(
                ui.painter(),
                pos2(x, rect.center().y + 2.0),
                catalog::artist_label(&track.artist),
                regular(Size::SMALL),
                colors.muted,
                width,
            );
            if track.seconds > 0.0 {
                ui.painter().text(
                    pos2(rect.right() - 8.0, rect.center().y),
                    Align2::RIGHT_CENTER,
                    format_time(track.seconds),
                    regular(Size::SMALL),
                    colors.muted,
                );
            }
            if response
                .on_hover_text("Double-click to play")
                .double_clicked()
            {
                actions.push(Action::QueueJump(start + offset));
            }
        }
        if upcoming.len() > 3 {
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "+ {} more",
                    catalog::count(upcoming.len() - 3, "song", "songs")
                ))
                .font(regular(Size::SMALL))
                .color(colors.muted),
            );
        }
        ui.add_space(14.0);
        if theme::pill(ui, Some(Icon::Queue), "Open full queue", false)
            .on_hover_text("Close Now playing and show the Up next panel")
            .clicked()
        {
            actions.push(Action::OpenUpNext);
        }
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

    #[test]
    fn the_spectrum_finds_a_tone_in_its_band() {
        let rate = 48_000.0;
        let tone: Vec<f32> = (0..SCOPE)
            .map(|i| (std::f32::consts::TAU * 1_000.0 * i as f32 / rate).sin() * 0.5)
            .collect();
        let bands = spectrum(&tone, rate, 20);
        let loudest = bands
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        // 1 kHz sits about halfway up a 60 Hz to 12 kHz log scale.
        assert!((8..=11).contains(&loudest), "{bands:?}");
        assert!(
            spectrum(&vec![0.0; SCOPE], rate, 20)
                .iter()
                .all(|b| *b == 0.0)
        );
    }
}
