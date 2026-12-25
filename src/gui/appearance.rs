//! Local appearance settings and the settings dialog.

use std::sync::OnceLock;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Layout, Margin, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
};
use serde::{Deserialize, Serialize};
use tagcast_player::{APP_NAME, Failure, transport::Quality};

use super::{
    Action, QUALITIES,
    catalog::count,
    quality_label,
    theme::{self, Colors, Icon, Size, Swatches, Tone, regular, strong},
    views::nav_item,
};

const MAX_CUSTOM: usize = 20;
pub(super) const REPOSITORY: &str = "https://github.com/cyberdeliaAI/tagcast-lite";
/// All sections share a size, capped by the available window.
const WIDTH: f32 = 1040.0;
const HEIGHT: f32 = 560.0;
const RAIL: f32 = 176.0;
/// Room beside the content for the floating scroll bar.
const GUTTER: f32 = 14.0;
const FOOTER: f32 = 58.0;

#[derive(Clone, Deserialize, Serialize)]
pub struct Palette {
    name: String,
    light: Swatches,
    dark: Swatches,
}

impl Palette {
    pub fn colors(&self, dark: bool) -> Colors {
        Colors::new(if dark { self.dark } else { self.light }, dark)
    }
}

pub fn presets() -> &'static [Palette] {
    static PRESETS: OnceLock<Vec<Palette>> = OnceLock::new();
    PRESETS.get_or_init(|| {
        serde_json::from_str(include_str!("../../assets/themes/palettes.json"))
            .expect("bundled themes are valid")
    })
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Serialize)]
enum Mode {
    #[default]
    Dark,
    Light,
    System,
}

/// Whether Lite reduces motion. System follows the computer where Lite can
/// ask it (macOS); elsewhere System leaves motion on.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub enum ReduceMotion {
    #[default]
    System,
    On,
    Off,
}

impl ReduceMotion {
    /// Whether motion is reduced, given whether the computer asks for that.
    pub fn resolve(self, system: bool) -> bool {
        match self {
            Self::System => system,
            Self::On => true,
            Self::Off => false,
        }
    }
}

/// Whether the computer asks apps to reduce motion: Reduce motion in the
/// Accessibility settings on macOS. Other systems are not asked.
pub fn system_reduces_motion() -> bool {
    #[cfg(target_os = "macos")]
    {
        objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Preferences {
    mode: Mode,
    selected: String,
    custom: Vec<Palette>,
    reduce_motion: ReduceMotion,
}

impl Preferences {
    fn current(&self) -> &Palette {
        presets()
            .iter()
            .chain(&self.custom)
            .find(|palette| palette.name == self.selected)
            .unwrap_or(&presets()[0])
    }

    fn custom_index(&self) -> Option<usize> {
        self.custom
            .iter()
            .position(|item| item.name == self.selected)
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let palette = self.current();
        theme::apply(ctx, palette.colors(false), palette.colors(true));
        ctx.set_theme(match self.mode {
            Mode::Dark => egui::ThemePreference::Dark,
            Mode::Light => egui::ThemePreference::Light,
            Mode::System => egui::ThemePreference::System,
        });
        self.apply_motion(ctx);
        ctx.request_repaint();
    }

    /// Reduces motion or restores it as chosen, reading the computer's
    /// setting again for System. Cheap enough to call while the app runs.
    pub fn apply_motion(&self, ctx: &egui::Context) {
        let reduce = self.reduce_motion.resolve(system_reduces_motion());
        if reduce != theme::reduced_motion(ctx) {
            theme::set_reduced_motion(ctx, reduce);
            ctx.request_repaint();
        }
    }

    fn can_save(&self, draft: &Draft) -> bool {
        let name = draft.palette.name.trim();
        !name.is_empty()
            && name.chars().count() <= 60
            && (draft.index.is_some() || self.custom.len() < MAX_CUSTOM)
            && !presets()
                .iter()
                .any(|palette| palette.name.eq_ignore_ascii_case(name))
            && !self.custom.iter().enumerate().any(|(index, palette)| {
                Some(index) != draft.index && palette.name.eq_ignore_ascii_case(name)
            })
    }

    fn save_draft(&mut self, mut draft: Draft) {
        draft.palette.name = draft.palette.name.trim().to_owned();
        self.selected = draft.palette.name.clone();
        if let Some(index) = draft.index {
            self.custom[index] = draft.palette;
        } else {
            self.custom.push(draft.palette);
        }
    }
}

struct Draft {
    palette: Palette,
    index: Option<usize>,
    dark: bool,
}

/// Whether the text stays legible on every panel colour, in both variants.
fn readable(palette: &Palette) -> bool {
    [false, true].into_iter().all(|dark| {
        let colors = palette.colors(dark);
        [
            colors.bg,
            colors.sidebar,
            colors.bar,
            colors.surface,
            colors.surface_hi,
        ]
        .into_iter()
        .all(|background| theme::contrast(colors.text, background) >= 3.0)
    })
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Section {
    #[default]
    Playback,
    Appearance,
    Discovery,
    Account,
    Shortcuts,
    About,
}

impl Section {
    const ALL: [Self; 6] = [
        Self::Playback,
        Self::Appearance,
        Self::Discovery,
        Self::Account,
        Self::Shortcuts,
        Self::About,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Playback => "Playback",
            Self::Appearance => "Appearance",
            Self::Discovery => "Discovery",
            Self::Account => "Account",
            Self::Shortcuts => "Shortcuts",
            Self::About => "About",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Playback => Icon::Play,
            Self::Appearance => Icon::Contrast,
            Self::Discovery => Icon::Search,
            Self::Account => Icon::Artist,
            Self::Shortcuts => Icon::Keyboard,
            Self::About => Icon::Info,
        }
    }
}

pub struct SettingsState<'a> {
    pub updates: Option<&'a super::updates::Updates>,
    pub automatic_updates: bool,
    pub ignore_the: bool,
    pub quality: Quality,
    pub premium: bool,
    pub gapless: bool,
    pub report_plays: bool,
    pub can_report_plays: bool,
    /// Lyrics from LRCLIB in Now playing.
    pub lyrics: bool,
    pub background_info: bool,
    pub shared_genres_only: bool,
    pub signed_in: bool,
    pub playlist_edits: bool,
    pub loading: bool,
    pub library_error: Option<&'a Failure>,
    /// Songs, albums and playlists, once the library has loaded.
    pub library: Option<[usize; 3]>,
    pub output: Option<&'a str>,
    pub audio_error: Option<&'a str>,
    /// Outputs to choose from, and the chosen one; `None` follows the system.
    pub devices: &'a [String],
    pub chosen_output: Option<&'a str>,
}

impl SettingsState<'_> {
    fn active_quality(&self) -> Quality {
        if self.premium {
            self.quality
        } else {
            Quality::K128
        }
    }
}

#[derive(Default)]
pub struct SettingsWindow {
    pub open: bool,
    section: Section,
    sound: super::sound::Panel,
    lastfm_draft: String,
    lastfm_configured: Option<bool>,
    lastfm_feedback: Option<&'static str>,
    draft: Option<Draft>,
    confirm_delete: bool,
    confirm_sign_out: bool,
    release_notes: bool,
    /// Pasted JSON while importing a theme, and why it couldn't be read.
    import: Option<(String, Option<&'static str>)>,
    /// When the selected theme was last copied as JSON.
    copied: Option<std::time::Instant>,
}

impl SettingsWindow {
    pub fn with_sound(settings: tagcast_player::audio::sound::Settings) -> Self {
        let mut window = Self::default();
        window.sound.settings = settings;
        window
    }

    pub fn open(&mut self, section: Section) {
        self.section = section;
        self.open = true;
    }

    pub fn lastfm_saved(&mut self, result: Result<(), &'static str>, removed: bool) {
        self.lastfm_feedback = Some(match result {
            Ok(()) => {
                self.lastfm_draft.clear();
                self.lastfm_configured = Some(!removed);
                if removed {
                    "Key removed."
                } else {
                    "Key saved."
                }
            }
            Err(error) => error,
        });
    }

