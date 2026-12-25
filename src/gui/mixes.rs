//! Account-local filters that select songs from the current library.

use std::collections::HashSet;

use eframe::egui::{self, Ui};
use serde::{Deserialize, Serialize};
use tagcast_player::account::fold;

use super::catalog::{Catalog, SongSort};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Mix {
    pub name: String,
    genre: Option<String>,
    start: Option<u32>,
    end: Option<u32>,
    minimum_rating: u8,
}

impl Mix {
    pub fn rules(&self) -> String {
        let mut rules = Vec::new();
        if let Some(genre) = &self.genre {
            rules.push(genre.clone());
        }
        match (self.start, self.end) {
            (Some(start), Some(end)) if start == end => rules.push(start.to_string()),
            (Some(start), Some(end)) => rules.push(format!("{start}–{end}")),
            (Some(start), None) => rules.push(format!("From {start}")),
            (None, Some(end)) => rules.push(format!("Through {end}")),
            (None, None) => {}
        }
        if self.minimum_rating > 0 {
            rules.push(format!("Album rating {}+ stars", self.minimum_rating));
        }
        rules.join(" · ")
    }

    pub fn matching_tracks(&self, catalog: &mut Catalog) -> Vec<usize> {
        let songs = catalog.song_order(SongSort::Artist, false);
        let genres: Option<HashSet<u64>> = self.genre.as_ref().map(|genre| {
            catalog
                .library
                .genres
                .get(genre)
                .into_iter()
                .flatten()
                .copied()
                .collect()
        });
        let filter_year = self.start.is_some() || self.end.is_some();
        songs
            .iter()
            .copied()
            .filter(|&index| {
                let track = catalog.track(index);
                if genres.as_ref().is_some_and(|ids| !ids.contains(&track.id)) {
                    return false;
                }
                let album = catalog.album_of(track);
                let year = if track.year > 0 {
                    track.year
                } else {
                    album.map_or(0, |album| album.year)
                };
                (!filter_year
                    || year > 0
                        && year >= self.start.unwrap_or(0)
                        && year <= self.end.unwrap_or(u32::MAX))
                    && (self.minimum_rating == 0
                        || album.is_some_and(|album| album.rating() >= self.minimum_rating))
            })
            .collect()
    }

    pub fn name_available(&self, existing: &[Self]) -> bool {
        let new_name = fold(&self.name);
        existing.iter().all(|mix| fold(&mix.name) != new_name)
    }
}

/// What is being changed about a saved mix, under its title.
pub(super) enum Edit {
    Rename {
        mix: String,
        name: String,
        /// The field takes the keyboard when it appears.
        focus: bool,
    },
    Delete {
        mix: String,
    },
}

pub(super) enum Change {
    Rename(String),
    Delete,
    Cancel,
}

impl Edit {
    pub fn rename(mix: &str) -> Self {
        Self::Rename {
            mix: mix.into(),
            name: mix.into(),
            focus: true,
        }
    }

    pub fn delete(mix: &str) -> Self {
        Self::Delete { mix: mix.into() }
    }

    pub fn is_for(&self, name: &str) -> bool {
        let (Self::Rename { mix, .. } | Self::Delete { mix }) = self;
        mix == name
    }

    pub fn show(&mut self, ui: &mut Ui, existing: &[Mix]) -> Option<Change> {
        let mut change = None;
        ui.horizontal_wrapped(|ui| match self {
            Self::Rename { mix, name, focus } => {
                let label = ui.label("Name");
                let field = ui
                    .add(
                        egui::TextEdit::singleline(name)
                            .char_limit(80)
                            .desired_width(270.0),
                    )
                    .labelled_by(label.id);
                if std::mem::take(focus) {
                    field.request_focus();
                }
                let result = new_name(name, mix, existing);
                let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let save = ui.add_enabled(result.is_ok(), egui::Button::new("Rename"));
                if (save.clicked() || entered)
                    && let Ok(name) = &result
                {
                    change = Some(Change::Rename(name.clone()));
                }
                let left = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape));
                if ui.button("Cancel").clicked() || left {
                    change = Some(Change::Cancel);
                }
                if let Err(message) = result {
                    ui.weak(message);
                }
            }
            Self::Delete { mix } => {
                ui.label(format!("Delete “{mix}”? Its songs stay in your library."));
                if ui.button("Delete mix").clicked() {
                    change = Some(Change::Delete);
                }
                if ui.button("Cancel").clicked() {
                    change = Some(Change::Cancel);
                }
            }
        });
        change
    }
}

/// `text` as the new name of the mix called `current`, which may keep its name
/// or change only its capitals.
pub(super) fn new_name(
    text: &str,
    current: &str,
    existing: &[Mix],
) -> Result<String, &'static str> {
    let name = text.trim();
    if name.is_empty() {
        return Err("Enter a name for the mix.");
    }
    let taken = existing
        .iter()
        .any(|mix| mix.name != current && fold(&mix.name) == fold(name));
    if taken {
        return Err("A mix with this name already exists.");
    }
    Ok(name.into())
}

#[derive(Default)]
pub(super) struct Draft {
    name: String,
    genre: Option<String>,
    start: String,
    end: String,
    minimum_rating: u8,
}

