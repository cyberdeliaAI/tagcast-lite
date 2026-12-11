//! Optional stereo equalizer and ReplayGain for the native output.

use serde::{Deserialize, Serialize};

pub const BANDS: [u32; 10] = [32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
pub const MAX_PRESETS: usize = 12;
pub const MAX_PRESET_BYTES: usize = 65_536;
const MAX_FILTERS: usize = 20;
const FADE: u16 = 512;
const LIMIT: f64 = 0.966_050_878_99; // -0.3 dBFS

pub const BUILT_INS: [(&str, [f64; BANDS.len()]); 6] = [
    ("Flat", [0.0; 10]),
    (
        "Bass boost",
        [3.0, 4.0, 3.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    ),
    (
        "Bass reduction",
        [-4.0, -4.0, -3.0, -1.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    ),
    (
        "Warm",
        [0.0, 1.0, 2.0, 2.0, 1.0, 0.0, 0.0, -0.5, -1.5, -1.5],
    ),
    (
        "Vocal clarity",
        [-2.0, -2.0, -1.5, -1.0, 0.0, 1.0, 2.0, 2.0, 0.5, 0.0],
    ),
    (
        "Bright",
        [0.0, 0.0, 0.0, -0.5, -0.5, 0.0, 0.5, 1.5, 2.5, 2.0],
    ),
];

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub enum Selection {
    #[default]
    Custom,
    BuiltIn(usize),
    Imported(usize),
}

#[derive(Clone, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub equalizer: bool,
    pub replay_gain: bool,
    pub extra_gain: f64,
    pub selection: Selection,
    pub bands: [f64; BANDS.len()],
    pub presets: Vec<Preset>,
}

impl Settings {
    pub fn band_gains(&self) -> [f64; BANDS.len()] {
        if let Selection::BuiltIn(index) = self.selection
            && let Some((_, bands)) = BUILT_INS.get(index)
        {
            return *bands;
        }
        self.bands
    }

    pub fn label(&self) -> &str {
        match self.selection {
            Selection::Custom => "Custom",
            Selection::BuiltIn(index) => BUILT_INS.get(index).map_or("Custom", |(name, _)| name),
            Selection::Imported(index) => self
                .presets
                .get(index)
                .map_or("Custom", |p| p.name.as_str()),
        }
    }

    pub fn selected_preset(&self) -> Option<&Preset> {
        match self.selection {
            Selection::Imported(index) => self.presets.get(index),
            _ => None,
        }
    }

    pub fn validate(&mut self) {
        self.presets.retain(Preset::valid);
        self.presets.truncate(MAX_PRESETS);
        match self.selection {
            Selection::BuiltIn(index) if index >= BUILT_INS.len() => {
                self.selection = Selection::Custom
            }
            Selection::Imported(index) if index >= self.presets.len() => {
                self.selection = Selection::Custom
            }
            _ => {}
        }
        for band in &mut self.bands {
            if !(-12.0..=12.0).contains(band) {
                *band = 0.0;
            }
        }
        if !(-12.0..=12.0).contains(&self.extra_gain) {
            self.extra_gain = 0.0;
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    preamp: f64,
    filters: Vec<Filter>,
}

impl Preset {
    pub fn details(&self) -> (usize, f64) {
        (self.filters.len(), self.preamp)
    }

    fn valid(&self) -> bool {
        !self.name.trim().is_empty()
            && self.name.chars().count() <= 60
            && (-30.0..=30.0).contains(&self.preamp)
            && (1..=MAX_FILTERS).contains(&self.filters.len())
            && self.filters.iter().all(Filter::valid)
    }

    pub fn parse(name: &str, text: &str) -> Result<Self, String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 60 {
            return Err("Enter a preset name of 1–60 characters.".into());
        }
        if text.len() > MAX_PRESET_BYTES {
            return Err("The preset is larger than 64 KiB.".into());
        }
        let mut preamp = None;
        let mut filters = Vec::new();
        let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
        for (index, line) in text.split(['\r', '\n']).enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let bad_line = || format!("Check the preset on line {}.", index + 1);
            let (label, values) = line.split_once(':').ok_or_else(bad_line)?;
            let label = label.trim().to_ascii_lowercase();
            let values = values.to_ascii_lowercase();
            let words: Vec<_> = values.split_whitespace().collect();
            if label == "preamp" && preamp.is_none() {
                let db = match words.as_slice() {
                    [number] | [number, "db"] => number.parse::<f64>().ok(),
                    _ => None,
                }
                .filter(|db| (-30.0..=30.0).contains(db))
                .ok_or_else(bad_line)?;
                preamp = Some(db);
            } else if let Some(number) = label.strip_prefix("filter")
                && (number.trim().is_empty() || number.trim().bytes().all(|c| c.is_ascii_digit()))
            {
                if words.first() == Some(&"off") {
                    continue;
                }
                let filter = Filter::parse(&words)
                    .filter(Filter::valid)
                    .ok_or_else(bad_line)?;
                if filters.len() == MAX_FILTERS {
                    return Err("A preset can contain up to 20 enabled filters.".into());
                }
                filters.push(filter);
            } else {
                return Err(bad_line());
            }
        }
        if filters.is_empty() {
            return Err("The preset needs at least one enabled filter.".into());
        }
        Ok(Self {
            name: name.into(),
            preamp: preamp.unwrap_or(0.0),
            filters,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
enum Kind {
    Peak,
    LowShelf,
    HighShelf,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
struct Filter {
    kind: Kind,
    frequency: f64,
    gain: f64,
    q: f64,
}

impl Filter {
    fn valid(&self) -> bool {
        (10.0..=24_000.0).contains(&self.frequency)
            && (-30.0..=30.0).contains(&self.gain)
            && (0.05..=20.0).contains(&self.q)
    }

    fn parse(words: &[&str]) -> Option<Self> {
        let [
            "on",
            kind,
            "fc",
            frequency,
            "hz",
            "gain",
            gain,
            "db",
            q @ ..,
        ] = words
        else {
            return None;
        };
        let kind = match *kind {
            "pk" => Kind::Peak,
            "lsc" => Kind::LowShelf,
            "hsc" => Kind::HighShelf,
            _ => return None,
        };
        let q = match q {
            ["q", q] => q.parse().ok()?,
            [] if kind != Kind::Peak => 0.71,
            _ => return None,
        };
        Some(Self {
            kind,
            frequency: frequency.parse().ok()?,
            gain: gain.parse().ok()?,
            q,
        })
    }

    fn coefficients(self, rate: f64) -> [f64; 5] {
        let w = std::f64::consts::TAU * self.frequency / rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * self.q);
        let a = 10.0_f64.powf(self.gain / 40.0);
        let (b0, b1, b2, a0, a1, a2) = match self.kind {
            Kind::Peak => (
                1.0 + alpha * a,
                -2.0 * cos,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos,
                1.0 - alpha / a,
            ),
            kind => {
                let root = 2.0 * a.sqrt() * alpha;
                let sign = if kind == Kind::LowShelf { 1.0 } else { -1.0 };
                let (sum, diff) = (a + 1.0, a - 1.0);
                (
                    a * (sum - sign * diff * cos + root),
                    sign * 2.0 * a * (diff - sign * sum * cos),
                    a * (sum - sign * diff * cos - root),
                    sum + sign * diff * cos + root,
                    -sign * 2.0 * (diff + sign * sum * cos),
                    sum + sign * diff * cos - root,
                )
            }
        };
        [b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0]
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Config {
    filters: [[f64; 5]; MAX_FILTERS],
    count: usize,
    preamp: f64,
    replay_gain: bool,
    extra_gain: f64,
    enabled: bool,
}

impl Config {
    pub fn new(settings: &Settings, rate: u32) -> Self {
        let mut config = Self {
            replay_gain: settings.replay_gain,
            extra_gain: settings.extra_gain,
            enabled: settings.equalizer || settings.replay_gain,
            ..Self::default()
        };
        if !settings.equalizer || rate == 0 {
            return config;
        }
        let rate = f64::from(rate);
        if let Some(preset) = settings.selected_preset() {
            for &filter in &preset.filters {
                config.add_filter(filter, rate);
            }
            config.preamp = preset.preamp;
        } else {
            for (frequency, gain) in BANDS.into_iter().zip(settings.band_gains()) {
                config.add_filter(
                    Filter {
                        kind: Kind::Peak,
                        frequency: f64::from(frequency),
                        gain,
                        q: 1.41,
                    },
                    rate,
                );
            }
            let upper = (0.49 * rate).min(20_000.0);
            let peak = (0..=128)
                .map(|i| {
                    let frequency = 20.0 * (upper / 20.0).powf(f64::from(i) / 128.0);
                    config.response_db(std::f64::consts::TAU * frequency / rate)
                })
                .fold(0.0, f64::max);
            config.preamp = -(peak * 10.0).ceil() / 10.0;
        }
        config
    }

    fn add_filter(&mut self, f: Filter, rate: f64) {
        if f.gain != 0.0 && f.frequency < rate * 0.49 && f.valid() && self.count < MAX_FILTERS {
            self.filters[self.count] = f.coefficients(rate);
            self.count += 1;
        }
    }

    fn response_db(&self, w: f64) -> f64 {
        let (s1, c1) = w.sin_cos();
        let (s2, c2) = (2.0 * w).sin_cos();
        self.filters[..self.count]
            .iter()
            .map(|[b0, b1, b2, a1, a2]| {
                let numerator = (b0 + b1 * c1 + b2 * c2).powi(2) + (b1 * s1 + b2 * s2).powi(2);
                let denominator = (1.0 + a1 * c1 + a2 * c2).powi(2) + (a1 * s1 + a2 * s2).powi(2);
                10.0 * (numerator / denominator).log10()
            })
            .sum()
    }

    fn gain(self, replay_gain: Option<f64>) -> f64 {
        let db = self.preamp
            + if self.replay_gain {
                replay_gain.unwrap_or(0.0) + self.extra_gain
            } else {
                0.0
            };
        10.0_f64.powf(db.clamp(-48.0, 24.0) / 20.0)
    }
}

#[derive(Clone, Copy)]
struct Chain {
    config: Config,
    gain: f64,
    target_gain: f64,
    remaining_gain_steps: u16,
    delays: [[[f64; 2]; 2]; MAX_FILTERS],
}

impl Chain {
    fn new(config: Config, replay_gain: Option<f64>) -> Self {
        let gain = config.gain(replay_gain);
        Self {
            config,
            gain,
            target_gain: gain,
            remaining_gain_steps: 0,
            delays: [[[0.0; 2]; 2]; MAX_FILTERS],
        }
    }

    fn set_track(&mut self, gain: Option<f64>) {
        self.target_gain = self.config.gain(gain);
        self.remaining_gain_steps = FADE;
    }

    fn frame(&mut self, input: [f64; 2]) -> [f64; 2] {
        if self.remaining_gain_steps != 0 {
            self.gain += (self.target_gain - self.gain) / f64::from(self.remaining_gain_steps);
            self.remaining_gain_steps -= 1;
        }
        let mut frame = input.map(|v| v * self.gain);
        for ([b0, b1, b2, a1, a2], delays) in self.config.filters[..self.config.count]
            .iter()
            .zip(&mut self.delays)
        {
            for (sample, [z1, z2]) in frame.iter_mut().zip(delays) {
                let out = b0 * *sample + *z1;
                *z1 = b1 * *sample - a1 * out + *z2;
                *z2 = b2 * *sample - a2 * out;
                *sample = out;
            }
        }
        frame
    }
}

pub(super) struct Processor {
    chain: Chain,
    previous: Option<Chain>,
    remaining_fade: u16,
    track_gain: Option<f64>,
    limiter: f64,
    release: f64,
}

impl Processor {
    pub fn new(rate: u32) -> Self {
        Self {
            chain: Chain::new(Config::default(), None),
            previous: None,
            remaining_fade: 0,
            track_gain: None,
            limiter: 1.0,
            release: (-1.0 / (0.06 * f64::from(rate.max(1)))).exp(),
        }
    }

    pub fn set(&mut self, config: Config) {
        if self.chain.config != config {
            self.previous = Some(self.chain);
            self.chain = Chain::new(config, self.track_gain);
            self.remaining_fade = FADE;
        }
    }

    pub fn start_track(&mut self, gain: Option<f64>) {
        self.track_gain = gain;
        self.chain = Chain::new(self.chain.config, gain);
        self.previous = None;
        self.remaining_fade = 0;
        self.limiter = 1.0;
    }

    pub fn continue_track(&mut self, gain: Option<f64>) {
        if self.track_gain == gain {
            return;
        }
        self.track_gain = gain;
        self.chain.set_track(gain);
        if let Some(chain) = &mut self.previous {
            chain.set_track(gain);
        }
    }

    pub fn process(&mut self, input: [f32; 2]) -> [f32; 2] {
        if !self.chain.config.enabled && self.previous.is_none() {
            return input;
        }
        let input = input.map(|v| if v.is_finite() { f64::from(v) } else { 0.0 });
        let mut frame = self.chain.frame(input);
        if let Some(chain) = &mut self.previous {
            let old_weight = f64::from(self.remaining_fade) / f64::from(FADE);
            for (sample, old) in frame.iter_mut().zip(chain.frame(input)) {
                *sample = *sample * (1.0 - old_weight) + old * old_weight;
            }
            self.remaining_fade -= 1;
            if self.remaining_fade == 0 {
                self.previous = None;
            }
        }
        // Linked stereo peak limiting without delaying the native playback clock.
        let peak = frame[0].abs().max(frame[1].abs());
        self.limiter = (1.0 - (1.0 - self.limiter) * self.release).min(LIMIT / peak.max(LIMIT));
        frame.map(|sample| (sample * self.limiter) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_samples_pass_through_with_processing_off() {
        let mut processor = Processor::new(48_000);
        processor.start_track(Some(12.0));
        assert_eq!(processor.process([0.75, -0.25]), [0.75, -0.25]);
    }

    #[test]
    fn replay_gain_tracks_the_boundary_and_limits_both_channels() {
        let mut processor = Processor::new(48_000);
        let settings = Settings {
            replay_gain: true,
            ..Settings::default()
        };
        processor.set(Config::new(&settings, 48_000));
        processor.start_track(Some(-6.0));
        let input = [0.9, 0.45];
        let quiet = processor.process(input);
        assert!((quiet[0] - 0.451).abs() < 0.001);
        processor.continue_track(Some(12.0));
        assert!(processor.process(input)[0] < 0.5);
        for _ in 0..FADE {
            let [left, right] = processor.process(input);
            assert!(f64::from(left) <= LIMIT + 1e-7);
            assert!((left - 2.0 * right).abs() < 1e-7);
        }
    }

    #[test]
    fn autoeq_uses_enabled_filters_and_rejects_bad_coefficients() {
        let text = "Preamp: -4 dB\nFilter 1: ON PK Fc 250 Hz Gain 2 dB Q 1.5\nFilter 2: OFF PK Fc 400 Hz Gain 5 dB Q 2\nFilter 3: ON HSC Fc 8000 Hz Gain -1 dB";
        let preset = Preset::parse("Headphones", text).unwrap();
        assert_eq!(preset.details(), (2, -4.0));
        assert!(Preset::parse("Headphones", &text.replace("Q 1.5", "Q NaN")).is_err());
        assert!(Preset::parse("Headphones", &text.replace("HSC", "LP")).is_err());
    }
}