    fn discovery(&mut self, ui: &mut Ui, state: &SettingsState<'_>, actions: &mut Vec<Action>) {
        let colors = theme::colors(ui.ctx());
        caption(ui, "ARTIST AND ALBUM BACKGROUND");
        card(ui, |ui| {
            ui.add_space(6.0);
            let detail = "Open the About tab on an artist page or About this album to look up English background text. Results are saved on this computer for up to 30 days.";
            row(
                ui,
                "Background from TheAudioDB",
                Some((detail, colors.muted)),
                |ui| {
                    let mut enabled = state.background_info;
                    if theme::toggle(ui, &mut enabled, "Background from TheAudioDB").changed() {
                        actions.push(Action::SetBackground(enabled));
                    }
                },
            );
            ui.add_space(6.0);
        });
        let configured = *self
            .lastfm_configured
            .get_or_insert_with(super::discovery::has_key);
        let lastfm = super::discovery::use_lastfm(configured, state.shared_genres_only);
        caption(ui, "SIMILAR ARTISTS");
        card(ui, |ui| {
            let detail = "Opening Similar uses this source for album suggestions and artist radio.";
            row(
                ui,
                "Recommendation source",
                Some((detail, colors.muted)),
                |ui| {
                    if configured {
                        egui::ComboBox::from_id_salt("recommendation-source")
                            .selected_text(if lastfm {
                                "Last.fm Pro"
                            } else {
                                "Shared genres"
                            })
                            .show_ui(ui, |ui| {
                                if ui.selectable_label(lastfm, "Last.fm Pro").clicked() {
                                    actions.push(Action::SetSharedGenresOnly(false));
                                }
                                if ui.selectable_label(!lastfm, "Shared genres").clicked() {
                                    actions.push(Action::SetSharedGenresOnly(true));
                                }
                            })
                            .response
                            .accessible_name("Recommendation source");
                    } else {
                        ui.label("Shared genres");
                    }
                },
            );
        });
        caption(ui, "LAST.FM PRO · OPTIONAL");
        card(ui, |ui| {
            ui.add_space(14.0);
            ui.label(
                RichText::new("Save your API key to use Last.fm Pro when opening Similar. That sends the artist’s name to Last.fm. The key stays on this computer after you sign out, until you remove it here.")
                    .font(regular(Size::SMALL))
                    .color(colors.muted),
            );
            ui.add_space(10.0);
            let hint = if configured {
                "Replace saved API key"
            } else {
                "Last.fm API key"
            };
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.lastfm_draft)
                        .password(true)
                        .hint_text(hint)
                        .char_limit(64),
                )
                .changed()
            {
                self.lastfm_feedback = None;
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !self.lastfm_draft.trim().is_empty(),
                        egui::Button::new("Save key"),
                    )
                    .clicked()
                {
                    actions.push(Action::SaveLastFmKey(self.lastfm_draft.clone()));
                }
                if configured && ui.button("Remove key").clicked() {
                    actions.push(Action::SaveLastFmKey(String::new()));
                }
            });
            if let Some(message) = self.lastfm_feedback {
                ui.add_space(8.0);
                ui.label(message);
            }
            ui.add_space(14.0);
        });
    }

    /// Opens Account with the sign-out question already asked.
    pub fn open_sign_out(&mut self) {
        self.open(Section::Account);
        self.confirm_sign_out = true;
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        preferences: &mut Preferences,
        state: SettingsState<'_>,
        actions: &mut Vec<Action>,
    ) {
        if !self.open {
            return;
        }
        if self.section == Section::Account && !state.signed_in {
            self.section = Section::Playback;
        }
        if state.signed_in
            && !state.loading
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::R))
        {
            actions.push(Action::Reload);
        }
        let colors = theme::colors(ctx);
        let editing = self.draft.is_some();
        let screen = ctx.content_rect().size();
        let size = vec2(WIDTH.min(screen.x - 32.0), HEIGHT.min(screen.y - 32.0));
        let top = (screen.y - size.y) / 2.0;
        let frame = egui::Frame::new()
            .fill(colors.bg)
            .stroke(Stroke::new(1.0, colors.line))
            .corner_radius(12)
            .shadow(ctx.global_style().visuals.popup_shadow);
        let mut changed = false;
        let mut closed = false;
        let id = egui::Id::unique("settings");
        let modal = egui::Modal::new(id)
            .area(egui::Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, top)))
            .frame(frame)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                // The theme editor takes the whole dialog; everything else sits beside the rail.
                let mut left = rect.left();
                if !editing {
                    let rail = Rect::from_min_max(rect.min, pos2(left + RAIL, rect.bottom()));
                    let corners = CornerRadius {
                        nw: 11,
                        ne: 0,
                        sw: 11,
                        se: 0,
                    };
                    ui.painter().rect_filled(rail, corners, colors.sidebar);
                    let mut side = ui.new_child(
                        UiBuilder::new()
                            .id_salt("rail")
                            .max_rect(rail.shrink2(vec2(10.0, 16.0)))
                            .layout(Layout::top_down(Align::Min)),
                    );
                    self.rail(&mut side, state.signed_in);
                    left = rail.right();
                }
                let body = Rect::from_min_max(
                    pos2(left + 24.0, rect.top()),
                    pos2(rect.right() - 10.0, rect.bottom()),
                );
                let mut main = ui.new_child(
                    UiBuilder::new()
                        .id_salt("body")
                        .max_rect(body)
                        .layout(Layout::top_down(Align::Min)),
                );
                (changed, closed) = self.body(&mut main, preferences, &state, actions);
            });
        if changed {
            preferences.apply(ctx);
        }
        let dismissed = modal.should_close();
        if dismissed && editing {
            self.draft = None;
        } else if closed || dismissed {
            self.open = false;
            self.lastfm_draft.clear();
            self.sound.close_import();
            self.lastfm_configured = None;
            self.lastfm_feedback = None;
            self.draft = None;
            self.confirm_delete = false;
            self.confirm_sign_out = false;
        }
    }

    fn rail(&mut self, ui: &mut Ui, signed_in: bool) {
        let colors = theme::colors(ui.ctx());
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.label(
                RichText::new("Settings")
                    .font(strong(Size::LEAD))
                    .color(colors.text),
            );
        });
        ui.add_space(10.0);
        for section in Section::ALL {
            if section == Section::Account && !signed_in {
                continue;
            }
            let selected = self.section == section;
            if nav_item(ui, Some(section.icon()), section.label(), None, selected).clicked()
                && !selected
            {
                self.section = section;
                self.confirm_delete = false;
                self.confirm_sign_out = false;
            }
        }
    }

    /// Returns whether the appearance changed and whether the window was closed.
    fn body(
        &mut self,
        ui: &mut Ui,
        preferences: &mut Preferences,
        state: &SettingsState<'_>,
        actions: &mut Vec<Action>,
    ) -> (bool, bool) {
        let colors = theme::colors(ui.ctx());
        let editing = self.draft.is_some();
        let (mut changed, mut closed, mut back) = (false, false, false);
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(14.0);
        let title = match &self.draft {
            Some(draft) if draft.index.is_some() => "Edit theme",
            Some(_) => "New theme",
            None => self.section.label(),
        };
        ui.horizontal(|ui| {
            ui.set_height(32.0);
            if editing {
                back = theme::icon_button(ui, Icon::Back, 28.0, colors.muted, "Back to Appearance")
                    .clicked();
            }
            ui.label(
                RichText::new(title)
                    .font(strong(Size::HEADING))
                    .color(colors.text),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !editing {
                    let close = theme::icon_button(ui, Icon::Close, 28.0, colors.muted, "Close");
                    close.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, "Close settings")
                    });
                    closed = close.clicked();
                }
            });
        });
        ui.add_space(10.0);
        let footer = if editing { FOOTER } else { 0.0 };
        egui::ScrollArea::vertical()
            .id_salt(if editing {
                "theme-editor"
            } else {
                self.section.label()
            })
            .max_height(ui.available_height() - footer)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width() - GUTTER);
                if let Some(draft) = &mut self.draft {
                    editor(ui, draft);
                } else {
                    match self.section {
                        Section::Playback => {
                            if ui.available_width() >= 790.0 {
                                ui.columns(2, |columns| {
                                    playback(&mut columns[0], state, actions);
                                    self.sound.draw(&mut columns[1], actions);
                                });
                            } else {
                                playback(ui, state, actions);
                                ui.add_space(16.0);
                                self.sound.draw(ui, actions);
                            }
                        }
                        Section::Discovery => self.discovery(ui, state, actions),
                        Section::Appearance => changed |= self.appearance(ui, preferences),
                        Section::Account => closed |= self.account(ui, state, actions),
                        Section::Shortcuts => shortcuts(ui),
                        Section::About => about(ui, state, &mut self.release_notes, actions),
                    }
                }
                ui.add_space(18.0);
            });
        if editing {
            changed |= self.editor_footer(ui, preferences, back);
        }
        (changed, closed)
    }

    fn appearance(&mut self, ui: &mut Ui, preferences: &mut Preferences) -> bool {
        let colors = theme::colors(ui.ctx());
        let mut changed = false;
        let mut selection = None;
        caption(ui, "MODE");
        card(ui, |ui| {
            let detail = (
                "Every theme has a light and a dark version. Mode picks the one Lite \
                 shows; System follows your computer.",
                colors.muted,
            );
            row(ui, "Mode", Some(detail), |ui| {
                changed |= theme::segmented(
                    ui,
                    "mode",
                    &mut preferences.mode,
                    &[
                        (Mode::Dark, "Dark"),
                        (Mode::Light, "Light"),
                        (Mode::System, "System"),
                    ],
                );
            });
        });
        caption(ui, "MOTION");
        card(ui, |ui| {
            let system = if cfg!(target_os = "macos") {
                if system_reduces_motion() {
                    "System follows Reduce motion in your Mac’s Accessibility settings, now on."
                } else {
                    "System follows Reduce motion in your Mac’s Accessibility settings, now off."
                }
            } else {
                "System leaves motion on."
            };
            let detail = format!(
                "Covers appear at once, lyrics jump to the current line and the playing \
                 song shows still bars. {system}"
            );
            row(ui, "Reduce motion", Some((&detail, colors.muted)), |ui| {
                changed |= theme::segmented_named(
                    ui,
                    "reduce-motion",
                    &mut preferences.reduce_motion,
                    &[
                        (ReduceMotion::System, "System"),
                        (ReduceMotion::On, "On"),
                        (ReduceMotion::Off, "Off"),
                    ],
                    &[
                        "Reduce motion when the system does",
                        "Always reduce motion",
                        "Never reduce motion",
                    ],
                );
            });
        });
        let dark = ui.ctx().theme() == egui::Theme::Dark;
        let current = preferences.current().name.clone();
        caption(ui, "THEMES");
        if let Some(name) = theme_tiles(ui, "built-in", presets(), &current, dark) {
            selection = Some(name);
        }
        if !preferences.custom.is_empty() {
            caption(ui, "YOUR THEMES");
            if let Some(name) = theme_tiles(ui, "custom", &preferences.custom, &current, dark) {
                selection = Some(name);
            }
        }
        if let Some(selection) = selection {
            preferences.selected = selection;
            self.confirm_delete = false;
            changed = true;
        }
        ui.add_space(12.0);

        let custom_index = preferences.custom_index();
        let name = preferences.current().name.clone();
        let (mut create, mut edit) = (false, false);
        card(ui, |ui| {
            if self.confirm_delete
                && let Some(index) = custom_index
            {
                let title = format!("Delete “{name}”?");
                let detail = ("This cannot be undone.", colors.muted);
                row(ui, &title, Some(detail), |ui| {
                    if theme::button(ui, "Delete", Tone::Danger).clicked() {
                        preferences.custom.remove(index);
                        preferences.selected.clear();
                        self.confirm_delete = false;
                        changed = true;
                    }
                    if theme::button(ui, "Cancel", Tone::Plain).clicked() {
                        self.confirm_delete = false;
                    }
                });
                return;
            }
            let detail = if custom_index.is_some() {
                "This is one of your own themes."
            } else {
                "Duplicate a theme to change its colours."
            };
            row(ui, "Custom themes", Some((detail, colors.muted)), |ui| {
                if custom_index.is_some() {
                    if theme::button(ui, "Delete…", Tone::Plain).clicked() {
                        self.confirm_delete = true;
                    }
                    edit = theme::button(ui, "Edit", Tone::Plain).clicked();
                }
                ui.add_enabled_ui(preferences.custom.len() < MAX_CUSTOM, |ui| {
                    create = theme::button(ui, "Duplicate", Tone::Plain)
                        .on_disabled_hover_text("Delete a custom theme to make room for another.")
                        .clicked();
                });
            });
            divider(ui);
            let copied = self
                .copied
                .is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(3));
            let detail = if copied {
                (
                    "Copied. Paste it into a file or a message to share it.",
                    colors.muted,
                )
            } else {
                (
                    "Share a theme as JSON text, or add one someone shared.",
                    colors.muted,
                )
            };
            row(ui, "Import and export", Some(detail), |ui| {
                ui.add_enabled_ui(preferences.custom.len() < MAX_CUSTOM, |ui| {
                    if theme::button(ui, "Import…", Tone::Plain)
                        .on_disabled_hover_text("Delete a custom theme to make room for another.")
                        .clicked()
                    {
                        self.import = Some((String::new(), None));
                    }
                });
                if theme::button(ui, "Copy as JSON", Tone::Plain)
                    .on_hover_text("Copy the selected theme to the clipboard")
                    .clicked()
                    && let Ok(json) = serde_json::to_string_pretty(preferences.current())
                {
                    ui.ctx().copy_text(json);
                    self.copied = Some(std::time::Instant::now());
                }
            });
            if copied {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs(1));
            }
        });
        if let Some((text, problem)) = &mut self.import {
            ui.add_space(12.0);
            let mut done = None;
            card(ui, |ui| {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("Paste a theme’s JSON")
                        .font(strong(Size::BODY))
                        .color(colors.text),
                );
                ui.add_space(6.0);
                ui.add(
                    egui::TextEdit::multiline(text)
                        .desired_rows(5)
                        .desired_width(f32::INFINITY)
                        .code_editor()
                        .hint_text("{ \"name\": …, \"light\": { … }, \"dark\": { … } }"),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if let Some(problem) = problem {
                        ui.label(
                            RichText::new(*problem)
                                .font(regular(Size::SMALL))
                                .color(colors.warn),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::button(ui, "Import", Tone::Primary).clicked() {
                            done = Some(true);
                        }
                        if theme::button(ui, "Cancel", Tone::Plain).clicked() {
                            done = Some(false);
                        }
                    });
                });
                ui.add_space(10.0);
            });
            match done {
                Some(true) => match import_theme(text, preferences) {
                    Ok(name) => {
                        preferences.selected = name;
                        self.import = None;
                        changed = true;
                    }
                    Err(reason) => *problem = Some(reason),
                },
                Some(false) => self.import = None,
                None => {}
            }
        }
        if create || edit {
            let mut palette = preferences.current().clone();
            if create {
                palette.name = format!("{} copy", palette.name);
            }
            self.draft = Some(Draft {
                palette,
                index: if edit { custom_index } else { None },
                dark,
            });
            self.confirm_delete = false;
        }
        changed
    }

    /// Returns whether the window should close.
    fn account(
        &mut self,
        ui: &mut Ui,
        state: &SettingsState<'_>,
        actions: &mut Vec<Action>,
    ) -> bool {
        let colors = theme::colors(ui.ctx());
        let mut closed = false;
        caption(ui, "IBROADCAST");
        card(ui, |ui| {
            if self.confirm_sign_out {
                let detail = (
                    "Playback stops. Your queue returns when you sign in again.",
                    colors.muted,
                );
                row(ui, "Sign out of iBroadcast?", Some(detail), |ui| {
                    if theme::button(ui, "Sign out", Tone::Danger).clicked() {
                        actions.push(Action::SignOut);
                        closed = true;
                    }
                    if theme::button(ui, "Cancel", Tone::Plain).clicked() {
                        self.confirm_sign_out = false;
                    }
                });
                return;
            }
            let plan = match (state.library.is_some(), state.premium) {
                (false, _) => "iBroadcast account",
                (true, true) => "iBroadcast Premium",
                (true, false) => "iBroadcast Free",
            };
            let detail = if state.playlist_edits {
                "Signed in. Playlist editing is enabled."
            } else {
                "Signed in. Playlist editing is off."
            };
            let detail = (detail, colors.muted);
            row(ui, plan, Some(detail), |ui| {
                if theme::button(ui, "Sign out…", Tone::Plain).clicked() {
                    self.confirm_sign_out = true;
                }
            });
        });

        if state.playlist_edits && !self.confirm_sign_out {
            caption(ui, "PLAYLISTS");
            card(ui, |ui| {
                row(ui, "Playlist editing", None, |ui| {
                    if theme::button(ui, "Turn off", Tone::Plain).clicked() {
                        actions.push(Action::PlaylistEdit(super::playlist_edit::Intent::Disable));
                    }
                });
            });
        }

        caption(ui, "LIBRARY");
        card(ui, |ui| {
            let (detail, color) = match (state.library, state.loading, state.library_error) {
                (Some([songs, albums, playlists]), _, _) => (
                    format!(
                        "{} · {} · {}",
                        count(songs, "song", "songs"),
                        count(albums, "album", "albums"),
                        count(playlists, "playlist", "playlists"),
                    ),
                    colors.muted,
                ),
                (None, true, _) => ("Loading…".to_owned(), colors.muted),
                (None, false, Some(error)) => (error.to_string(), colors.warn),
                (None, false, None) => ("Library unavailable.".to_owned(), colors.muted),
            };
            row(ui, "Your library", Some((&detail, color)), |ui| {
                let label = if state.loading {
                    "Updating…"
                } else {
                    "Reload"
                };
                let shortcut = if cfg!(target_os = "macos") {
                    "⌘R"
                } else {
                    "Ctrl+R"
                };
                ui.add_enabled_ui(!state.loading, |ui| {
                    let reload = theme::button(ui, label, Tone::Plain).on_hover_text(format!(
                        "Fetch the latest library from iBroadcast ({shortcut})"
                    ));
                    if reload.clicked() {
                        actions.push(Action::Reload);
                    }
                });
            });
            divider(ui);
            let detail = (
                "Sort “The Beatles” under B. Names are shown in full.",
                colors.muted,
            );
            row(ui, "Ignore “The” when sorting", Some(detail), |ui| {
                let mut ignore = state.ignore_the;
                if theme::toggle(ui, &mut ignore, "Ignore “The” when sorting").changed() {
                    actions.push(Action::SetIgnoreThe(ignore));
                }
            });
        });
        closed
    }

    fn editor_footer(&mut self, ui: &mut Ui, preferences: &mut Preferences, back: bool) -> bool {
        let colors = theme::colors(ui.ctx());
        let draft = self.draft.as_ref().unwrap();
        let problem = if !preferences.can_save(draft) {
            Some("Give the theme a unique name.")
        } else if !readable(&draft.palette) {
            Some("Text needs more contrast with the panel colours in both variants.")
        } else {
            None
        };
        let width = ui.available_width() - GUTTER;
        let (line, _) = ui.allocate_exact_size(vec2(width, 1.0), Sense::hover());
        ui.painter().hline(
            line.x_range(),
            line.center().y,
            Stroke::new(1.0, colors.line),
        );
        let (area, _) = ui.allocate_exact_size(vec2(width, FOOTER - 1.0), Sense::hover());
        let mut bar = ui.new_child(
            UiBuilder::new()
                .id_salt("footer")
                .max_rect(area)
                .layout(Layout::right_to_left(Align::Center)),
        );
        let (mut save, mut cancel) = (false, back);
        bar.add_enabled_ui(problem.is_none(), |ui| {
            save = theme::button(ui, "Save and apply", Tone::Primary).clicked();
        });
        cancel |= theme::button(&mut bar, "Cancel", Tone::Plain).clicked();
        if let Some(problem) = problem {
            bar.add_space(8.0);
            bar.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.label(
                    RichText::new(problem)
                        .font(regular(Size::SMALL))
                        .color(colors.warn),
                );
            });
        }
        if save {
            preferences.save_draft(self.draft.take().unwrap());
        } else if cancel {
            self.draft = None;
        }
        save
    }
}

