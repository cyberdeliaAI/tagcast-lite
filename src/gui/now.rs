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
    transport::Route,
};

use super::{
    Action, App, Message, Page,
    artwork::ArtSize,
    catalog::{self, ArtistRole, format_time},
    playlist_edit::{ADD_TO_PLAYLIST, Selection},
    quality_label,
    theme::{self, Colors, Icon, Size, clipped, paint_icon, regular, strong},
};

const NOW_QUEUE_ROW: f32 = 50.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SleepChoice {
    Off,
    Minutes(u8),
    Album,
}

impl SleepChoice {
    fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Minutes(15) => "15 minutes",
            Self::Minutes(30) => "30 minutes",
            Self::Minutes(_) => "60 minutes",
            Self::Album => "After this album",
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) enum SleepTimer {
    #[default]
    Off,
    Timed {
        minutes: u8,
        at: Instant,
    },
    Album(u64),
}

impl SleepTimer {
    fn choice(self) -> SleepChoice {
        match self {
            Self::Off => SleepChoice::Off,
            Self::Timed { minutes, .. } => SleepChoice::Minutes(minutes),
            Self::Album(_) => SleepChoice::Album,
        }
    }
}

pub(super) enum LyricsStatus {
    Loading,
    Ready(Arc<Lyrics>),
    Failed(String),
}

#[derive(Clone, Copy)]
enum LyricsScale {
    Panel,
    Fullscreen,
}

impl LyricsScale {
    fn sizes(self) -> (f32, f32, f32) {
        match self {
            Self::Panel => (18.0, 24.0, 10.0),
            Self::Fullscreen => (Size::DISPLAY, Size::HERO, 16.0),
        }
    }
}

struct LyricsFocus {
    already_fullscreen: bool,
    entered_fullscreen: bool,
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
    focus: Option<LyricsFocus>,
    /// When the listener last scrolled the lyrics; following waits a moment after.
    scrolled: Option<Instant>,
    /// Where the lyrics were scrolled to in the previous frame.
    lyrics_offset: f32,
}

impl NowState {
    pub fn new() -> Self {
        Self {
            follow: true,
            ..Self::default()
        }
    }

    pub fn lyrics_focused(&self) -> bool {
        self.focus.is_some()
    }

    /// Whether the window fills the screen only for the lyrics.
    pub fn lyrics_fullscreen(&self) -> bool {
        self.focus
            .as_ref()
            .is_some_and(|focus| !focus.already_fullscreen)
    }

    pub fn open_lyrics_focus(&mut self, ctx: &egui::Context) {
        let fullscreen = ctx.input(|input| input.viewport().fullscreen == Some(true));
        self.focus = Some(LyricsFocus {
            already_fullscreen: fullscreen,
            entered_fullscreen: fullscreen,
        });
        self.scrolled = None;
        if !fullscreen {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
        }
    }

    pub fn close_lyrics_focus(&mut self, ctx: &egui::Context) {
        if let Some(focus) = self.focus.take() {
            if !focus.already_fullscreen {
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            }
            self.scrolled = None;
        }
    }

    /// The OS can leave fullscreen independently of the controls in this view.
    pub fn observe_fullscreen(&mut self, fullscreen: Option<bool>) -> bool {
        let (Some(focus), Some(fullscreen)) = (&mut self.focus, fullscreen) else {
            return false;
        };
        if fullscreen {
            focus.entered_fullscreen = true;
        } else if focus.entered_fullscreen {
            self.focus = None;
            self.scrolled = None;
            return true;
        }
        false
    }

