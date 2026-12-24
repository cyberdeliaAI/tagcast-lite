//! Sound settings and local AutoEQ preset import.

use eframe::egui::{self, Ui};
use tagcast_player::audio::sound::{self, Preset, Selection, Settings};

use super::{Action, theme};

#[derive(Default)]
pub(super) struct Panel {
    pub settings: Settings,
    import: bool,
    name: String,
    text: String,
    error: Option<String>,
}

impl Panel {
    pub fn draw(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let before = self.settings.clone();
        let colors = theme::colors(ui.ctx());
        let mut settings = before.clone();
        ui.heading("Sound");
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("Use the equalizer");
            theme::toggle(ui, &mut settings.equalizer, "Use the equalizer");
        });
        egui::ComboBox::from_id_salt("equalizer-preset")
            .selected_text(settings.label().to_owned())
            .width(ui.available_width().min(230.0))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut settings.selection, Selection::Custom, "Custom");
                for (index, (name, _)) in sound::BUILT_INS.iter().enumerate() {
                    ui.selectable_value(&mut settings.selection, Selection::BuiltIn(index), *name);
                }
                for (index, preset) in settings.presets.iter().enumerate() {
                    ui.selectable_value(
                        &mut settings.selection,
                        Selection::Imported(index),
                        &preset.name,
                    );
                }
            })
            .response
            .accessible_name("Equalizer preset");
        if let Some(preset) = settings.selected_preset() {
            let (count, preamp) = preset.details();
            ui.weak(format!("{count} filters · {preamp:+.1} dB preamp"));
            if ui.button("Remove preset").clicked()
                && let Selection::Imported(index) = settings.selection
            {
                settings.presets.remove(index);
                settings.selection = Selection::Custom;
            }
        } else {
            let mut gains = settings.band_gains();
            let original = gains;
            for (frequency, gain) in sound::BANDS.into_iter().zip(&mut gains) {
                let name = if frequency >= 1000 {
                    format!("{} kHz", frequency / 1000)
                } else {
                    format!("{frequency} Hz")
                };
                ui.scope(|ui| {
                    ui.spacing_mut().slider_width =
                        (ui.available_width() - 150.0).clamp(40.0, 155.0);
                    ui.add(
                        egui::Slider::new(gain, -12.0..=12.0)
                            .step_by(0.5)
                            .suffix(" dB")
                            .text(name),
                    );
                });
            }
            if gains != original {
                settings.bands = gains;
                settings.selection = Selection::Custom;
            }
        }
        let import = ui.add_enabled(
            settings.presets.len() < sound::MAX_PRESETS,
            egui::Button::new("Import AutoEQ preset…"),
        );
        if import.clicked() {
            self.import = !self.import;
            self.error = None;
        }
        if self.import {
            ui.label("Paste the contents of an AutoEQ ParametricEQ.txt preset.");
            ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .hint_text("Preset name")
                    .char_limit(60),
            );
            ui.add(
                egui::TextEdit::multiline(&mut self.text)
                    .desired_rows(5)
                    .desired_width(ui.available_width())
                    .hint_text("AutoEQ preset")
                    .char_limit(sound::MAX_PRESET_BYTES),
            );
            if ui.button("Import preset").clicked() {
                let name = if self.name.trim().is_empty() {
                    "AutoEQ"
                } else {
                    &self.name
                };
                match Preset::parse(name, &self.text) {
                    Ok(preset) => {
                        settings.selection = Selection::Imported(settings.presets.len());
                        settings.presets.push(preset);
                        settings.equalizer = true;
                        self.close_import();
                    }
                    Err(error) => self.error = Some(error),
                }
            }
            if let Some(error) = &self.error {
                ui.colored_label(colors.warn, error);
            }
        }
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("ReplayGain volume levelling");
            theme::toggle(ui, &mut settings.replay_gain, "ReplayGain volume levelling");
        });
        ui.weak("Uses the loudness values stored by iBroadcast. A limiter protects peaks.");
        if settings.replay_gain {
            ui.add(
                egui::Slider::new(&mut settings.extra_gain, -12.0..=12.0)
                    .step_by(0.5)
                    .suffix(" dB")
                    .text("Extra gain"),
            );
        }
        if settings != before {
            self.settings = settings.clone();
            actions.push(Action::SetSound(settings));
        }
    }

    pub fn close_import(&mut self) {
        self.import = false;
        self.name.clear();
        self.text.clear();
        self.error = None;
    }
}