// ---- building blocks ------------------------------------------------------

/// A small heading above a group of settings.
fn caption(ui: &mut Ui, text: &str) {
    let colors = theme::colors(ui.ctx());
    if ui.min_rect().height() > 1.0 {
        ui.add_space(16.0);
    }
    ui.label(
        RichText::new(text)
            .font(strong(Size::MICRO))
            .color(colors.faint),
    );
    ui.add_space(7.0);
}

/// A rounded panel that groups related rows.
fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let colors = theme::colors(ui.ctx());
    egui::Frame::new()
        .fill(colors.surface)
        .corner_radius(10)
        .inner_margin(Margin::symmetric(14, 0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            theme::on_surface(ui);
            add(ui);
        });
}

fn divider(ui: &mut Ui) {
    let colors = theme::colors(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1.0, colors.line.gamma_multiply(0.6)),
    );
}

/// One setting: a title and optional detail on the left, its control on the right.
fn row<R>(
    ui: &mut Ui,
    title: &str,
    detail: Option<(&str, Color32)>,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    row_with(ui, 50.0, strong(Size::BODY), title, detail, control)
}

fn row_with<R>(
    ui: &mut Ui,
    min_height: f32,
    font: egui::FontId,
    title: &str,
    detail: Option<(&str, Color32)>,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    let colors = theme::colors(ui.ctx());
    let id = ui.scope_id().with(("row", title));
    let width = ui.available_width();
    // The control's width is only known once it is laid out, so the text wraps
    // around last frame's width.
    let reserved = ui.data(|data| data.get_temp::<f32>(id)).unwrap_or(120.0);
    let text_width = (width - reserved - 16.0).max(120.0);
    let title = ui
        .painter()
        .layout(title.to_owned(), font, colors.text, text_width);
    let detail = detail.map(|(text, color)| {
        ui.painter()
            .layout(text.to_owned(), regular(Size::SMALL), color, text_width)
    });
    let text_height = title.size().y + detail.as_ref().map_or(0.0, |d| d.size().y + 3.0);
    let height = (text_height + 16.0).max(min_height);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    // Labels rather than painted text, so assistive technology can read them.
    let mut text = ui.new_child(
        UiBuilder::new()
            .id_salt((id, "text"))
            .max_rect(Rect::from_min_size(
                pos2(rect.left(), rect.center().y - text_height / 2.0),
                vec2(text_width, text_height),
            ))
            .layout(Layout::top_down(Align::Min)),
    );
    text.spacing_mut().item_spacing.y = 3.0;
    text.add(egui::Label::new(title));
    if let Some(detail) = detail {
        text.add(egui::Label::new(detail));
    }
    let mut side = ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    let result = control(&mut side);
    let used = side.min_rect().width();
    if (used - reserved).abs() > 0.5 {
        ui.data_mut(|data| data.insert_temp(id, used));
        ui.ctx().request_repaint();
    }
    result
}

// ---- sections -------------------------------------------------------------