    /// Discard lyrics that arrive after the queue moves to a different song.
    pub fn lyrics_ready(&mut self, track: u64, result: Result<Lyrics, Failure>) {
        if self.track != Some(track) {
            return;
        }
        self.lyrics = Some(match result {
            Ok(lyrics) => LyricsStatus::Ready(Arc::new(lyrics)),
            Err(failure) => LyricsStatus::Failed(lyrics_failure(&failure)),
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

/// The height of the lyrics panel in Now playing, from the height of the page.
/// Its controls and source credit take about 100 points; the rest shows lines.
fn lyrics_height(page: f32) -> f32 {
    (page * 0.58).clamp(240.0, 560.0)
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

fn now_metadata(year: u32, mime: &str, route: Option<Route>, accent: Color32) -> egui::Label {
    let mut parts = vec!["NOW PLAYING".to_owned()];
    if year > 0 {
        parts.push(year.to_string());
    }
    let format = super::views::format_name(mime);
    if !format.is_empty() {
        parts.push(format);
    }
    if let Some(route) = route {
        parts.push(match route {
            Route::Direct(quality) => format!("Stream: {}", quality_label(quality)),
            Route::Hls(quality) => format!("Stream: {} · HLS", quality_label(quality)),
        });
    }
    egui::Label::new(
        RichText::new(parts.join(" · "))
            .font(strong(Size::MICRO))
            .color(accent),
    )
    .wrap()
    .selectable(false)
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

    fn now_track(&mut self, ctx: &egui::Context) -> Option<(Arc<Track>, String)> {
        let track = self.queue.current_entry()?.track.clone();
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
                ctx.clone(),
            );
        }

        Some((track, album_name))
    }

    pub(super) fn now_view(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        now_header(
            ui,
            self.queue
                .current
                .map(|_| self.account.sleep_timer.choice()),
            self.account.radio.is_some(),
            actions,
        );
        let Some((track, album_name)) = self.now_track(ui.ctx()) else {
            let colors = theme::colors(ui.ctx());
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new("Nothing is playing")
                        .font(regular(Size::LEAD))
                        .color(colors.muted),
                );
            });
            return;
        };
        let snapshot = self.player.output.snapshot();
        let viewport = ui.available_rect_before_wrap();
        let lyrics_on = self.settings.lyrics;
        egui::ScrollArea::vertical()
            .id_salt("now-page")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let width = ui.available_width();
                let cover_limit = (viewport.height() * 0.36).clamp(110.0, 280.0);
                if width >= 760.0 {
                    // The song with the queue under it, and the lyrics beside
                    // both at full height. Without lyrics the queue takes their place.
                    let height = viewport.height().max(420.0);
                    let gap = 24.0;
                    let left_width = ((width - gap) * 0.5).max(340.0);
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        ui.allocate_ui_with_layout(
                            vec2(left_width, height),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_width(left_width);
                                self.now_song(
                                    ui,
                                    &track,
                                    &album_name,
                                    &snapshot,
                                    cover_limit,
                                    actions,
                                );
                                ui.add_space(18.0);
                                if lyrics_on {
                                    let used = ui.cursor().top() - ui.min_rect().top();
                                    let rest = (height - used).max(200.0);
                                    ui.allocate_ui_with_layout(
                                        vec2(left_width, rest),
                                        Layout::top_down(Align::Min),
                                        |ui| {
                                            ui.set_width(left_width);
                                            self.now_queue(ui, actions);
                                        },
                                    );
                                } else {
                                    self.now_panel(ui, vec2(left_width, 0.0), &snapshot, actions);
                                }
                            },
                        );
                        let right_width = width - left_width - gap;
                        if lyrics_on {
                            self.now_panel(ui, vec2(right_width, height), &snapshot, actions);
                        } else {
                            ui.allocate_ui_with_layout(
                                vec2(right_width, height),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_width(right_width);
                                    ui.set_min_height(height);
                                    self.now_queue(ui, actions);
                                },
                            );
                        }
                    });
                } else {
                    self.now_song(ui, &track, &album_name, &snapshot, cover_limit, actions);
                    ui.add_space(12.0);
                    // Room for several lines of lyrics besides their controls and
                    // the source credit; the queue below scrolls with the page.
                    self.now_panel(
                        ui,
                        vec2(width, lyrics_height(viewport.height())),
                        &snapshot,
                        actions,
                    );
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
                }
            });
    }

    pub(super) fn fullscreen_lyrics(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let colors = theme::colors(ui.ctx());
        let current = self.now_track(ui.ctx());
        ui.horizontal(|ui| {
            if theme::pill(ui, Some(Icon::Back), "Back to Now playing", false)
                .on_hover_text("Exit full-screen lyrics (Esc)")
                .clicked()
            {
                actions.push(Action::ToggleLyricsFocus);
            }
            if current.is_some() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let playing = self.now().1;
                    for (icon, label, action) in [
                        (Icon::Next, "Next", Action::Next),
                        if playing {
                            (Icon::Pause, "Pause", Action::TogglePlay)
                        } else {
                            (Icon::Play, "Play", Action::TogglePlay)
                        },
                        (Icon::Previous, "Previous", Action::Previous),
                    ] {
                        if theme::icon_button(ui, icon, 34.0, colors.text, label).clicked() {
                            actions.push(action);
                        }
                    }
                    self.lyrics_follow(ui);
                });
            }
        });
        ui.separator();
        let Some((track, _)) = current else {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new("Nothing is playing").color(colors.muted));
            });
            return;
        };
        ui.add_space(12.0);
        let size = vec2(ui.available_width().min(880.0), ui.available_height());
        let snapshot = self.player.output.snapshot();
        ui.vertical_centered(|ui| {
            ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
                ui.set_width(size.x);
                ui.vertical_centered(|ui| {
                    ui.add(
                        egui::Label::new(RichText::new(&track.title).font(strong(Size::TITLE)))
                            .truncate(),
                    )
                    .on_hover_text(&track.title);
                    ui.label(
                        RichText::new(catalog::artist_label(&track.artist))
                            .font(regular(Size::LEAD))
                            .color(colors.muted),
                    );
                });
                ui.add_space(12.0);
                self.now_lyrics(ui, &snapshot, LyricsScale::Fullscreen, actions);
            });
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
        // The cover, with everything about the song in one block beside it.
        ui.horizontal_top(|ui| {
            let width = ui.available_width();
            ui.spacing_mut().item_spacing.x = 18.0;
            let side = (width * 0.45).clamp(96.0, cover_limit);
            let (cover, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
            let catalog = self.catalog.as_ref();
            let album = catalog.and_then(|catalog| catalog.album_of(track));
            let artwork = album.map_or(track.artwork, |album| album.artwork);
            let year = album.map_or(track.year, |album| album.year);
            let texture = catalog.and_then(|catalog| {
                let size = ArtSize::album_detail(ui.ctx().pixels_per_point()).max(ArtSize::Grid);
                self.art
                    .get(artwork, size, &catalog.library)
                    .map(|image| image.0)
            });
            theme::cover(ui.painter(), cover, texture, 8);
            let text_width = (width - side - 18.0).max(1.0);
            ui.allocate_ui_with_layout(vec2(text_width, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(text_width);
                ui.add(now_metadata(
                    year,
                    &track.mime,
                    snapshot.route,
                    colors.accent_text,
                ));
                ui.add(
                    egui::Label::new(
                        RichText::new(&track.title)
                            .font(strong(Size::TITLE))
                            .color(colors.text),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
                self.now_details(ui, track, album_name, actions);
            });
        });
    }

    fn now_details(
        &mut self,
        ui: &mut Ui,
        track: &Track,
        album_name: &str,
        actions: &mut Vec<Action>,
    ) {
        let colors = theme::colors(ui.ctx());
        let catalog = self.catalog.as_ref();
        let album = catalog.and_then(|c| c.album_of(track));
        let album_id = album.map(|a| a.id);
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
                ui.spacing_mut().button_padding = vec2(10.0, 5.0);
                if self.playlist_action_available()
                    && catalog.is_some_and(|catalog| catalog.track_index(track.id).is_some())
                    && ui.button(ADD_TO_PLAYLIST).clicked()
                {
                    actions.push(Action::OpenPlaylistEdit(Selection::Song(track.id)));
                    ui.close();
                }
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
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("LYRICS")
                    .font(strong(Size::MICRO))
                    .color(colors.muted),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::pill(ui, None, "Expand lyrics", false)
                    .on_hover_text("Open lyrics in full screen")
                    .clicked()
                {
                    actions.push(Action::ToggleLyricsFocus);
                }
                self.lyrics_follow(ui);
            });
        });
        ui.add_space(14.0);
        self.now_lyrics(ui, snapshot, LyricsScale::Panel, actions);
    }

    /// Drawn right to left next to the lyrics or playback controls.
    fn lyrics_follow(&mut self, ui: &mut Ui) {
        if matches!(&self.now.lyrics, Some(LyricsStatus::Ready(lyrics)) if lyrics.synced()) {
            let colors = theme::colors(ui.ctx());
            if theme::toggle(ui, &mut self.now.follow, "Follow").changed() {
                self.now.scrolled = None;
            }
            ui.label(
                RichText::new("Follow")
                    .font(regular(Size::SMALL))
                    .color(colors.muted),
            );
        }
    }

    fn now_lyrics(
        &mut self,
        ui: &mut Ui,
        snapshot: &Snapshot,
        scale: LyricsScale,
        actions: &mut Vec<Action>,
    ) {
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
                    self.synced_lines(&mut area, &lines, snapshot.position, scale, actions);
                }
                Lyrics::Plain(lines) => {
                    let (size, _, gap) = scale.sizes();
                    egui::ScrollArea::vertical()
                        .id_salt(("plain-lyrics", self.now.track))
                        .auto_shrink([false, false])
                        .show(&mut area, |ui| {
                            for line in lines {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(line).font(regular(size)).color(colors.text),
                                    )
                                    .wrap(),
                                );
                                ui.add_space(gap * 0.5);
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
        scale: LyricsScale,
        actions: &mut Vec<Action>,
    ) {
        let colors = theme::colors(ui.ctx());
        let (size, active_size, gap) = scale.sizes();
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
        let scrolled = egui::ScrollArea::vertical()
            .id_salt(("synced-lyrics", self.now.track))
            // With reduced motion the next line jumps into place.
            .animated(!theme::reduced_motion(ui.ctx()))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(rect.height() * 0.3);
                for (index, line) in lines.iter().enumerate() {
                    let (font, color) = match current {
                        Some(at) if at == index => (strong(active_size), colors.text),
                        Some(at) if index < at => (regular(size), colors.faint),
                        _ => (regular(size), colors.muted),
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
                    let start = format_time(line.start);
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            true,
                            format!("{text}, play from {start}"),
                        )
                    });
                    // A tooltip would cover the next line: underline the line
                    // like other links and show where it starts beside it.
                    if response.hovered() {
                        ui.painter().hline(
                            response.rect.x_range(),
                            response.rect.bottom() + 1.0,
                            Stroke::new(1.0, color),
                        );
                        let time = ui.painter().layout_no_wrap(
                            start.clone(),
                            regular(Size::SMALL),
                            colors.muted,
                        );
                        let left = response.rect.right() + 10.0;
                        if left + time.size().x <= ui.max_rect().right() {
                            ui.painter().galley(
                                pos2(left, response.rect.center().y - time.size().y / 2.0),
                                time,
                                colors.muted,
                            );
                        }
                    }
                    if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        actions.push(Action::Seek(line.start));
                    }
                    ui.add_space(gap);
                }
                ui.add_space(rect.height() * 0.4);
            });
        // Dragging the scroll bar counts as scrolling by hand too.
        let offset = scrolled.state.clamped_offset().y;
        let held = ui.input(|i| {
            i.pointer.primary_down() && i.pointer.press_origin().is_some_and(|at| rect.contains(at))
        });
        if held && offset != self.now.lyrics_offset {
            self.now.scrolled = Some(Instant::now());
        }
        self.now.lyrics_offset = offset;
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
                if theme::has_playback_levels(ui.ctx()) {
                    Icon::Bars
                } else {
                    Icon::BarsStill
                },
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
        let album_name = album.map_or(track.album.as_str(), |a| a.name.as_str());
        let artist = catalog::artist_label(&track.artist);
        // Songs that follow one from the same album form a group under its
        // cover and names, which they leave out.
        let previous = index
            .checked_sub(1)
            .and_then(|previous| self.queue.items.get(previous))
            .map(|entry| &entry.track);
        let grouped = previous.is_some_and(|previous| {
            match (album, catalog.and_then(|c| c.album_of(previous))) {
                (Some(album), Some(other)) => album.id == other.id,
                _ => !track.album.is_empty() && previous.album == track.album,
            }
        });
        let new_artist = previous.is_none_or(|previous| previous.artist != track.artist);
        if grouped {
            painter.vline(
                cover.center().x,
                rect.y_range(),
                Stroke::new(2.0, colors.line),
            );
        } else {
            let texture = catalog
                .and_then(|c| {
                    self.art.get(
                        album.map_or(track.artwork, |a| a.artwork),
                        ArtSize::Small,
                        &c.library,
                    )
                })
                .map(|t| t.0);
            theme::cover(painter, cover, texture, 4);
        }
        let x = cover.right() + 10.0;
        let width = (rect.right() - x - 90.0).max(1.0);
        let detail = match (grouped, new_artist) {
            (true, false) => String::new(),
            (true, true) => artist.to_owned(),
            (false, _) if album_name.is_empty() => artist.to_owned(),
            (false, _) => format!("{artist} · {album_name}"),
        };
        let title_y = if detail.is_empty() {
            rect.center().y - 8.0
        } else {
            rect.center().y - 17.0
        };
        let title = clipped(
            painter,
            pos2(x, title_y),
            &track.title,
            strong(Size::BODY),
            if active {
                colors.accent_text
            } else {
                colors.text
            },
            width,
        );
        theme::full_text(ui, title, &track.title, strong(Size::BODY), width);
        if !detail.is_empty() {
            clipped(
                painter,
                pos2(x, rect.center().y + 2.0),
                &detail,
                regular(Size::SMALL),
                colors.muted,
                width,
            );
        }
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
                actions.push(Action::QueueRemove(vec![index]));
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