impl Draft {
    fn mix(&self, existing: &[Mix]) -> Result<Mix, &'static str> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Enter a name for the mix.");
        }
        let start = year(&self.start)?;
        let end = year(&self.end)?;
        if matches!((start, end), (Some(start), Some(end)) if start > end) {
            return Err("The first year must come before or match the last year.");
        }
        if self.genre.is_none() && start.is_none() && end.is_none() && self.minimum_rating == 0 {
            return Err("Choose a genre, year range or minimum album rating.");
        }
        let mix = Mix {
            name: name.into(),
            genre: self.genre.clone(),
            start,
            end,
            minimum_rating: self.minimum_rating,
        };
        if !mix.name_available(existing) {
            return Err("A mix with this name already exists.");
        }
        Ok(mix)
    }

    pub fn show(&mut self, ui: &mut Ui, catalog: &Catalog, existing: &[Mix]) -> Option<Mix> {
        ui.label("Name");
        ui.add(
            egui::TextEdit::singleline(&mut self.name)
                .char_limit(80)
                .desired_width(270.0),
        );
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("mix-genre")
                .selected_text(self.genre.as_deref().unwrap_or("Any genre"))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.genre, None, "Any genre");
                    for genre in catalog.library.genres.keys() {
                        if ui
                            .selectable_label(self.genre.as_ref() == Some(genre), genre)
                            .clicked()
                        {
                            self.genre = Some(genre.clone());
                        }
                    }
                })
                .response
                .accessible_name("Genre");
            let start = ui.label("From year");
            ui.add(
                egui::TextEdit::singleline(&mut self.start)
                    .char_limit(4)
                    .desired_width(48.0),
            )
            .labelled_by(start.id);
            let end = ui.label("To year");
            ui.add(
                egui::TextEdit::singleline(&mut self.end)
                    .char_limit(4)
                    .desired_width(48.0),
            )
            .labelled_by(end.id);
        });
        ui.add_space(8.0);
        egui::ComboBox::from_id_salt("mix-album-rating")
            .selected_text(rating_label(self.minimum_rating))
            .show_ui(ui, |ui| {
                for rating in 0..=5 {
                    ui.selectable_value(&mut self.minimum_rating, rating, rating_label(rating));
                }
            })
            .response
            .accessible_name("Album rating");
        ui.add_space(8.0);
        let result = self.mix(existing);
        let button = ui.add_enabled(result.is_ok(), egui::Button::new("Save mix"));
        if let Err(message) = result.as_ref() {
            button.on_disabled_hover_text(*message);
            if !self.name.trim().is_empty() {
                ui.weak(*message);
            }
            return None;
        }
        button.clicked().then(|| result.unwrap())
    }
}

fn rating_label(rating: u8) -> String {
    match rating {
        0 => "Any album rating".into(),
        1 => "Album rating: 1+ star".into(),
        _ => format!("Album rating: {rating}+ stars"),
    }
}

fn year(text: &str) -> Result<Option<u32>, &'static str> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    text.trim()
        .parse::<u32>()
        .ok()
        .filter(|year| (1..=9999).contains(year))
        .map(Some)
        .ok_or("Enter a year from 1 to 9999 or leave the field empty.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tagcast_player::account::Library;

    #[test]
    fn a_saved_mix_reapplies_rules_to_the_current_library() {
        let mut library = json!({"library": {
            "artists": {"1":{"name":"Example"}},
            "albums": {
                "10":{"name":"Four stars","artist_id":1,"year":1982,"rating":4,"tracks":[1,2,3]},
                "20":{"name":"Three stars","artist_id":1,"year":1982,"rating":3,"tracks":[4]}
            },
            "tracks": {
                "1":{"title":"Match","album_id":10,"artist_id":1,"genre":"Jazz","file":"/128/a/1"},
                "2":{"title":"Wrong genre","album_id":10,"artist_id":1,"genre":"Rock","file":"/128/a/2"},
                "3":{"title":"Wrong year","album_id":10,"artist_id":1,"year":1992,"genre":"Jazz","file":"/128/a/3"},
                "4":{"title":"Wrong rating","album_id":20,"artist_id":1,"genre":"Jazz","file":"/128/a/4"}
            }
        }});
        let draft = Draft {
            name: "80s jazz".into(),
            genre: Some("Jazz".into()),
            start: "1980".into(),
            end: "1989".into(),
            minimum_rating: 4,
        };
        let mix = draft.mix(&[]).unwrap();
        let saved = serde_json::to_string(&mix).unwrap();
        let mix: Mix = serde_json::from_str(&saved).unwrap();
        let tracks = |fixture: &serde_json::Value| {
            let mut catalog = Catalog::new(Library::parse(fixture).unwrap());
            mix.matching_tracks(&mut catalog)
                .iter()
                .map(|&i| catalog.track(i).id)
                .collect::<Vec<_>>()
        };
        assert_eq!(tracks(&library), [1]);
        library["library"]["albums"]["10"]["tracks"] = json!([1, 2, 3, 5]);
        library["library"]["tracks"]["5"] = json!({"title":"New track","album_id":10,"artist_id":1,"genre":"Jazz","file":"/128/a/5"});
        assert_eq!(tracks(&library), [1, 5]);
        assert!(draft.mix(&[mix]).is_err());
    }

    fn named(name: &str) -> Mix {
        Mix {
            name: name.into(),
            genre: Some("Jazz".into()),
            start: None,
            end: None,
            minimum_rating: 0,
        }
    }

    #[test]
    fn a_mix_takes_any_name_that_no_other_mix_has() {
        let mixes = [named("80s jazz"), named("Évora")];
        let rename = |text| new_name(text, "80s jazz", &mixes);
        assert_eq!(rename("  Late night "), Ok("Late night".into()));
        assert_eq!(rename("80S Jazz"), Ok("80S Jazz".into()));
        assert_eq!(rename("80s jazz"), Ok("80s jazz".into()));
        assert!(rename("evora").is_err());
        assert!(rename("   ").is_err());
    }
}