fn playback(ui: &mut Ui, state: &SettingsState<'_>, actions: &mut Vec<Action>) {
    let colors = theme::colors(ui.ctx());
    caption(ui, "STREAMING");
    card(ui, |ui| {
        let current = state.active_quality();
        let detail = if state.premium {
            "Applies to the current track straight away."
        } else if state.library.is_some() {
            "Higher qualities need iBroadcast Premium."
        } else if state.signed_in {
            "Available once your library has loaded."
        } else {
            "Available after you sign in."
        };
        row(ui, "Quality", Some((detail, colors.muted)), |ui| {
            ui.add_enabled_ui(state.premium, |ui| {
                egui::ComboBox::from_id_salt("stream-quality")
                    .selected_text(quality_label(current))
                    .width(132.0)
                    .show_ui(ui, |ui| {
                        for quality in QUALITIES {
                            let label = quality_label(quality);
                            if ui.selectable_label(current == quality, label).clicked() {
                                actions.push(Action::SetQuality(quality));
                            }
                        }
                    })
                    .response
                    .accessible_name("Quality");
            });
        });
        divider(ui);
        let detail = (
            "For compatible Original FLAC albums played in order.",
            colors.muted,
        );
        row(ui, "Gapless playback", Some(detail), |ui| {
            let mut gapless = state.gapless;
            if theme::toggle(ui, &mut gapless, "Gapless playback").changed() {
                actions.push(Action::ToggleGapless);
            }
        });
    });

    caption(ui, "LISTENING HISTORY");
    card(ui, |ui| {
        let detail = if state.can_report_plays {
            "Sends one play to iBroadcast after more than ten seconds of listening."
        } else {
            "Available after you sign in and load your library."
        };
        row(
            ui,
            "Record played tracks",
            Some((detail, colors.muted)),
            |ui| {
                ui.add_enabled_ui(state.can_report_plays, |ui| {
                    let mut enabled = state.report_plays;
                    if theme::toggle(ui, &mut enabled, "Record played tracks").changed() {
                        actions.push(Action::SetReportPlays(enabled));
                    }
                });
            },
        );
    });

    caption(ui, "NOW PLAYING");
    card(ui, |ui| {
        let detail = (
            "Looks up the playing song on lrclib.net, an outside service, while Now \
             playing is open. It sends the title, artist, album and length; nothing \
             about your account. Lyrics are kept on this computer.",
            colors.muted,
        );
        row(ui, "Lyrics from LRCLIB", Some(detail), |ui| {
            let mut lyrics = state.lyrics;
            if theme::toggle(ui, &mut lyrics, "Lyrics from LRCLIB").changed() {
                actions.push(Action::SetLyrics(lyrics));
            }
        });
    });

    caption(ui, "OUTPUT");
    card(ui, |ui| {
        let detail = match (state.audio_error, state.output) {
            (Some(error), _) => (error, colors.warn),
            (None, Some(name)) => (name, colors.muted),
            (None, None) => ("The system’s default output", colors.muted),
        };
        row(ui, "Audio output", Some(detail), |ui| {
            let reconnect = theme::button(ui, "Reconnect", Tone::Plain).on_hover_text(
                "Open the chosen output again, for example after plugging in \
                 headphones or a DAC. Playback pauses at the current position.",
            );
            if reconnect.clicked() {
                actions.push(Action::RecoverOutput);
            }
            let shown = state.chosen_output.unwrap_or("System default");
            egui::ComboBox::from_id_salt("audio-output")
                .selected_text(shown)
                .width(180.0)
                .truncate()
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(state.chosen_output.is_none(), "System default")
                        .on_hover_text("Follow the output chosen in the system’s sound settings")
                        .clicked()
                    {
                        actions.push(Action::SetOutputDevice(None));
                    }
                    for name in state.devices {
                        let chosen = state.chosen_output == Some(name.as_str());
                        if ui.selectable_label(chosen, name).clicked() && !chosen {
                            actions.push(Action::SetOutputDevice(Some(name.clone())));
                        }
                    }
                })
                .response
                .accessible_name("Audio output");
        });
    });
}

fn shortcuts(ui: &mut Ui) {
    let colors = theme::colors(ui.ctx());
    let command = if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl"
    };
    let shift = if cfg!(target_os = "macos") {
        "⇧"
    } else {
        "Shift"
    };
    let with = |key: &str| format!("{command} {key}");
    let groups = [
        (
            "PLAYBACK",
            vec![
                ("Play or pause", vec!["Space".to_owned()]),
                ("Next track", vec![with("→")]),
                ("Previous track", vec![with("←")]),
                (
                    "Skip back or forward 10 seconds",
                    vec!["←".to_owned(), "→".to_owned()],
                ),
                ("Volume down or up", vec![with("↓"), with("↑")]),
            ],
        ),
        (
            "NAVIGATION",
            vec![
                ("Search", vec![with("K"), with("F")]),
                ("Show or hide Up next", vec![with("U")]),
                ("Open or close Now playing", vec![with("L")]),
                (
                    "Open or close the mini player",
                    vec![with(if cfg!(target_os = "macos") {
                        "⇧ M"
                    } else {
                        "Shift M"
                    })],
                ),
                (
                    "Show or hide the sidebar",
                    vec![with(if cfg!(target_os = "macos") {
                        "⌥ S"
                    } else {
                        "Alt S"
                    })],
                ),
                ("Back", vec![with("["), "Esc".to_owned()]),
                ("Forward", vec![with("]")]),
                ("Reload library", vec![with("R")]),
                ("Settings", vec![with(",")]),
            ],
        ),
        (
            "SONG LISTS",
            vec![
                ("Select or deselect one more song", vec![with("click")]),
                (
                    "Select up to a song",
                    vec![
                        format!("{shift} click"),
                        format!("{shift} ↑"),
                        format!("{shift} ↓"),
                    ],
                ),
                ("Select all songs", vec![with("A")]),
                ("Clear the selection", vec!["Esc".to_owned()]),
            ],
        ),
    ];
    for (title, rows) in groups {
        caption(ui, title);
        card(ui, |ui| {
            for (index, (label, keys)) in rows.iter().enumerate() {
                if index > 0 {
                    divider(ui);
                }
                row_with(ui, 34.0, regular(Size::BODY), label, None, |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    for key in keys.iter().rev() {
                        theme::key_cap(ui, key);
                    }
                });
            }
        });
    }
    ui.add_space(10.0);
    ui.label(
        RichText::new("Media keys and the system’s Now Playing controls work as well.")
            .font(regular(Size::SMALL))
            .color(colors.muted),
    );
}

fn about(
    ui: &mut Ui,
    state: &SettingsState<'_>,
    release_notes: &mut bool,
    actions: &mut Vec<Action>,
) {
    let colors = theme::colors(ui.ctx());
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        theme::brand_mark(ui, 64.0, colors);
        ui.add_space(8.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.label(
                RichText::new(APP_NAME)
                    .font(strong(Size::HEADING))
                    .color(colors.text),
            );
            ui.label(
                RichText::new(concat!("Version ", env!("CARGO_PKG_VERSION")))
                    .font(regular(Size::SMALL))
                    .color(colors.muted),
            );
            ui.label(
                RichText::new("Lightweight desktop player for iBroadcast.")
                    .font(regular(Size::SMALL))
                    .color(colors.muted),
            );
        });
    });
    if let Some(updates) = state.updates {
        update_card(ui, updates, state.automatic_updates, release_notes, actions);
    }
    caption(ui, "PROJECT");
    card(ui, |ui| {
        let detail = ("github.com/cyberdeliaAI/tagcast-lite", colors.muted);
        row(ui, "Source code and releases", Some(detail), |ui| {
            if theme::button(ui, "Open GitHub", Tone::Plain).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(REPOSITORY));
            }
        });
        divider(ui);
        let detail = (
            "Tagcast Lite is an independent app by Cyberdelia.",
            colors.muted,
        );
        row(ui, "Powered by iBroadcast", Some(detail), |ui| {
            if theme::button(ui, "Visit iBroadcast", Tone::Plain).clicked() {
                ui.ctx()
                    .open_url(egui::OpenUrl::new_tab("https://www.ibroadcast.com/"));
            }
        });
        divider(ui);
        let detail = ("MIT licence", colors.muted);
        row(ui, "Licence", Some(detail), |ui| {
            if theme::button(ui, "View licence", Tone::Plain).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(format!(
                    "{REPOSITORY}/blob/main/LICENSE"
                )));
            }
        });
        divider(ui);
        let detail = ("Inter, under the SIL Open Font License", colors.muted);
        row(ui, "Font", Some(detail), |_| ());
    });
}