fn now_header(ui: &mut Ui, timer: Option<SleepChoice>, radio: bool, actions: &mut Vec<Action>) {
    let colors = theme::colors(ui.ctx());
    let wrap_controls = (timer.is_some() || radio) && ui.available_width() < 555.0;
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
            if !wrap_controls {
                now_controls(ui, timer, radio, actions);
            }
        });
    });
    if wrap_controls {
        // A wrapping row starts at control height. A centered layout over the
        // remaining page would push the song below the visible area.
        ui.horizontal_wrapped(|ui| now_controls(ui, timer, radio, actions));
    }
    ui.add_space(12.0);
}

/// `Failure` words its messages for iBroadcast. Lyrics come from elsewhere.
fn lyrics_failure(failure: &Failure) -> String {
    match failure {
        Failure::Network => "Could not reach LRCLIB".to_owned(),
        Failure::Security => "Could not verify the secure connection to LRCLIB".to_owned(),
        Failure::Http(status) => format!("LRCLIB returned HTTP {status}"),
        other => other.to_string(),
    }
}

fn now_controls(ui: &mut Ui, timer: Option<SleepChoice>, radio: bool, actions: &mut Vec<Action>) {
    if let Some(current) = timer {
        egui::ComboBox::from_id_salt("sleep-timer")
            .selected_text(format!("Sleep timer · {}", current.label()))
            .show_ui(ui, |ui| {
                for option in [
                    SleepChoice::Off,
                    SleepChoice::Minutes(15),
                    SleepChoice::Minutes(30),
                    SleepChoice::Minutes(60),
                    SleepChoice::Album,
                ] {
                    // Choosing the same time again starts it over.
                    let label = ui.selectable_label(option == current, option.label());
                    if label.clicked() {
                        actions.push(Action::SetSleepTimer(option));
                    }
                }
            })
            .response
            .accessible_name("Sleep timer");
    }
    if radio && theme::pill(ui, None, "Turn off radio", false).clicked() {
        actions.push(Action::StopArtistRadio);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_timer_leaves_the_song_visible_in_short_windows() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        for (window_width, window_height) in [(820.0, 540.0), (854.0, 540.0), (856.0, 540.0)] {
            // Space left by the default sidebar, toolbar, player bar and page margins.
            let page_size = vec2(
                window_width - 236.0 - 64.0,
                window_height - 40.0 - 86.0 - 34.0,
            );
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), page_size)),
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                let top = ui.cursor().top();
                now_header(ui, Some(SleepChoice::Album), true, &mut Vec::new());
                let song_top = ui.cursor().top() - top;
                assert!(
                    song_top < 100.0,
                    "header takes {song_top} at {window_width}"
                );
                assert!(ui.available_height() > 270.0);
            })
            .drop_without_applying_deltas();
        }
    }

    #[test]
    fn now_metadata_wraps_and_aligns_as_noninteractive_text() {
        use tagcast_player::transport::Quality;

        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for (width, wraps) in [(300.0, false), (125.0, true)] {
                ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(width);
                    let (origin, text, response) = now_metadata(
                        2007,
                        "audio/flac",
                        Some(Route::Direct(Quality::Original)),
                        Color32::WHITE,
                    )
                    .layout_in_ui(ui);
                    let title = ui.label("Walk Right Back");
                    assert_eq!(text.text(), "NOW PLAYING · 2007 · FLAC · Stream: Original");
                    assert_eq!(text.rows.len() > 1, wraps);
                    assert_eq!(origin.x, title.rect.left());
                    assert!(text.rows.iter().all(|row| row.pos.x == 0.0));
                    assert!(!response.sense.senses_click());
                    assert!(!response.sense.senses_drag());
                });
            }
        });
        output.textures_delta.clear();
    }

    #[test]
    fn lyrics_get_more_room_on_taller_pages() {
        // A 840 point window leaves a page of about 650 points.
        assert!(lyrics_height(650.0) >= 370.0);
        assert!(lyrics_height(650.0) < 650.0 - 200.0);
        assert_eq!(lyrics_height(300.0), 240.0);
        assert_eq!(lyrics_height(2000.0), 560.0);
    }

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