/// What the update row says and offers in each state of the updater.
#[derive(Debug, PartialEq)]
enum UpdateStatus {
    Busy(String, &'static str),
    Ready { version: String, brew: bool },
    Available { version: String, downloadable: bool },
    Failed(String),
    Current(Option<u64>),
    Unchecked,
}

impl UpdateStatus {
    fn of(updates: &super::updates::Updates) -> Self {
        use super::updates::Phase;
        let available = updates.available().map(|release| release.version.clone());
        match (updates.phase, available) {
            (Phase::Checking, _) => Self::Busy(
                "Checking for updates…".into(),
                "Asking GitHub for the latest release.",
            ),
            (Phase::Downloading, version) => Self::Busy(
                format!("Downloading version {}…", version.unwrap_or_default()),
                "The download is verified as it arrives. Music keeps playing.",
            ),
            (Phase::Installing, version) => Self::Busy(
                format!("Installing version {}…", version.unwrap_or_default()),
                "Tagcast Lite restarts when the update is in place.",
            ),
            (Phase::Ready, version) => Self::Ready {
                version: version.unwrap_or_default(),
                brew: updates.ready_with_brew(),
            },
            (Phase::Idle, Some(version)) => Self::Available {
                version,
                downloadable: updates.downloadable(),
            },
            (Phase::Idle, None) => match &updates.error {
                Some(error) => Self::Failed(error.clone()),
                None if updates.checked() => Self::Current(updates.checked_ago()),
                None => Self::Unchecked,
            },
        }
    }
}

/// A rough age for a past event, such as “3 hours ago”.
fn ago(seconds: u64) -> String {
    let (value, unit) = match seconds {
        0..60 => return "just now".into(),
        60..3_600 => (seconds / 60, "minute"),
        3_600..86_400 => (seconds / 3_600, "hour"),
        _ => (seconds / 86_400, "day"),
    };
    let plural = if value == 1 { "" } else { "s" };
    format!("{value} {unit}{plural} ago")
}

fn update_card(
    ui: &mut Ui,
    updates: &super::updates::Updates,
    automatic: bool,
    release_notes: &mut bool,
    actions: &mut Vec<Action>,
) {
    let colors = theme::colors(ui.ctx());
    let current = env!("CARGO_PKG_VERSION");
    caption(ui, "UPDATES");
    card(ui, |ui| {
        let detail = (
            "Once a day, Tagcast Lite asks GitHub for the latest release.",
            colors.muted,
        );
        row(ui, "Check automatically", Some(detail), |ui| {
            let mut on = automatic;
            if theme::toggle(ui, &mut on, "Check automatically").changed() {
                actions.push(Action::SetAutomaticUpdates(on));
            }
        });
        divider(ui);
        // A failed download or install keeps the release on offer, with the reason beneath it.
        let error = updates.error.as_deref();
        match UpdateStatus::of(updates) {
            UpdateStatus::Busy(title, detail) => {
                row(ui, &title, Some((detail, colors.muted)), |ui| {
                    ui.add(egui::Spinner::new().size(18.0).color(colors.accent_text));
                });
            }
            UpdateStatus::Ready { version, brew } => {
                let detail = if brew {
                    "Homebrew has downloaded it. Installing stops playback and restarts the app."
                } else {
                    "The download is verified. Installing stops playback and restarts the app."
                };
                let title = format!("Version {version} is ready");
                row(ui, &title, Some((detail, colors.muted)), |ui| {
                    if theme::button(ui, "Install and restart", Tone::Primary).clicked() {
                        actions.push(Action::InstallUpdate);
                    }
                });
            }
            UpdateStatus::Available {
                version,
                downloadable,
            } => {
                let usual = if downloadable {
                    format!("You have {current}. Music keeps playing while it downloads.")
                } else {
                    format!("You have {current}. Download it from GitHub for this system.")
                };
                let detail = match error {
                    Some(error) => (error, colors.warn),
                    None => (usual.as_str(), colors.muted),
                };
                let title = format!("Version {version} is available");
                row(ui, &title, Some(detail), |ui| {
                    if downloadable {
                        if theme::button(ui, "Download", Tone::Primary).clicked() {
                            actions.push(Action::DownloadUpdate);
                        }
                    } else if theme::button(ui, "View downloads", Tone::Plain).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(format!(
                            "{REPOSITORY}/releases/latest"
                        )));
                    }
                });
            }
            UpdateStatus::Failed(error) => {
                let title = "Could not check for updates";
                row(ui, title, Some((&error, colors.warn)), |ui| {
                    if theme::button(ui, "Try again", Tone::Plain).clicked() {
                        actions.push(Action::CheckUpdates);
                    }
                });
            }
            UpdateStatus::Current(age) => {
                let detail = match age {
                    Some(age) => format!("Version {current} · checked {}", ago(age)),
                    None => format!("Version {current}"),
                };
                row(
                    ui,
                    "You’re up to date",
                    Some((&detail, colors.muted)),
                    |ui| {
                        if theme::button(ui, "Check now", Tone::Plain).clicked() {
                            actions.push(Action::CheckUpdates);
                        }
                    },
                );
            }
            UpdateStatus::Unchecked => {
                let detail = format!("Version {current}");
                row(ui, "Not checked yet", Some((&detail, colors.muted)), |ui| {
                    if theme::button(ui, "Check now", Tone::Plain).clicked() {
                        actions.push(Action::CheckUpdates);
                    }
                });
            }
        }
        let notes = updates
            .available()
            .map(|release| note_lines(&release.notes))
            .filter(|notes| !notes.is_empty());
        if let Some(notes) = notes {
            divider(ui);
            let label = if *release_notes { "Hide" } else { "Show" };
            row(ui, "Release notes", None, |ui| {
                if theme::button(ui, label, Tone::Plain).clicked() {
                    *release_notes = !*release_notes;
                }
            });
            if *release_notes {
                show_notes(ui, &notes);
                ui.add_space(12.0);
            }
        }
    });
}

/// One line of release notes, reduced from GitHub Markdown to what the dialog shows.
#[derive(Debug, PartialEq)]
enum Note {
    Heading(String),
    /// A list item. `lead` is its bold opening phrase, if it has one.
    Bullet {
        lead: String,
        text: String,
    },
    Text(String),
}

/// Turns release notes into plain lines. The download instructions that end
/// the GitHub release do not apply inside the app, so the notes stop there.
fn note_lines(markdown: &str) -> Vec<Note> {
    let mut notes = Vec::new();
    for line in markdown.lines().map(str::trim) {
        if let Some(heading) = line.strip_prefix('#') {
            let heading = inline(heading.trim_start_matches('#').trim());
            if heading.eq_ignore_ascii_case("downloads") {
                break;
            }
            notes.push(Note::Heading(heading));
        } else if let Some(item) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            let split = item
                .strip_prefix("**")
                .and_then(|rest| rest.split_once("**"));
            notes.push(match split {
                Some((lead, text)) => Note::Bullet {
                    lead: inline(lead),
                    text: inline(text.trim_start()),
                },
                None => Note::Bullet {
                    lead: String::new(),
                    text: inline(item),
                },
            });
        } else if !line.is_empty() && line.chars().any(|c| !matches!(c, '-' | '*' | '_')) {
            notes.push(Note::Text(inline(line)));
        }
    }
    // A heading with nothing beneath it says nothing.
    while matches!(notes.last(), Some(Note::Heading(_))) {
        notes.pop();
    }
    notes
}

/// Drops inline Markdown: emphasis markers, code ticks and link targets.
fn inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let (before, after) = rest.split_at(open);
        out.push_str(before);
        match after.find("](").zip(after.find(')')) {
            Some((middle, close)) if middle < close => {
                out.push_str(&after[1..middle]);
                rest = &after[close + 1..];
            }
            _ => {
                out.push('[');
                rest = &after[1..];
            }
        }
    }
    out.push_str(rest);
    out.replace("**", "").replace("__", "").replace('`', "")
}

fn show_notes(ui: &mut Ui, notes: &[Note]) {
    let colors = theme::colors(ui.ctx());
    egui::ScrollArea::vertical()
        .id_salt("release-notes")
        .max_height(220.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for note in notes {
                match note {
                    Note::Heading(text) => {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(text)
                                .font(strong(Size::BODY))
                                .color(colors.text),
                        );
                    }
                    Note::Bullet { lead, text } => {
                        let mut job = egui::text::LayoutJob::default();
                        let format = |font, color| egui::TextFormat::simple(font, color);
                        if !lead.is_empty() {
                            job.append(lead, 0.0, format(strong(Size::SMALL), colors.text));
                            job.append(" ", 0.0, format(regular(Size::SMALL), colors.muted));
                        }
                        job.append(text, 0.0, format(regular(Size::SMALL), colors.muted));
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.label(RichText::new("•").color(colors.faint));
                            ui.add(egui::Label::new(job).wrap());
                        });
                    }
                    Note::Text(text) => {
                        ui.add(
                            egui::Label::new(
                                RichText::new(text)
                                    .font(regular(Size::SMALL))
                                    .color(colors.muted),
                            )
                            .wrap(),
                        );
                    }
                }
            }
        });
}

// ---- theme editor ---------------------------------------------------------

fn editor(ui: &mut Ui, draft: &mut Draft) {
    let colors = theme::colors(ui.ctx());
    let width = ui.available_width();
    let left = (width * 0.42).floor();
    // The name and version on the left, the preview beside them.
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        ui.vertical(|ui| {
            ui.set_width(left);
            card(ui, |ui| {
                row(ui, "Name", None, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut draft.palette.name)
                            .char_limit(60)
                            .margin(Margin::symmetric(8, 5))
                            .desired_width(150.0),
                    )
                    .accessible_name("Theme name");
                });
                divider(ui);
                let detail = (
                    "A theme has both. Mode in Appearance picks which one shows.",
                    colors.muted,
                );
                row(ui, "Editing", Some(detail), |ui| {
                    theme::segmented(
                        ui,
                        "variant",
                        &mut draft.dark,
                        &[(false, "Light"), (true, "Dark")],
                    );
                });
            });
        });
        ui.vertical(|ui| {
            ui.set_width(width - left - 16.0);
            preview(ui, draft.palette.colors(draft.dark));
        });
    });
    ui.add_space(4.0);
    let version = if draft.dark {
        &mut draft.palette.dark
    } else {
        &mut draft.palette.light
    };
    let background = Color32::from_rgb(version.bg[0], version.bg[1], version.bg[2]);
    let accent = Color32::from_rgb(version.accent[0], version.accent[1], version.accent[2]);
    let half = (width - 16.0) / 2.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        ui.vertical(|ui| {
            ui.set_width(half);
            caption(ui, "SURFACES");
            card(ui, |ui| {
                ui.add_space(4.0);
                for (label, color) in [
                    ("Background", &mut version.bg),
                    ("Sidebar", &mut version.sidebar),
                    ("Player bar", &mut version.bar),
                    ("Cards", &mut version.surface),
                    ("Selection", &mut version.surface_hi),
                    ("Dividers", &mut version.line),
                ] {
                    swatch(ui, label, color, None, draft.dark);
                }
                ui.add_space(4.0);
            });
        });
        ui.vertical(|ui| {
            ui.set_width(half);
            caption(ui, "TEXT & ACCENT");
            card(ui, |ui| {
                ui.add_space(4.0);
                for (label, color, against) in [
                    ("Text", &mut version.text, Some(background)),
                    ("Secondary text", &mut version.muted, Some(background)),
                    ("Subtle text", &mut version.faint, Some(background)),
                    ("Link", &mut version.accent_text, Some(background)),
                    ("Accent", &mut version.accent, None),
                    ("Accent hover", &mut version.accent_hi, None),
                    ("Text on accent", &mut version.on_accent, Some(accent)),
                    ("Play control", &mut version.play, None),
                ] {
                    swatch(ui, label, color, against, draft.dark);
                }
                ui.add_space(4.0);
            });
        });
    });
}

/// "#a5b0ff" for a colour.
fn hex(color: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2])
}

/// Reads "#a5b0ff" or "a5b0ff".
fn parse_hex(text: &str) -> Option<[u8; 3]> {
    let digits = text.trim().trim_start_matches('#');
    if digits.len() != 6 || !digits.is_ascii() {
        return None;
    }
    let channel = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

/// One colour: its name, a contrast warning when it is text that reads
/// poorly on `against`, its hex value to type, and a colour picker.
fn swatch(ui: &mut Ui, label: &str, color: &mut [u8; 3], against: Option<Color32>, dark: bool) {
    let colors = theme::colors(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    ui.painter().text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        label,
        regular(Size::BODY),
        colors.text,
    );
    let mut side = ui.new_child(
        UiBuilder::new()
            .id_salt((label, dark))
            .max_rect(rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    side.spacing_mut().item_spacing.x = 6.0;
    let button = side.color_edit_button_srgb(color);
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ColorWell, true, label));
    side.painter().rect_stroke(
        button.rect,
        4,
        Stroke::new(1.0, colors.line),
        StrokeKind::Inside,
    );
    // Typing keeps its own text until it is a whole colour; otherwise the
    // field shows the colour as it is.
    let id = side.make_persistent_id("hex");
    let mut text = side
        .data(|data| data.get_temp::<String>(id))
        .unwrap_or_else(|| hex(*color));
    let edit = side.add(
        egui::TextEdit::singleline(&mut text)
            .id(id.with("field"))
            .char_limit(7)
            .desired_width(62.0)
            .font(egui::FontId::monospace(Size::SMALL))
            .margin(Margin::symmetric(4, 3)),
    );
    let edit = edit.on_hover_text(format!("{label} as a hex value, like #a5b0ff"));
    if edit.has_focus() {
        if let Some(parsed) = parse_hex(&text) {
            *color = parsed;
        }
        side.data_mut(|data| data.insert_temp(id, text));
    } else {
        side.data_mut(|data| data.remove::<String>(id));
    }
    if let Some(against) = against {
        let ink = Color32::from_rgb(color[0], color[1], color[2]);
        let ratio = theme::contrast(ink, against);
        if ratio < 4.5 {
            side.label(
                RichText::new(format!("Low {ratio:.1}:1"))
                    .font(strong(Size::SMALL))
                    .color(colors.warn),
            )
            .on_hover_text(format!(
                "{label} has {ratio:.1}:1 contrast with its background. \
                 4.5:1 or more keeps it easy to read."
            ));
        }
    }
}

/// Adds a theme from pasted JSON, under a name no other theme has. Returns that name.
fn import_theme(text: &str, preferences: &mut Preferences) -> Result<String, &'static str> {
    if text.len() > 20_000 {
        return Err("That is too long to be a theme.");
    }
    let mut palette: Palette =
        serde_json::from_str(text.trim()).map_err(|_| "That isn’t a theme in JSON.")?;
    if !readable(&palette) {
        return Err("Its text doesn’t have enough contrast to read.");
    }
    if preferences.custom.len() >= MAX_CUSTOM {
        return Err("Delete a custom theme to make room for another.");
    }
    let base: String = palette.name.trim().chars().take(50).collect();
    let base = if base.is_empty() {
        "Imported theme".to_owned()
    } else {
        base
    };
    let taken = |name: &str| {
        presets()
            .iter()
            .chain(&preferences.custom)
            .any(|other| other.name.eq_ignore_ascii_case(name))
    };
    let mut name = base.clone();
    let mut number = 2;
    while taken(&name) {
        name = format!("{base} {number}");
        number += 1;
    }
    palette.name = name.clone();
    preferences.custom.push(palette);
    Ok(name)
}

/// A grid of small previews, one per theme, in the version the current mode shows.
/// Returns the name of the clicked theme.
fn theme_tiles(
    ui: &mut Ui,
    salt: &str,
    palettes: &[Palette],
    selected: &str,
    dark: bool,
) -> Option<String> {
    let colors = theme::colors(ui.ctx());
    let width = ui.available_width();
    let gap = 10.0;
    let columns = (((width + gap) / (96.0 + gap)).floor() as usize).max(1);
    let tile = (width - gap * (columns as f32 - 1.0)) / columns as f32;
    let height = tile * 0.5 + 24.0;
    let mut clicked = None;
    for row in palettes.chunks(columns) {
        let (area, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        for (column, palette) in row.iter().enumerate() {
            let rect = Rect::from_min_size(
                pos2(area.left() + column as f32 * (tile + gap), area.top()),
                vec2(tile, height),
            );
            let response = ui.interact(
                rect,
                ui.scope_id().with((salt, &palette.name)),
                Sense::click(),
            );
            theme::follow_focus(&response);
            let on = palette.name == selected;
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &palette.name)
            });
            let look = palette.colors(dark);
            let picture = Rect::from_min_size(rect.min, vec2(tile, tile * 0.5));
            let painter = ui.painter();
            painter.rect_filled(picture, CornerRadius::same(8), look.bg);
            let side = Rect::from_min_max(
                picture.min,
                pos2(picture.left() + picture.width() * 0.28, picture.bottom()),
            );
            painter.rect_filled(
                side,
                CornerRadius {
                    nw: 8,
                    sw: 8,
                    ne: 0,
                    se: 0,
                },
                look.sidebar,
            );
            let bar = Rect::from_min_max(
                pos2(side.right(), picture.bottom() - picture.height() * 0.22),
                picture.max,
            );
            painter.rect_filled(
                bar,
                CornerRadius {
                    se: 8,
                    ..CornerRadius::ZERO
                },
                look.bar,
            );
            let x = side.right() + 8.0;
            for (index, (color, share)) in [(look.text, 0.55), (look.muted, 0.4)]
                .into_iter()
                .enumerate()
            {
                let y = picture.top() + 9.0 + index as f32 * 8.0;
                let line =
                    Rect::from_min_size(pos2(x, y), vec2((picture.right() - x - 8.0) * share, 4.0));
                painter.rect_filled(line, CornerRadius::same(2), color);
            }
            painter.circle_filled(
                pos2(bar.center().x, bar.center().y),
                (bar.height() * 0.32).max(3.0),
                look.accent,
            );
            let ring = if on {
                Stroke::new(2.0, colors.accent_text)
            } else if response.hovered() {
                Stroke::new(1.0, colors.muted)
            } else {
                Stroke::new(1.0, colors.line)
            };
            painter.rect_stroke(
                picture,
                CornerRadius::same(8),
                ring,
                if on {
                    StrokeKind::Outside
                } else {
                    StrokeKind::Inside
                },
            );
            theme::clipped(
                painter,
                pos2(rect.left(), picture.bottom() + 5.0),
                &palette.name,
                if on {
                    strong(Size::SMALL)
                } else {
                    regular(Size::SMALL)
                },
                if on { colors.text } else { colors.muted },
                tile,
            );
            theme::focus_ring(ui, &response, picture, CornerRadius::same(8));
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(&palette.name)
                .clicked()
            {
                clicked = Some(palette.name.clone());
            }
        }
        ui.add_space(gap);
    }
    clicked
}

/// A miniature of the player in the given colours, drawn at its own reduced sizes.
fn preview(ui: &mut Ui, colors: Colors) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 132.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let bar = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 34.0), rect.max);
    let rail = (rect.width() * 0.26).clamp(96.0, 116.0);
    let side = Rect::from_min_max(rect.min, pos2(rect.left() + rail, bar.top()));
    let corner = |nw, ne, sw, se| CornerRadius { nw, ne, sw, se };
    painter.rect_filled(rect, CornerRadius::same(10), colors.bg);
    painter.rect_filled(side, corner(10, 0, 0, 0), colors.sidebar);
    painter.rect_filled(bar, corner(0, 0, 10, 10), colors.bar);

    let mark = Rect::from_min_size(side.min + vec2(9.0, 5.0), Vec2::splat(16.0));
    theme::paint_brand_mark(&painter, mark, colors);
    painter.text(
        pos2(mark.right() + 5.0, mark.center().y),
        Align2::LEFT_CENTER,
        APP_NAME,
        strong(10.0),
        colors.text,
    );

    for (index, (icon, label)) in [
        (Icon::Note, "Songs"),
        (Icon::Album, "Albums"),
        (Icon::Artist, "Artists"),
    ]
    .into_iter()
    .enumerate()
    {
        let item = Rect::from_min_size(
            pos2(side.left() + 8.0, side.top() + 25.0 + index as f32 * 22.0),
            vec2(side.width() - 16.0, 21.0),
        );
        let selected = index == 1;
        if selected {
            painter.rect_filled(item, CornerRadius::same(5), colors.surface_hi);
        }
        theme::paint_icon(
            &painter,
            Rect::from_center_size(pos2(item.left() + 13.0, item.center().y), Vec2::splat(11.0)),
            icon,
            if selected {
                colors.accent_text
            } else {
                colors.muted
            },
        );
        painter.text(
            pos2(item.left() + 26.0, item.center().y),
            Align2::LEFT_CENTER,
            label,
            if selected {
                strong(11.0)
            } else {
                regular(11.0)
            },
            if selected { colors.text } else { colors.muted },
        );
    }

    let left = side.right() + 16.0;
    let right = rect.right() - 16.0;
    painter.text(
        pos2(left, rect.top() + 21.0),
        Align2::LEFT_CENTER,
        "Albums",
        strong(14.0),
        colors.text,
    );
    let pill = Rect::from_min_max(
        pos2(right - 50.0, rect.top() + 11.0),
        pos2(right, rect.top() + 31.0),
    );
    painter.rect_filled(pill, CornerRadius::same(10), colors.accent);
    painter.text(
        pill.center(),
        Align2::CENTER_CENTER,
        "Play",
        strong(10.5),
        colors.on_accent,
    );
    let tiles = if right - left >= 260.0 { 2 } else { 1 };
    let width = (right - left - 10.0 * (tiles - 1) as f32) / tiles as f32;
    let albums = ["Album title", "Another album"];
    for (index, title) in albums.into_iter().take(tiles).enumerate() {
        let tile = Rect::from_min_size(
            pos2(left + index as f32 * (width + 10.0), rect.top() + 41.0),
            vec2(width, 48.0),
        );
        painter.rect_filled(tile, CornerRadius::same(6), colors.surface);
        let cover = Rect::from_min_size(tile.min + vec2(6.0, 6.0), Vec2::splat(36.0));
        theme::cover_placeholder(&painter, cover, 4, colors);
        let x = cover.right() + 8.0;
        let text = |y: f32, text: &str, font, color| {
            painter.text(
                pos2(x, tile.top() + y),
                Align2::LEFT_CENTER,
                text,
                font,
                color,
            );
        };
        text(12.0, title, strong(10.5), colors.text);
        text(24.5, "Artist name", regular(10.0), colors.accent_text);
        text(36.5, "2024 · 10 songs", regular(9.5), colors.faint);
    }

    let middle = bar.center().y;
    let cover = Rect::from_center_size(pos2(bar.left() + 21.0, middle), Vec2::splat(22.0));
    theme::cover_placeholder(&painter, cover, 3, colors);
    painter.text(
        pos2(cover.right() + 8.0, middle - 5.5),
        Align2::LEFT_CENTER,
        "Track title",
        strong(10.5),
        colors.text,
    );
    painter.text(
        pos2(cover.right() + 8.0, middle + 6.5),
        Align2::LEFT_CENTER,
        "Artist name",
        regular(9.5),
        colors.muted,
    );
    let play = pos2(rect.center().x, middle);
    painter.circle_filled(play, 10.0, colors.play);
    theme::paint_icon(
        &painter,
        Rect::from_center_size(play + vec2(0.8, 0.0), Vec2::splat(8.5)),
        Icon::Play,
        theme::control_ink(colors.bar, colors.play),
    );
    let track = Rect::from_min_max(pos2(play.x + 28.0, middle - 1.5), pos2(right, middle + 1.5));
    painter.rect_filled(track, CornerRadius::same(2), colors.line);
    let played = Rect::from_min_max(
        track.min,
        pos2(track.left() + track.width() * 0.4, track.bottom()),
    );
    painter.rect_filled(
        played,
        CornerRadius::same(2),
        colors.text.gamma_multiply(0.85),
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0, colors.line),
        StrokeKind::Inside,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bundled_theme_keeps_its_text_readable() {
        for palette in presets() {
            for dark in [false, true] {
                let colors = palette.colors(dark);
                for (name, text, surface) in [
                    ("secondary", colors.muted, colors.bg),
                    ("subtle", colors.faint, colors.bg),
                    ("accent", colors.accent_text, colors.bg),
                    ("accent", colors.accent_text, colors.sidebar),
                    ("accent", colors.accent_text, colors.bar),
                    ("accent", colors.accent_text, colors.surface),
                    ("button", colors.on_accent, colors.accent),
                    ("hovered button", colors.on_accent, colors.accent_hi),
                    ("error", colors.error, colors.bg),
                    ("error", colors.error, colors.sidebar),
                    ("error", colors.error, colors.bar),
                    ("error", colors.error, colors.surface),
                    ("warning", colors.warn, colors.bg),
                    ("warning", colors.warn, colors.sidebar),
                    ("warning", colors.warn, colors.bar),
                    ("warning", colors.warn, colors.surface),
                ] {
                    let contrast = theme::contrast(text, surface);
                    assert!(
                        contrast >= 4.5,
                        "{} {} {name} text: {contrast:.2}",
                        palette.name,
                        if dark { "dark" } else { "light" }
                    );
                }
            }
        }
    }

    /// The dialog in a window of its own, driven by pointer events.
    struct Dialog {
        ctx: egui::Context,
        window: SettingsWindow,
        preferences: Preferences,
        state: SettingsState<'static>,
    }

    impl Dialog {
        fn new(section: Section, signed_in: bool) -> Self {
            let ctx = egui::Context::default();
            theme::install(&ctx);
            ctx.enable_accesskit();
            let preferences = Preferences::default();
            preferences.apply(&ctx);
            let mut window = SettingsWindow::default();
            window.open(section);
            Self {
                ctx,
                window,
                preferences,
                state: SettingsState {
                    updates: None,
                    automatic_updates: true,
                    ignore_the: true,
                    quality: Quality::Original,
                    premium: true,
                    gapless: false,
                    report_plays: false,
                    can_report_plays: signed_in,
                    lyrics: false,
                    background_info: false,
                    shared_genres_only: false,
                    signed_in,
                    playlist_edits: false,
                    loading: false,
                    library_error: None,
                    library: signed_in.then_some([1200, 90, 4]),
                    output: Some("Speakers"),
                    audio_error: None,
                    devices: &[],
                    chosen_output: None,
                },
            }
        }

        /// Draws one frame and returns its actions and every named widget.
        fn frame(&mut self, events: Vec<egui::Event>) -> (Vec<Action>, Vec<(String, Rect)>) {
            self.frame_at(vec2(1200.0, 780.0), events)
        }

        fn frame_at(
            &mut self,
            size: Vec2,
            events: Vec<egui::Event>,
        ) -> (Vec<Action>, Vec<(String, Rect)>) {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
                events,
                ..Default::default()
            };
            let mut actions = Vec::new();
            let mut output = self.ctx.run_pass(input, |ctx| {
                let state = SettingsState { ..self.state };
                self.window
                    .show(ctx, &mut self.preferences, state, &mut actions);
            });
            // Nothing paints these frames, so the font atlas has nowhere to go.
            output.textures_delta.clear();
            let mut widgets: Vec<_> = output
                .platform_output
                .accesskit_update
                .into_iter()
                .flat_map(|update| update.nodes)
                .filter_map(|(_, node)| {
                    let bounds = node.bounds()?;
                    let rect = Rect::from_min_max(
                        pos2(bounds.x0 as f32, bounds.y0 as f32),
                        pos2(bounds.x1 as f32, bounds.y1 as f32),
                    );
                    // Plain text reports itself as a value, controls as a label.
                    let control = node.label().is_some();
                    Some((control, node.label().or(node.value())?.to_owned(), rect))
                })
                .collect();
            // Controls come first, so a click finds a switch before the row title that names it.
            widgets.sort_by_key(|(control, ..)| !control);
            let widgets = widgets
                .into_iter()
                .map(|(_, name, rect)| (name, rect))
                .collect();
            (actions, widgets)
        }

        fn labels(&mut self) -> Vec<String> {
            self.frame(Vec::new());
            let (_, widgets) = self.frame(Vec::new());
            widgets.into_iter().map(|(label, _)| label).collect()
        }

        /// Scrolls the dialog's content down by `by` points, as a trackpad would.
        fn scroll(&mut self, by: f32) {
            let pos = pos2(700.0, 400.0);
            self.frame(vec![egui::Event::PointerMoved(pos)]);
            self.frame(vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -by),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            }]);
            for _ in 0..40 {
                self.frame(Vec::new());
            }
        }

        fn click(&mut self, label: &str) -> Vec<Action> {
            // Rows settle on their control's width after the first frame.
            self.frame(Vec::new());
            let (_, widgets) = self.frame(Vec::new());
            let pos = widgets
                .iter()
                .find(|(name, _)| name == label)
                .unwrap_or_else(|| panic!("nothing is labelled {label:?}"))
                .1
                .center();
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![egui::Event::PointerMoved(pos)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]).0
        }
    }

    #[test]
    fn settings_keep_the_same_bounds_across_sections() {
        for size in [vec2(1200.0, 780.0), vec2(820.0, 540.0)] {
            let mut dialog = Dialog::new(Section::Playback, true);
            let area = |dialog: &Dialog| {
                dialog
                    .ctx
                    .memory(|m| m.area_rect(egui::Id::unique("settings")))
                    .unwrap()
            };
            dialog.frame_at(size, Vec::new());
            dialog.frame_at(size, Vec::new());
            let expected = area(&dialog);
            assert!(Rect::from_min_size(pos2(0.0, 0.0), size).contains_rect(expected));
            for section in Section::ALL {
                dialog.window.open(section);
                dialog.frame_at(size, Vec::new());
                dialog.frame_at(size, Vec::new());
                assert_eq!(area(&dialog), expected, "{}", section.label());
            }
        }
    }

    #[test]
    fn discovery_settings_space_the_key_form_and_keep_the_switch_clickable() {
        let mut dialog = Dialog::new(Section::Discovery, true);
        dialog.window.lastfm_configured = Some(false);
        dialog.frame(Vec::new());
        let (_, widgets) = dialog.frame(Vec::new());
        let bounds = |prefix: &str| {
            widgets
                .iter()
                .find(|(name, _)| name.starts_with(prefix))
                .unwrap()
                .1
        };
        let caption = bounds("LAST.FM PRO");
        let text = bounds("Save your API key");
        let button = bounds("Save key");
        assert!(text.top() - caption.bottom() >= 18.0);
        // Space for the key field and the gaps on either side of it.
        assert!(button.top() - text.bottom() >= 38.0);
        assert!(matches!(
            dialog.click("Background from TheAudioDB")[..],
            [Action::SetBackground(true)]
        ));
    }

    #[test]
    fn playback_controls_report_their_actions() {
        let mut dialog = Dialog::new(Section::Playback, true);
        let actions = dialog.click("Gapless playback");
        assert!(matches!(actions[..], [Action::ToggleGapless]));
        let actions = dialog.click("Reconnect");
        assert!(matches!(actions[..], [Action::RecoverOutput]));
        assert!(dialog.labels().iter().any(|label| label == "Speakers"));
    }

    #[test]
    fn account_shows_the_library_error_and_allows_a_retry() {
        let mut dialog = Dialog::new(Section::Account, true);
        dialog.state.library = None;
        dialog.state.loading = true;
        assert!(dialog.labels().iter().any(|label| label == "Loading…"));

        dialog.state.loading = false;
        dialog.state.library_error = Some(&Failure::Network);
        let labels = dialog.labels();
        assert!(!labels.iter().any(|label| label == "Loading…"));
        assert!(labels.contains(&Failure::Network.to_string()));
        assert!(matches!(dialog.click("Reload")[..], [Action::Reload]));

        dialog.state.loading = true;
        let labels = dialog.labels();
        assert!(labels.iter().any(|label| label == "Loading…"));
        assert!(!labels.contains(&Failure::Network.to_string()));
    }

    #[test]
    fn only_the_focused_confirmation_button_has_a_focus_ring() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let draw = || {
            let mut buttons = Vec::new();
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                buttons.push(theme::button(ui, "Sign out", Tone::Danger));
                buttons.push(theme::button(ui, "Cancel", Tone::Plain));
            });
            output.textures_delta.clear();
            let rings: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect) if rect.stroke_kind == StrokeKind::Outside => {
                        Some(rect.rect)
                    }
                    _ => None,
                })
                .collect();
            (buttons, rings)
        };
        let (buttons, rings) = draw();
        assert!(rings.is_empty());
        for button in buttons {
            button.request_focus();
            assert_eq!(draw().1, [button.rect.expand(theme::FOCUS_OFFSET)]);
        }
    }

    #[test]
    fn signing_out_asks_first() {
        let mut dialog = Dialog::new(Section::Account, true);
        assert!(dialog.click("Sign out…").is_empty());
        assert!(dialog.window.open);
        assert!(dialog.click("Cancel").is_empty());
        assert!(dialog.click("Sign out…").is_empty());
        let actions = dialog.click("Sign out");
        assert!(matches!(actions[..], [Action::SignOut]));
        assert!(!dialog.window.open);
    }

    #[test]
    fn the_rail_switches_sections_and_close_dismisses() {
        let mut dialog = Dialog::new(Section::Playback, true);
        dialog.click("Shortcuts");
        assert!(dialog.window.section == Section::Shortcuts);
        dialog.click("Account");
        assert!(dialog.window.section == Section::Account);
        dialog.click("Close settings");
        assert!(!dialog.window.open);
    }

    #[test]
    fn signed_out_settings_have_no_account_section() {
        let mut dialog = Dialog::new(Section::Account, false);
        let labels = dialog.labels();
        assert!(dialog.window.section == Section::Playback);
        assert!(!labels.iter().any(|label| label == "Account"));
        assert!(labels.iter().any(|label| label == "Appearance"));
    }

    #[test]
    fn hex_values_read_with_or_without_a_hash() {
        assert_eq!(parse_hex("#a5b0ff"), Some([0xa5, 0xb0, 0xff]));
        assert_eq!(parse_hex(" A5B0FF "), Some([0xa5, 0xb0, 0xff]));
        assert_eq!(parse_hex("#a5b0f"), None);
        assert_eq!(parse_hex("#zzzzzz"), None);
        assert_eq!(hex([0xa5, 0xb0, 0xff]), "#a5b0ff");
    }

    #[test]
    fn exported_themes_import_under_a_free_name() {
        let mut preferences = Preferences::default();
        let json = serde_json::to_string(&presets()[0]).unwrap();
        let name = import_theme(&json, &mut preferences).unwrap();
        assert_eq!(name, format!("{} 2", presets()[0].name));
        assert_eq!(
            import_theme(&json, &mut preferences).unwrap(),
            format!("{} 3", presets()[0].name)
        );
        assert_eq!(preferences.custom.len(), 2);
        assert!(import_theme("not json", &mut preferences).is_err());
        let mut unreadable = presets()[0].clone();
        unreadable.dark.text = unreadable.dark.bg;
        let json = serde_json::to_string(&unreadable).unwrap();
        assert!(import_theme(&json, &mut preferences).is_err());
    }

    #[test]
    fn duplicating_a_theme_opens_the_editor_and_cancel_returns() {
        let mut dialog = Dialog::new(Section::Appearance, true);
        // The theme actions sit under the theme tiles.
        dialog.scroll(2000.0);
        dialog.click("Duplicate");
        assert!(dialog.window.draft.is_some());
        assert!(dialog.labels().iter().any(|label| label == "Background"));
        dialog.click("Cancel");
        assert!(dialog.window.draft.is_none());
        assert!(dialog.window.open);
        assert!(dialog.preferences.custom.is_empty());
    }

    fn with_updates(mut dialog: Dialog, updates: super::super::updates::Updates) -> Dialog {
        dialog.state.updates = Some(Box::leak(Box::new(updates)));
        dialog
    }

    #[test]
    fn the_update_row_checks_on_request_and_the_switch_turns_checks_off() {
        let updates = super::super::updates::Updates::new(None);
        let mut dialog = with_updates(Dialog::new(Section::About, true), updates);
        let labels = dialog.labels();
        assert!(labels.iter().any(|label| label == "Not checked yet"));
        assert!(labels.iter().any(|label| label == "PROJECT"));
        let actions = dialog.click("Check now");
        assert!(matches!(actions[..], [Action::CheckUpdates]));
        let actions = dialog.click("Check automatically");
        assert!(matches!(actions[..], [Action::SetAutomaticUpdates(false)]));
    }

    #[test]
    fn a_failed_check_shows_the_reason_and_offers_to_try_again() {
        let mut updates = super::super::updates::Updates::new(None);
        updates.error = Some("Could not reach GitHub".into());
        let mut dialog = with_updates(Dialog::new(Section::About, true), updates);
        let labels = dialog.labels();
        assert!(
            labels
                .iter()
                .any(|label| label == "Could not check for updates")
        );
        assert!(labels.iter().any(|label| label == "Could not reach GitHub"));
        let actions = dialog.click("Try again");
        assert!(matches!(actions[..], [Action::CheckUpdates]));
    }

    #[test]
    fn a_running_check_says_so_and_offers_no_buttons() {
        let mut updates = super::super::updates::Updates::new(None);
        updates.phase = super::super::updates::Phase::Checking;
        let mut dialog = with_updates(Dialog::new(Section::About, true), updates);
        let labels = dialog.labels();
        assert!(labels.iter().any(|label| label == "Checking for updates…"));
        assert!(!labels.iter().any(|label| label == "Check now"));
    }

    #[test]
    fn ages_read_naturally() {
        assert_eq!(ago(20), "just now");
        assert_eq!(ago(60), "1 minute ago");
        assert_eq!(ago(3 * 3_600 + 5), "3 hours ago");
        assert_eq!(ago(86_400), "1 day ago");
        assert_eq!(ago(9 * 86_400), "9 days ago");
    }

    #[test]
    fn release_notes_lose_markdown_and_stop_at_the_download_instructions() {
        let markdown = "## What's new\n\n\
            - **Mini player.** Press `Esc` to return.\n\
            * See the [changelog](https://example.com/CHANGELOG.md) [for more].\n\
            ---\n\
            Thanks to __everyone__.\n\n\
            ## Downloads\n\n\
            Choose an archive below.\n";
        assert_eq!(
            note_lines(markdown),
            [
                Note::Heading("What's new".into()),
                Note::Bullet {
                    lead: "Mini player.".into(),
                    text: "Press Esc to return.".into(),
                },
                Note::Bullet {
                    lead: String::new(),
                    text: "See the changelog [for more].".into(),
                },
                Note::Text("Thanks to everyone.".into()),
            ]
        );
        assert!(note_lines("## Downloads\nChoose one.").is_empty());
        assert!(note_lines("## Only a heading").is_empty());
    }

    #[test]
    fn free_accounts_show_128_kbps_even_with_a_saved_premium_quality() {
        let mut state = SettingsState {
            updates: None,
            automatic_updates: true,
            ignore_the: true,
            quality: Quality::Original,
            premium: false,
            gapless: false,
            report_plays: false,
            can_report_plays: false,
            lyrics: false,
            background_info: false,
            shared_genres_only: false,
            signed_in: true,
            playlist_edits: false,
            loading: false,
            library_error: None,
            library: None,
            output: None,
            audio_error: None,
            devices: &[],
            chosen_output: None,
        };
        assert_eq!(state.active_quality(), Quality::K128);
        state.premium = true;
        assert_eq!(state.active_quality(), Quality::Original);
    }

    #[test]
    fn old_preferences_restore_the_original_palette() {
        let prefs: Preferences = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs.current().name, "Lite");
        assert_eq!(
            prefs.current().colors(true).bg,
            egui::Color32::from_rgb(16, 20, 30)
        );
        assert_eq!(presets().len(), 18);
        for name in [
            "Forest",
            "Ocean",
            "Warm",
            "iBroadcast inspired",
            "Apple Music Classic",
            "Amber",
        ] {
            assert!(
                presets().iter().any(|palette| palette.name == name),
                "{name}"
            );
        }
    }

    #[test]
    fn custom_theme_round_trip_and_unique_names() {
        let mut prefs = Preferences::default();
        let mut draft = Draft {
            palette: presets()[0].clone(),
            index: None,
            dark: true,
        };
        assert!(!prefs.can_save(&draft));
        draft.palette.name = "My theme".into();
        draft.palette.dark.bg = [20, 30, 40];
        assert!(prefs.can_save(&draft));
        prefs.save_draft(draft);
        let encoded = serde_json::to_string(&prefs).unwrap();
        let decoded: Preferences = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.current().name, "My theme");
        assert_eq!(
            decoded.current().colors(true).bg,
            egui::Color32::from_rgb(20, 30, 40)
        );
    }

    #[test]
    fn selecting_a_theme_updates_both_mode_styles() {
        let ctx = egui::Context::default();
        let prefs = Preferences {
            mode: Mode::Light,
            selected: "Nord".into(),
            ..Preferences::default()
        };
        prefs.apply(&ctx);
        assert_eq!(ctx.theme(), egui::Theme::Light);
        assert_eq!(theme::colors(&ctx).bg, prefs.current().colors(false).bg);
        let dark = ctx.style_of(egui::Theme::Dark);
        assert_eq!(dark.visuals.panel_fill, prefs.current().colors(true).bg);
    }

    #[test]
    fn reduce_motion_follows_the_system_unless_chosen() {
        for system in [false, true] {
            assert_eq!(ReduceMotion::System.resolve(system), system);
            assert!(ReduceMotion::On.resolve(system));
            assert!(!ReduceMotion::Off.resolve(system));
        }
        // Preferences saved before the choice existed follow the system.
        let prefs: Preferences = serde_json::from_str(r#"{"mode":"Light"}"#).unwrap();
        assert_eq!(prefs.reduce_motion, ReduceMotion::System);
        let saved = serde_json::to_string(&Preferences {
            reduce_motion: ReduceMotion::On,
            ..Preferences::default()
        })
        .unwrap();
        let prefs: Preferences = serde_json::from_str(&saved).unwrap();
        assert_eq!(prefs.reduce_motion, ReduceMotion::On);
    }

    #[test]
    fn reduced_motion_stops_egui_animations_in_both_modes_and_restores_them() {
        let ctx = egui::Context::default();
        let mut prefs = Preferences {
            reduce_motion: ReduceMotion::On,
            ..Preferences::default()
        };
        prefs.apply(&ctx);
        assert!(theme::reduced_motion(&ctx));
        for mode in [egui::Theme::Light, egui::Theme::Dark] {
            let style = ctx.style_of(mode);
            assert_eq!(style.animation_time, 0.0);
            assert_eq!(style.scroll_animation, egui::style::ScrollAnimation::none());
        }
        // Changing the theme keeps motion reduced.
        prefs.selected = "Nord".into();
        prefs.apply(&ctx);
        assert_eq!(ctx.style_of(egui::Theme::Dark).animation_time, 0.0);
        prefs.reduce_motion = ReduceMotion::Off;
        prefs.apply_motion(&ctx);
        assert!(!theme::reduced_motion(&ctx));
        let default = egui::Style::default();
        for mode in [egui::Theme::Light, egui::Theme::Dark] {
            let style = ctx.style_of(mode);
            assert_eq!(style.animation_time, default.animation_time);
            assert_eq!(style.scroll_animation, default.scroll_animation);
        }
    }
}
