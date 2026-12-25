use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, MutexGuard, TryLockError, mpsc},
    thread,
    time::{Duration, Instant},
};

use cpal::{
    FromSample, SizedSample, Stream,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use rubato::{
    Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};
use symphonia::{
    core::{
        audio::SampleBuffer,
        codecs::{CODEC_TYPE_FLAC, CODEC_TYPE_NULL, Decoder, DecoderOptions},
        errors::Error as DecodeError,
        formats::{FormatOptions, FormatReader, SeekMode, SeekTo},
        io::MediaSourceStream,
        meta::MetadataOptions,
        probe::Hint,
        units::{Time, TimeBase},
    },
    default::{get_codecs, get_probe},
};

use crate::{
    CancellationToken, Failure, Result,
    transport::{Input, MediaRequest, Quality, Route, open},
};

pub mod sound;

type Frame = [f32; 2];
pub const PLAYBACK_LEVELS: usize = 9;

/// Recent stereo RMS levels, sampled from the PCM sent to the output.
#[derive(Default)]
struct PlaybackMeter {
    levels: [f32; PLAYBACK_LEVELS],
    energy: f32,
    frames: u32,
}

impl PlaybackMeter {
    fn push(&mut self, [left, right]: Frame, window: u32) {
        self.energy += (left * left + right * right) * 0.5;
        self.frames += 1;
        if self.frames >= window {
            let rms = (self.energy / self.frames as f32).sqrt();
            self.levels.rotate_left(1);
            self.levels[PLAYBACK_LEVELS - 1] = if rms.is_finite() { rms.min(1.0) } else { 0.0 };
            self.energy = 0.0;
            self.frames = 0;
        }
    }
}
const TICK: Duration = Duration::from_millis(5);
const CONVERT_BLOCK: usize = 512;
const GAPLESS_LOOKAHEAD_SECONDS: f64 = 25.0;

fn in_gapless_window(duration: Option<f64>, position: f64) -> bool {
    duration.is_some_and(|end| (0.0..=GAPLESS_LOOKAHEAD_SECONDS).contains(&(end - position)))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Idle,
    Buffering,
    Playing,
    Recovering,
    Ended,
    Failed(Failure),
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub position: f64,
    pub duration: Option<f64>,
    pub paused: bool,
    pub phase: Phase,
    pub route: Option<Route>,
    pub note: Option<String>,
    pub first_audio: Option<Instant>,
    pub recoveries: usize,
    pub recovery_cause: Option<Failure>,
    pub listened: f64,
    pub source_rate: Option<u32>,
    /// Bits per sample in the source file, when its format says so (FLAC, WAV).
    pub source_bits: Option<u32>,
    pub device_error: bool,
    pub track_key: u64,
    pub gapless_transition: bool,
    pub playback_levels: [f32; PLAYBACK_LEVELS],
}

/// The names of the audio outputs the system offers, for choosing one.
pub fn output_devices() -> Vec<String> {
    let host = cpal::default_host();
    let mut names: Vec<String> = host
        .output_devices()
        .map(|devices| devices.filter_map(|device| device.name().ok()).collect())
        .unwrap_or_default();
    names.dedup();
    names
}

#[derive(Clone)]
pub struct Output {
    state: Arc<Mutex<OutputState>>,
    pub rate: u32,
    capacity: usize,
    /// The device this output plays through, when the system names it.
    pub device_name: Option<Arc<str>>,
}

struct OutputState {
    epoch: u64,
    frames: VecDeque<Frame>,
    played_frames: u64,
    source_rate: Option<u32>,
    source_bits: Option<u32>,
    track_key: u64,
    boundary: Option<Boundary>,
    gapless_transition: bool,
    position: f64,
    duration: Option<f64>,
    paused: bool,
    phase: Phase,
    route: Option<Route>,
    note: Option<String>,
    first_audio: Option<Instant>,
    recoveries: usize,
    recovery_cause: Option<Failure>,
    volume: f32,
    sound: sound::Processor,
    meter: PlaybackMeter,
    eof: bool,
    priming: bool,
    device_error: bool,
    /// Since when the system reports errors without asking for more audio.
    trouble: Option<Instant>,
    /// The most recent mono samples, kept only while a visualiser shows them.
    scope: Option<VecDeque<f32>>,
}

/// How long the system may stay silent after an error before the output is lost.
/// ALSA also reports hiccups that it recovers from.
const SILENCE_LIMIT: Duration = Duration::from_secs(2);

/// How many recent samples the visualiser gets.
pub const SCOPE: usize = 2048;

struct Boundary {
    key: u64,
    duration: Option<f64>,
    replay_gain: Option<f64>,
    remaining: usize,
}

impl Output {
    pub fn new(rate: u32) -> Self {
        let capacity = (rate / 4) as usize;
        let state = OutputState {
            epoch: 0,
            frames: VecDeque::with_capacity(capacity),
            played_frames: 0,
            source_rate: None,
            source_bits: None,
            track_key: 0,
            boundary: None,
            gapless_transition: false,
            position: 0.0,
            duration: None,
            paused: false,
            phase: Phase::Idle,
            route: None,
            note: None,
            first_audio: None,
            recoveries: 0,
            recovery_cause: None,
            volume: 0.8,
            sound: sound::Processor::new(rate),
            meter: PlaybackMeter::default(),
            eof: false,
            priming: true,
            device_error: false,
            trouble: None,
            scope: None,
        };
        Self {
            state: Arc::new(Mutex::new(state)),
            rate,
            capacity,
            device_name: None,
        }
    }

    /// Starts or stops keeping recent samples for a visualiser. Off, the
    /// audio thread does no extra work.
    pub fn set_scope(&self, on: bool) {
        let mut state = self.state.lock().unwrap();
        if on {
            state
                .scope
                .get_or_insert_with(|| VecDeque::with_capacity(SCOPE));
        } else {
            state.scope = None;
        }
    }

    /// Copies the most recent samples into `out`, oldest first.
    pub fn scope(&self, out: &mut Vec<f32>) {
        out.clear();
        if let Some(scope) = &self.state.lock().unwrap().scope {
            out.extend(scope.iter().copied());
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut state = self.state.lock().unwrap();
        state.device_error |= state
            .trouble
            .is_some_and(|since| since.elapsed() >= SILENCE_LIMIT);
        let phase = if state.device_error {
            Phase::Failed(Failure::Invalid("The audio output became unavailable"))
        } else {
            state.phase.clone()
        };
        Snapshot {
            position: state.position,
            duration: state.duration,
            paused: state.paused,
            phase,
            route: state.route,
            note: state.note.clone(),
            first_audio: state.first_audio,
            recoveries: state.recoveries,
            recovery_cause: state.recovery_cause.clone(),
            listened: state.played_frames as f64 / f64::from(self.rate),
            source_rate: state.source_rate,
            source_bits: state.source_bits,
            device_error: state.device_error,
            track_key: state.track_key,
            gapless_transition: state.gapless_transition,
            playback_levels: state.meter.levels,
        }
    }

    pub fn pause(&self, paused: bool) {
        self.state.lock().unwrap().paused = paused;
    }

    pub fn volume(&self) -> f32 {
        self.state.lock().unwrap().volume
    }

    pub fn set_volume(&self, volume: f32) -> f32 {
        let mut state = self.state.lock().unwrap();
        if volume.is_finite() {
            state.volume = volume.clamp(0.0, 1.0);
        }
        state.volume
    }

    pub fn set_sound(&self, settings: &sound::Settings) {
        let config = sound::Config::new(settings, self.rate);
        self.state.lock().unwrap().sound.set(config);
    }

    pub fn update_replay_gain(&self, key: u64, gain: Option<f64>) {
        let mut state = self.state.lock().unwrap();
        if state.track_key == key {
            state.sound.continue_track(gain);
        }
    }

    pub fn adjust_volume(&self, amount: f32) -> f32 {
        let mut state = self.state.lock().unwrap();
        state.volume = (state.volume + amount).clamp(0.0, 1.0);
        state.volume
    }

    fn reset(
        &self,
        epoch: u64,
        key: u64,
        position: f64,
        paused: bool,
        phase: Phase,
        duration: Option<f64>,
    ) {
        let mut state = self.state.lock().unwrap();
        state.epoch = epoch;
        state.track_key = key;
        state.boundary = None;
        state.gapless_transition = false;
        state.frames.clear();
        state.sound.start_track(None);
        state.meter = PlaybackMeter::default();
        state.played_frames = 0;
        state.source_rate = None;
        state.source_bits = None;
        state.position = position;
        state.duration = duration;
        state.paused = paused;
        state.phase = phase;
        state.route = None;
        state.note = None;
        state.first_audio = None;
        state.recoveries = 0;
        state.recovery_cause = None;
        state.eof = false;
        state.priming = true;
    }

    fn for_epoch(&self, epoch: u64, update: impl FnOnce(&mut OutputState)) {
        let mut state = self.state.lock().unwrap();
        if state.epoch == epoch {
            update(&mut state);
        }
    }

    fn push(&self, epoch: u64, frames: &[Frame]) -> usize {
        let mut n = 0;
        self.for_epoch(epoch, |state| {
            n = frames.len().min(self.capacity - state.frames.len());
            state.frames.extend(&frames[..n]);
        });
        n
    }

    fn cancel_boundary(&self, epoch: u64, key: u64) {
        self.for_epoch(epoch, |state| {
            if state
                .boundary
                .as_ref()
                .is_some_and(|boundary| boundary.key == key)
            {
                let boundary = state.boundary.take().unwrap();
                state.frames.truncate(boundary.remaining);
            }
        });
    }

    fn append_boundary(
        &self,
        epoch: u64,
        plan: &Successor,
        tail: usize,
        frames: &[Frame],
        duration: Option<f64>,
    ) -> Option<usize> {
        let mut state = self.state.lock().unwrap();
        let available = self.capacity - state.frames.len();
        if state.epoch != epoch
            || state.track_key != plan.from
            || state.frames.is_empty()
            || plan.stop.is_cancelled()
            || tail >= frames.len()
            || tail + (frames.len() - tail).min((self.rate / 40) as usize) > available
        {
            return None;
        }
        let n = available.min(frames.len());
        state.boundary = Some(Boundary {
            key: plan.key,
            duration,
            replay_gain: plan.request.replay_gain(),
            remaining: state.frames.len() + tail,
        });
        state.frames.extend(&frames[..n]);
        Some(n)
    }

    /// The lock for the audio callback. Everything else holds it only to copy
    /// a few values or frames, so a moment of patience gets it. Giving up at
    /// once would turn the whole block into silence, which is heard as a click.
    fn callback_state(&self) -> Option<MutexGuard<'_, OutputState>> {
        let start = Instant::now();
        loop {
            // Read before trying, so that the last attempt comes after the full
            // wait, also when the system paused this thread in between.
            let waited = start.elapsed();
            match self.state.try_lock() {
                Ok(state) => return Some(state),
                Err(TryLockError::WouldBlock) if waited < CALLBACK_WAIT => {
                    std::hint::spin_loop();
                }
                Err(_) => return None,
            }
        }
    }

    fn render(&self, frames: usize, delay: Duration, mut write: impl FnMut(usize, Frame)) -> usize {
        let Some(mut state) = self.callback_state() else {
            return 0;
        };
        state.trouble = None;
        if state.device_error || state.paused {
            return 0;
        }
        if state.eof && state.frames.is_empty() {
            state.phase = Phase::Ended;
            return 0;
        }
        if state.priming && state.frames.len() < (self.rate / 50) as usize && !state.eof {
            return 0;
        }
        let count = state.frames.len().min(frames);
        if count > 0 {
            state.priming = false;
            state.phase = Phase::Playing;
            if state.first_audio.is_none() {
                state.first_audio = Some(Instant::now() + delay);
            }
            // Mark the track switch at the exact frame, including when a
            // single CoreAudio callback spans both tracks.
            let old_count = state
                .boundary
                .as_ref()
                .map_or(count, |boundary| boundary.remaining.min(count));
            if let Some(boundary) = &mut state.boundary {
                boundary.remaining -= old_count;
            }
            let gain_change = state.boundary.as_ref().map(|boundary| boundary.replay_gain);
            let meter_window = (self.rate / 150).max(1);
            for index in 0..count {
                if index == old_count
                    && let Some(gain) = gain_change
                {
                    state.sound.continue_track(gain);
                }
                let frame = state.frames.pop_front().unwrap();
                let [left, right] = state.sound.process(frame);
                // Keep the indicator meaningful with the desktop volume low or muted.
                state.meter.push([left, right], meter_window);
                write(index, [left * state.volume, right * state.volume]);
                if let Some(scope) = &mut state.scope {
                    if scope.len() == SCOPE {
                        scope.pop_front();
                    }
                    scope.push_back((left + right) * 0.5);
                }
            }
            if old_count < count {
                let boundary = state.boundary.take().unwrap();
                state.track_key = boundary.key;
                state.duration = boundary.duration;
                state.position = (count - old_count) as f64 / f64::from(self.rate);
                state.played_frames = (count - old_count) as u64;
                state.note = None;
                state.recoveries = 0;
                state.recovery_cause = None;
                state.gapless_transition = true;
            } else {
                state.position += count as f64 / f64::from(self.rate);
                state.played_frames += count as u64;
            }
        }
        count
    }

    fn stream_error(&self, error: &cpal::StreamError) {
        let mut state = self.state.lock().unwrap();
        match error {
            cpal::StreamError::DeviceNotAvailable => state.device_error = true,
            cpal::StreamError::BackendSpecific { .. } => {
                state.trouble.get_or_insert_with(Instant::now);
            }
        }
    }

    #[doc(hidden)]
    pub fn render_fixture(&self, data: &mut [Frame]) -> usize {
        data.fill([0.0; 2]);
        self.render(data.len(), Duration::ZERO, |i, frame| data[i] = frame)
    }

    pub fn device() -> std::result::Result<(Self, Stream), Box<dyn std::error::Error>> {
        Self::device_named(None)
    }

    /// Opens the output called `name`, or the system default when `name` is
    /// `None` or that output is gone.
    pub fn device_named(
        name: Option<&str>,
    ) -> std::result::Result<(Self, Stream), Box<dyn std::error::Error>> {
        let host = cpal::default_host();
        let chosen = name.and_then(|name| {
            host.output_devices()
                .ok()?
                .find(|device| device.name().ok().as_deref() == Some(name))
        });
        let device = chosen
            .or_else(|| host.default_output_device())
            .ok_or("No default audio output")?;
        let supported = device.default_output_config()?;
        let mut output = Self::new(supported.sample_rate().0);
        output.device_name = device.name().ok().map(Into::into);
        let config = supported.config();
        let stream = match supported.sample_format() {
            cpal::SampleFormat::F32 => device_stream::<f32>(&device, &config, &output)?,
            cpal::SampleFormat::I16 => device_stream::<i16>(&device, &config, &output)?,
            cpal::SampleFormat::U16 => device_stream::<u16>(&device, &config, &output)?,
            cpal::SampleFormat::I32 => device_stream::<i32>(&device, &config, &output)?,
            _ => return Err("Unsupported output sample format".into()),
        };
        stream.play()?;
        Ok((output, stream))
    }
}

fn device_stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    output: &Output,
) -> std::result::Result<Stream, cpal::BuildStreamError> {
    let (output, errors) = (output.clone(), output.clone());
    let channels = usize::from(config.channels);
    device.build_output_stream(
        config,
        move |data: &mut [T], info| {
            data.fill(T::from_sample(0.0));
            let timing = info.timestamp();
            let delay = timing
                .playback
                .duration_since(&timing.callback)
                .unwrap_or_default();
            output.render(data.len() / channels, delay, |i, [left, right]| {
                let offset = i * channels;
                if channels == 1 {
                    data[offset] = T::from_sample((left + right) * 0.5);
                } else {
                    data[offset] = T::from_sample(left);
                    data[offset + 1] = T::from_sample(right);
                }
            });
        },
        move |error| errors.stream_error(&error),
        None,
    )
}

pub struct Player {
    pub output: Output,
    jobs: mpsc::Sender<Job>,
    thread: Option<thread::JoinHandle<()>>,
    stop: CancellationToken,
    seek: Arc<Mutex<Option<f64>>>,
    successor: Arc<Mutex<Option<Arc<Successor>>>>,
    epoch: u64,
}

struct Job {
    request: MediaRequest,
    key: u64,
    successor: Arc<Mutex<Option<Arc<Successor>>>>,
    stop: CancellationToken,
    seek: Arc<Mutex<Option<f64>>>,
    epoch: u64,
    position: f64,
}

pub struct NextTrack {
    pub from: u64,
    pub key: u64,
    pub request: MediaRequest,
    pub duration: Option<f64>,
}

struct Successor {
    from: u64,
    key: u64,
    stop: CancellationToken,
    request: MediaRequest,
    duration: Option<f64>,
    ready: Mutex<Option<Prepared>>,
}

struct Prepared {
    decoded: Decoded,
    frames: Vec<Frame>,
    rate: u32,
    channels: usize,
}

struct Active {
    key: u64,
    request: MediaRequest,
}

fn prepare_successor(plan: &Successor, device_rate: u32) -> Result<Prepared> {
    let input = open(
        &plan.request,
        Route::Direct(Quality::Original),
        0.0,
        &plan.stop,
    )?;
    if input.buffer.is_some() {
        if let Some(buffer) = input.buffer {
            buffer.cancel();
        }
        return Err(Failure::Unsupported);
    }
    let mut decoded = Decoded::start(input, 0.0, device_rate, false)?;
    if !decoded.flac {
        return Err(Failure::Unsupported);
    }
    let mut frames = Vec::new();
    let Some((rate, channels)) = decoded.next_raw(&mut frames)? else {
        return Err(Failure::Unsupported);
    };
    let min = (rate / 20).max(1024) as usize;
    while frames.len() < min && !plan.stop.is_cancelled() {
        if decoded.next_raw(&mut frames)? != Some((rate, channels)) {
            return Err(Failure::Unsupported);
        }
    }
    if channels > 2 || frames.len() > 65_536 {
        return Err(Failure::Unsupported);
    }
    Ok(Prepared {
        decoded,
        frames,
        rate,
        channels,
    })
}

impl Player {
    pub fn new(output: Output) -> std::io::Result<Self> {
        let (jobs, rx) = mpsc::channel::<Job>();
        let sink = output.clone();
        let worker = thread::Builder::new()
            .name("audio-decoder".into())
            .spawn(move || {
                while let Ok(mut job) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        job = newer;
                    }
                    if !job.stop.is_cancelled() {
                        run(&job, &sink);
                    }
                }
            })?;
        Ok(Self {
            output,
            jobs,
            thread: Some(worker),
            stop: CancellationToken::new(),
            seek: Arc::default(),
            successor: Arc::default(),
            epoch: 0,
        })
    }

    pub fn play(
        &mut self,
        request: MediaRequest,
        position: f64,
        duration: Option<f64>,
        paused: bool,
    ) {
        self.play_track(0, request, position, duration, paused);
    }

    pub fn play_track(
        &mut self,
        key: u64,
        request: MediaRequest,
        position: f64,
        duration: Option<f64>,
        paused: bool,
    ) {
        self.stop.cancel();
        self.epoch = self.epoch.wrapping_add(1);
        self.stop = CancellationToken::new();
        self.seek = Arc::default();
        self.successor = Arc::default();
        self.output.reset(
            self.epoch,
            key,
            position,
            paused,
            Phase::Buffering,
            duration,
        );
        self.output.for_epoch(self.epoch, |state| {
            state.sound.start_track(request.replay_gain());
        });
        let _ = self.jobs.send(Job {
            epoch: self.epoch,
            request,
            key,
            successor: self.successor.clone(),
            stop: self.stop.clone(),
            seek: self.seek.clone(),
            position,
        });
    }

    pub fn stop(&mut self) {
        self.stop.cancel();
        self.epoch = self.epoch.wrapping_add(1);
        self.output
            .reset(self.epoch, 0, 0.0, false, Phase::Idle, None);
    }

    pub fn plan_successor(&self, next: Option<NextTrack>) {
        let mut slot = self.successor.lock().unwrap();
        if slot
            .as_ref()
            .zip(next.as_ref())
            .is_some_and(|(old, new)| old.from == new.from && old.key == new.key)
        {
            return;
        }
        if let Some(old) = slot.take() {
            self.output.for_epoch(self.epoch, |state| {
                if state.track_key == old.key {
                    return;
                }
                old.stop.cancel();
                if let Some(boundary) = state.boundary.take() {
                    state.frames.truncate(boundary.remaining);
                }
            });
        }
        let snapshot = self.output.snapshot();
        let Some(next) = next else {
            return;
        };
        if snapshot.track_key != next.from
            || snapshot.first_audio.is_none()
            || snapshot.paused
            || snapshot.phase != Phase::Playing
            || !in_gapless_window(snapshot.duration, snapshot.position)
            || snapshot.route != Some(Route::Direct(Quality::Original))
            || next.request.quality != Quality::Original
        {
            return;
        }
        let plan = Arc::new(Successor {
            from: next.from,
            key: next.key,
            request: next.request,
            duration: next.duration,
            stop: self.stop.child_token(),
            ready: Mutex::new(None),
        });
        *slot = Some(plan.clone());
        let device_rate = self.output.rate;
        let _ = thread::Builder::new()
            .name("album-lookahead".into())
            .spawn(move || {
                if let Ok(prepared) = prepare_successor(&plan, device_rate)
                    && !plan.stop.is_cancelled()
                {
                    *plan.ready.lock().unwrap() = Some(prepared);
                }
            });
    }

    pub fn seek(&self, position: f64) {
        if position.is_finite() {
            *self.seek.lock().unwrap() = Some(position.max(0.0));
            self.plan_successor(None);
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop.cancel();
        let (replacement, _) = mpsc::channel();
        drop(std::mem::replace(&mut self.jobs, replacement));
        if let Some(worker) = self.thread.take() {
            let _ = worker.join();
        }
    }
}

/// How long the audio callback waits for the player state.
const CALLBACK_WAIT: Duration = Duration::from_micros(500);
/// The wait before each automatic attempt to restore a track. Together they
/// outlast a Wi-Fi switch or a router that restarts its connection.
const RETRY_WAITS: [Duration; 5] = [
    Duration::ZERO,
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
];
/// How long a stream without byte ranges may take to come back to the current
/// position, which it can only reach by playing from the start again. A stream
/// that stops sending fails earlier, on the read timeout.
const DISCARD_LIMIT: Duration = Duration::from_secs(60);
/// Seconds of audio after which a restored track counts as healthy again, so a
/// later interruption gets every attempt.
const RESTORED_AFTER: f64 = 10.0;

fn run(job: &Job, out: &Output) {
    let mut active = Active {
        key: job.key,
        request: job.request.clone(),
    };
    let mut route = Route::first(active.request.quality);
    let mut position = job.position;
    let mut retries = 0;
    let mut heard = 0.0;
    loop {
        out.for_epoch(job.epoch, |state| state.route = Some(route));
        let attempt = job.stop.child_token();
        let before = active.key;
        let result = play_attempt(job, out, &mut active, route, position, &attempt);
        attempt.cancel();
        let Err(failure) = result else {
            return;
        };
        if job.stop.is_cancelled() || failure == Failure::Cancelled {
            return;
        }

        let listened = out.snapshot().listened;
        if active.key != before || listened - heard >= RESTORED_AFTER {
            retries = 0;
        }
        heard = listened;
        let replacement = route.fallback(&failure);
        let wait = RETRY_WAITS
            .get(retries)
            .copied()
            .filter(|_| failure.temporary());
        let retry = replacement.is_some() || wait.is_some();
        out.for_epoch(job.epoch, |state| {
            state.frames.clear();
            state.boundary = None;
            state.eof = false;
            state.priming = true;
            position = state.position;
            if retry {
                state.phase = Phase::Recovering;
                state.recoveries += 1;
                state.recovery_cause = Some(failure.clone());
                state.note = Some(match replacement {
                    Some(Route::Direct(q)) => format!("Using direct {} stream", q.value()),
                    _ => "Restoring the current track after a network interruption".into(),
                });
            } else {
                state.phase = Phase::Failed(failure.clone());
            }
        });
        if !retry {
            let stopped = out.snapshot();
            if stopped.track_key == active.key && stopped.phase == Phase::Failed(failure.clone()) {
                eprintln!(
                    "Playback stopped at {:.1}s ({route:?}, {} automatic recoveries, last cause {:?}): {failure}",
                    stopped.position, stopped.recoveries, stopped.recovery_cause,
                );
            }
            return;
        }
        // HLS fallback is part of the same transient recovery budget.
        if failure.temporary() {
            retries += 1;
        }
        if let Some(next) = replacement {
            route = next;
        } else if let Some(wait) = wait {
            let until = Instant::now() + wait;
            while Instant::now() < until {
                if job.stop.is_cancelled() {
                    return;
                }
                thread::sleep(TICK);
            }
        }
    }
}

fn play_attempt(
    job: &Job,
    out: &Output,
    active: &mut Active,
    route: Route,
    position: f64,
    stop: &CancellationToken,
) -> Result<()> {
    let mut decoded = Decoded::start(
        open(&active.request, route, position, stop)?,
        position,
        out.rate,
        true,
    )?;
    out.for_epoch(job.epoch, |state| {
        if decoded.duration.is_some() {
            state.duration = decoded.duration;
        }
    });
    let mut pending = Vec::new();
    let mut raw = Vec::new();
    let mut sent = 0;
    let mut ending = false;
    let mut any_audio = false;
    while !stop.is_cancelled() {
        let target = job.seek.lock().unwrap().take();
        if let Some(target) = target {
            let seek_stop = stop.child_token();
            let next_position = out
                .snapshot()
                .duration
                .map_or(target, |end| target.min((end - 0.05).max(0.0)));
            let next = match &decoded.buffer {
                Some(buffer) => {
                    buffer
                        .reopen()
                        .ok_or(Failure::SeekUnavailable)
                        .and_then(|source| {
                            Decoded::start(
                                Input {
                                    source,
                                    fault: decoded.fault.clone(),
                                    buffer: Some(buffer.clone()),
                                    hint: decoded.hint.clone(),
                                    origin: 0.0,
                                },
                                next_position,
                                out.rate,
                                false,
                            )
                        })
                }
                None => open(&active.request, route, next_position, &seek_stop)
                    .and_then(|input| Decoded::start(input, next_position, out.rate, false)),
            };
            match next {
                Ok(next) => {
                    out.for_epoch(job.epoch, |state| {
                        state.frames.clear();
                        state.position = next_position;
                        state.eof = false;
                        state.priming = true;
                        state.note = None;
                        state.phase = Phase::Buffering;
                    });
                    decoded = next;
                    pending.clear();
                    sent = 0;
                    ending = false;
                    any_audio = false;
                }
                Err(error) => {
                    seek_stop.cancel();
                    if error != Failure::Cancelled && !stop.is_cancelled() {
                        eprintln!(
                            "Requested seek to {next_position:.1}s ({route:?}) failed: {error}"
                        );
                        out.for_epoch(job.epoch, |state| state.note = Some(error.to_string()));
                    }
                }
            }
        }

        if sent < pending.len() {
            sent += out.push(job.epoch, &pending[sent..]);
            if sent < pending.len() {
                thread::sleep(TICK);
            }
            continue;
        }
        if ending {
            out.for_epoch(job.epoch, |state| state.eof = true);
            if out.snapshot().phase == Phase::Ended {
                return Ok(());
            }
            thread::sleep(TICK);
            continue;
        }
        pending.clear();
        sent = 0;
        raw.clear();
        if let Some((rate, channels)) = decoded.next_raw(&mut raw)? {
            decoded.channels = channels;
            decoded
                .converter
                .convert(rate, raw.iter().copied(), &mut pending)?;
        } else {
            let candidate = job
                .successor
                .lock()
                .unwrap()
                .as_ref()
                .filter(|plan| plan.from == active.key && !plan.stop.is_cancelled())
                .cloned();
            let prepared = candidate
                .as_ref()
                .and_then(|plan| plan.ready.lock().unwrap().take());
            if let Some((plan, mut next)) = candidate.zip(prepared)
                && decoded.flac
                && decoded.channels == next.channels
                && decoded.converter.source_rate == next.rate
                && route == Route::Direct(Quality::Original)
                && any_audio
                && job.seek.lock().unwrap().is_none()
            {
                let tail = decoded.converter.tail_frames();
                // Keep the converter and its filter history across the album
                // boundary. Only the upcoming track's first packet is held.
                decoded
                    .converter
                    .convert(next.rate, next.frames.drain(..), &mut pending)?;
                let duration = next.decoded.duration.or(plan.duration);
                let pushed = loop {
                    if let Some(n) = out.append_boundary(job.epoch, &plan, tail, &pending, duration)
                    {
                        break Some(n);
                    }
                    let retry = out.state.lock().unwrap().frames.len() > tail;
                    if !retry
                        || stop.is_cancelled()
                        || plan.stop.is_cancelled()
                        || job.seek.lock().unwrap().is_some()
                        || pending.len() <= tail
                    {
                        break None;
                    }
                    thread::sleep(TICK);
                };
                if let Some(n) = pushed {
                    while !stop.is_cancelled() {
                        let state = out.snapshot();
                        if state.track_key == plan.key {
                            active.key = plan.key;
                            active.request = plan.request.clone();
                            next.decoded.converter =
                                std::mem::replace(&mut decoded.converter, Converter::new(out.rate));
                            next.decoded.channels = next.channels;
                            decoded = next.decoded;
                            let bits = decoded.bits;
                            out.for_epoch(job.epoch, |state| state.source_bits = bits);
                            sent = n;
                            any_audio = true;
                            break;
                        }
                        if plan.stop.is_cancelled() || job.seek.lock().unwrap().is_some() {
                            out.cancel_boundary(job.epoch, plan.key);
                            pending.clear();
                            ending = true;
                            break;
                        }
                        thread::sleep(TICK);
                    }
                    continue;
                }
                // The boundary was edited or the buffer already drained.
                // Retain only the old track's resampler tail.
                pending.truncate(tail);
            } else {
                decoded.converter.finish(&mut pending)?;
            }
            if !any_audio && pending.is_empty() {
                return Err(Failure::Unsupported);
            }
            ending = true;
        }
        if !pending.is_empty() && !any_audio {
            out.for_epoch(job.epoch, |state| {
                state.source_rate = Some(decoded.converter.source_rate);
                state.source_bits = decoded.bits;
            });
        }
        any_audio |= !pending.is_empty();
    }
    Err(Failure::Cancelled)
}

struct Decoded {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    flac: bool,
    /// Bits per sample, for showing the source format.
    bits: Option<u32>,
    channels: usize,
    track: u32,
    time_base: Option<TimeBase>,
    target: f64,
    discard_deadline: Instant,
    duration: Option<f64>,
    decoder_pos: f64,
    fault: Arc<Mutex<Option<Failure>>>,
    buffer: Option<Arc<crate::transport::Buffered>>,
    hint: Option<String>,
    sample_buffer: Option<SampleBuffer<f32>>,
    converter: Converter,
}

impl Decoded {
    fn start(input: Input, position: f64, device_rate: u32, may_discard: bool) -> Result<Self> {
        let seekable = input.source.is_seekable();
        let mut hint = Hint::new();
        if let Some(extension) = &input.hint {
            hint.with_extension(extension);
        }
        let mut probe = get_probe()
            .format(
                &hint,
                MediaSourceStream::new(input.source, Default::default()),
                &FormatOptions {
                    enable_gapless: true,
                    ..Default::default()
                },
                &MetadataOptions::default(),
            )
            .map_err(|_| {
                input
                    .fault
                    .lock()
                    .unwrap()
                    .clone()
                    .unwrap_or(Failure::Unsupported)
            })?;
        let track = probe
            .format
            .default_track()
            .filter(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or(Failure::Unsupported)?;
        let (id, time_base) = (track.id, track.codec_params.time_base);
        let flac = track.codec_params.codec == CODEC_TYPE_FLAC;
        let bits = track.codec_params.bits_per_sample;
        let duration = track
            .codec_params
            .n_frames
            .zip(time_base)
            .map(|(n, base)| seconds(base.calc_time(n)) + input.origin)
            .filter(|_| input.origin == 0.0 && input.hint.as_deref() != Some("aac"));
        let mut decoder = get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
            .map_err(|_| Failure::Unsupported)?;
        let target = (position - input.origin).max(0.0);
        if target > 0.0 && seekable {
            let time = Time::new(target.trunc() as u64, target.fract());
            let seek = probe.format.seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time,
                    track_id: Some(id),
                },
            );
            if let Err(error) = seek {
                return Err(input
                    .fault
                    .lock()
                    .unwrap()
                    .clone()
                    .unwrap_or_else(|| decode_seek_error(error)));
            }
            decoder.reset();
        } else if target > 0.0 && !may_discard && input.hint.as_deref() != Some("aac") {
            if let Some(buffer) = &input.buffer {
                buffer.cancel();
            }
            return Err(Failure::SeekUnavailable);
        }
        Ok(Self {
            format: probe.format,
            decoder,
            flac,
            bits,
            channels: 0,
            track: id,
            time_base,
            target,
            duration,
            decoder_pos: 0.0,
            discard_deadline: Instant::now() + DISCARD_LIMIT,
            fault: input.fault,
            buffer: input.buffer,
            hint: input.hint,
            sample_buffer: None,
            converter: Converter::new(device_rate),
        })
    }

    fn next_raw(&mut self, out: &mut Vec<Frame>) -> Result<Option<(u32, usize)>> {
        let mut rejected = 0;
        loop {
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                Err(error) => {
                    if let Some(failure) = self.fault.lock().unwrap().clone() {
                        return Err(failure);
                    }
                    if end_of_stream(&error) {
                        return Ok(None);
                    }
                    return Err(Failure::Unsupported);
                }
            };
            if packet.track_id() != self.track {
                continue;
            }
            let audio = match self.decoder.decode(&packet) {
                Ok(audio) => audio,
                Err(_) => {
                    rejected += 1;
                    if rejected >= 6 {
                        return Err(Failure::Unsupported);
                    }
                    continue;
                }
            };
            let spec = *audio.spec();
            let channels = spec.channels.count();
            if channels == 0 || channels > 8 || !(8000..=384000).contains(&spec.rate) {
                return Err(Failure::Unsupported);
            }
            let time = self.time_base.map_or(self.decoder_pos, |base| {
                seconds(base.calc_time(packet.ts()))
            });
            self.decoder_pos = time + audio.frames() as f64 / f64::from(spec.rate);
            let skip = ((self.target - time) * f64::from(spec.rate))
                .round()
                .max(0.0) as usize;
            if skip >= audio.frames() {
                if Instant::now() >= self.discard_deadline {
                    return Err(Failure::SeekUnavailable);
                }
                continue;
            }
            self.target = 0.0;
            let samples = self
                .sample_buffer
                .get_or_insert_with(|| SampleBuffer::new(audio.capacity() as u64, spec));
            if samples.capacity() < audio.capacity() * channels {
                *samples = SampleBuffer::new(audio.capacity() as u64, spec);
            }
            samples.copy_interleaved_ref(audio);
            let frames = samples
                .samples()
                .chunks_exact(channels)
                .skip(skip)
                .map(|frame| {
                    if channels == 1 {
                        return [frame[0]; 2];
                    }
                    if channels == 2 {
                        return [frame[0], frame[1]];
                    }
                    let center = frame[2..].iter().sum::<f32>() * 0.5 / (channels - 2) as f32;
                    [frame[0] * 0.7 + center, frame[1] * 0.7 + center]
                });
            out.extend(frames);
            return Ok(Some((spec.rate, channels)));
        }
    }
}

fn end_of_stream(error: &DecodeError) -> bool {
    matches!(error, DecodeError::IoError(err) if err.kind() == std::io::ErrorKind::UnexpectedEof)
}

fn decode_seek_error(error: DecodeError) -> Failure {
    match error {
        DecodeError::IoError(err) => err
            .get_ref()
            .and_then(|err| err.downcast_ref::<Failure>())
            .cloned()
            .unwrap_or(Failure::SeekUnavailable),
        _ => Failure::SeekUnavailable,
    }
}

fn seconds(time: Time) -> f64 {
    time.seconds as f64 + time.frac
}

struct Converter {
    target_rate: u32,
    source_rate: u32,
    inputs: [Vec<f32>; 2],
    outputs: Vec<Vec<f32>>,
    resampler: Option<SincFixedIn<f32>>,
    delay: usize,
    received: usize,
    produced: usize,
}

impl Converter {
    fn new(target_rate: u32) -> Self {
        Self {
            target_rate,
            source_rate: 0,
            inputs: std::array::from_fn(|_| Vec::with_capacity(CONVERT_BLOCK)),
            outputs: Vec::new(),
            resampler: None,
            delay: 0,
            received: 0,
            produced: 0,
        }
    }

    fn convert(
        &mut self,
        rate: u32,
        frames: impl Iterator<Item = Frame>,
        out: &mut Vec<Frame>,
    ) -> Result<()> {
        if self.source_rate == 0 {
            self.source_rate = rate;
            if rate != self.target_rate {
                let params = SincInterpolationParameters {
                    sinc_len: 128,
                    f_cutoff: 0.93,
                    interpolation: SincInterpolationType::Linear,
                    oversampling_factor: 64,
                    window: WindowFunction::BlackmanHarris2,
                };
                let resampler = SincFixedIn::new(
                    f64::from(self.target_rate) / f64::from(rate),
                    1.0,
                    params,
                    CONVERT_BLOCK,
                    2,
                )
                .map_err(|_| Failure::Unsupported)?;
                self.delay = resampler.output_delay();
                self.outputs = resampler.output_buffer_allocate(true);
                self.resampler = Some(resampler);
            }
        }
        if self.source_rate != rate {
            return Err(Failure::Unsupported);
        }
        if self.resampler.is_none() {
            out.extend(frames);
            return Ok(());
        }
        for [left, right] in frames {
            self.inputs[0].push(left);
            self.inputs[1].push(right);
            self.received += 1;
            if self.inputs[0].len() == CONVERT_BLOCK {
                self.process(out)?;
            }
        }
        Ok(())
    }

    fn process(&mut self, out: &mut Vec<Frame>) -> Result<()> {
        let resampler = self.resampler.as_mut().unwrap();
        let (_, count) = resampler
            .process_into_buffer(&self.inputs, &mut self.outputs, None)
            .map_err(|_| Failure::Unsupported)?;
        for buffer in &mut self.inputs {
            buffer.clear();
        }
        let skip = self.delay.min(count);
        self.delay -= skip;
        let goal = (self.received as f64 * f64::from(self.target_rate)
            / f64::from(self.source_rate))
        .round() as usize;
        let take = (count - skip).min(goal - self.produced);
        out.extend(
            (skip..skip + take).map(|index| [self.outputs[0][index], self.outputs[1][index]]),
        );
        self.produced += take;
        Ok(())
    }

    fn tail_frames(&self) -> usize {
        if self.resampler.is_none() {
            return 0;
        }
        let expected = (self.received as f64 * f64::from(self.target_rate)
            / f64::from(self.source_rate))
        .round() as usize;
        expected.saturating_sub(self.produced)
    }

    fn finish(&mut self, out: &mut Vec<Frame>) -> Result<()> {
        if self.resampler.is_some() {
            // Pad both channels explicitly. A zero-length input channel is
            // invalid to the resampler, even when only its tail is needed.
            for _ in 0..2 {
                for input in &mut self.inputs {
                    input.resize(CONVERT_BLOCK, 0.0);
                }
                self.process(out)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gapless_preloads_in_the_last_25_seconds_of_a_known_duration() {
        assert!(!in_gapless_window(Some(180.0), 154.99));
        assert!(in_gapless_window(Some(180.0), 155.0));
        assert!(in_gapless_window(Some(180.0), 179.9));
        assert!(!in_gapless_window(Some(180.0), 181.0));
        assert!(!in_gapless_window(None, 170.0));
        assert!(!in_gapless_window(Some(f64::INFINITY), 170.0));
    }
    use crate::{Url, account::Http};

    fn successor() -> Successor {
        let request = MediaRequest::fixture(
            Http::new().unwrap(),
            Url::parse("http://127.0.0.1/a.flac").unwrap(),
            None,
            None,
            "flac",
            Quality::Original,
        )
        .unwrap();
        Successor {
            from: 10,
            key: 11,
            stop: CancellationToken::new(),
            request,
            duration: Some(16.0),
            ready: Mutex::new(None),
        }
    }

    /// 8 kHz mono PCM, so a second of audio is 16,000 bytes.
    fn wav(seconds: usize) -> Vec<u8> {
        let size = seconds as u32 * 16_000;
        let mut file = Vec::with_capacity(size as usize + 44);
        file.extend(b"RIFF");
        file.extend((36 + size).to_le_bytes());
        file.extend(b"WAVEfmt ");
        file.extend(16_u32.to_le_bytes());
        for field in [1_u16, 1] {
            file.extend(field.to_le_bytes());
        }
        for field in [8_000_u32, 16_000] {
            file.extend(field.to_le_bytes());
        }
        for field in [2_u16, 16] {
            file.extend(field.to_le_bytes());
        }
        file.extend(b"data");
        file.extend(size.to_le_bytes());
        file.resize(size as usize + 44, 1);
        file
    }

    /// Plays `seconds` of audio from a server that answers request number n
    /// with `reply(n)`: a 503, or the audio cut off after that many bytes.
    /// Returns the last snapshot and the number of requests.
    fn play_through(
        seconds: usize,
        reply: impl Fn(usize) -> Option<usize> + Send + 'static,
    ) -> (Snapshot, usize) {
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
            sync::atomic::{AtomicUsize, Ordering},
        };
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/tone.wav", server.local_addr().unwrap());
        let requests = Arc::new(AtomicUsize::new(0));
        let seen = requests.clone();
        thread::spawn(move || {
            let body = wav(seconds);
            for socket in server.incoming() {
                let mut socket = socket.unwrap();
                let mut request = String::new();
                let mut reader = BufReader::new(socket.try_clone().unwrap());
                while !request.ends_with("\r\n\r\n") {
                    if reader.read_line(&mut request).unwrap() == 0 {
                        break;
                    }
                }
                let request = request.to_ascii_lowercase();
                let start: usize = request
                    .split_once("bytes=")
                    .and_then(|(_, range)| range.split_once('-'))
                    .map_or(0, |(start, _)| start.parse().unwrap());
                let _ = match reply(seen.fetch_add(1, Ordering::Relaxed)) {
                    None => socket.write_all(
                        b"HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    ),
                    Some(limit) => write!(
                        socket,
                        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len() - 1,
                        body.len(),
                        body.len() - start,
                    )
                    .and_then(|()| {
                        socket.write_all(&body[start..body.len().min(start.saturating_add(limit))])
                    }),
                };
            }
        });
        let out = Output::new(8_000);
        let mut player = Player::new(out.clone()).unwrap();
        let request = MediaRequest::fixture(
            Http::new().unwrap(),
            Url::parse(&url).unwrap(),
            None,
            None,
            "wav",
            Quality::Original,
        )
        .unwrap();
        player.play(request, 0.0, Some(seconds as f64), false);
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut block = [[0.0; 2]; 400];
        loop {
            out.render_fixture(&mut block);
            let state = out.snapshot();
            if matches!(state.phase, Phase::Ended | Phase::Failed(_)) {
                return (state, requests.load(Ordering::Relaxed));
            }
            assert!(Instant::now() < deadline, "Timed out at {state:?}");
            thread::sleep(Duration::from_micros(200));
        }
    }

    #[test]
    fn a_track_survives_several_separate_interruptions() {
        // Every connection closes after 15 seconds of audio.
        let (state, _) = play_through(50, |_| Some(15 * 16_000));
        assert_eq!(state.phase, Phase::Ended, "{state:?}");
        assert!((state.position - 50.0).abs() < 0.01, "{state:?}");
    }

    #[test]
    fn a_short_outage_is_retried_before_playback_stops() {
        let (state, requests) =
            play_through(20, |n| (!(1..=3).contains(&n)).then_some(15 * 16_000));
        assert_eq!(state.phase, Phase::Ended, "{state:?}");
        assert!(requests >= 5);
    }

    #[test]
    fn a_hiccup_of_the_audio_system_does_not_lose_the_output() {
        let hiccup = || cpal::StreamError::BackendSpecific {
            err: cpal::BackendSpecificError {
                description: "`alsa::poll()` spuriously returned".into(),
            },
        };
        let long_ago = |out: &Output| {
            let mut state = out.state.lock().unwrap();
            let since = state.trouble.as_mut().unwrap();
            *since = since.checked_sub(SILENCE_LIMIT).unwrap();
        };
        let out = Output::new(48_000);
        let mut block = [[0.0; 2]; 64];
        out.stream_error(&hiccup());
        assert!(!out.snapshot().device_error);
        // The system asks for audio again, also when playback is paused.
        out.pause(true);
        out.render_fixture(&mut block);
        assert!(out.state.lock().unwrap().trouble.is_none());

        // A second error does not start the wait again.
        out.stream_error(&hiccup());
        long_ago(&out);
        out.stream_error(&hiccup());
        assert!(out.snapshot().device_error);
        // The window has said so by now, so it stays that way until Reconnect.
        out.render_fixture(&mut block);
        assert!(out.snapshot().device_error);

        let out = Output::new(48_000);
        out.stream_error(&cpal::StreamError::DeviceNotAvailable);
        assert!(out.snapshot().device_error);
    }

    #[test]
    fn a_callback_that_meets_a_busy_player_still_gets_its_audio() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let out = Output::new(48_000);
        out.reset(1, 1, 0.0, false, Phase::Buffering, None);
        out.push(1, &vec![[0.5; 2]; 20_000]);
        // The system may keep the other thread off its core for longer than the
        // callback waits. Only blocks where the lock came free in time count.
        let (mut in_time, mut silent) = (0, 0);
        for _ in 0..1_000 {
            let (held, asked) = (AtomicBool::new(false), AtomicBool::new(false));
            thread::scope(|scope| {
                let busy = scope.spawn(|| {
                    let state = out.state.lock().unwrap();
                    held.store(true, Ordering::Release);
                    while !asked.load(Ordering::Acquire) {
                        thread::yield_now();
                    }
                    // Still busy when the callback asks for the first time.
                    let until = Instant::now() + Duration::from_micros(100);
                    while Instant::now() < until {
                        std::hint::spin_loop();
                    }
                    drop(state);
                    Instant::now()
                });
                while !held.load(Ordering::Acquire) {
                    thread::yield_now();
                }
                let start = Instant::now();
                asked.store(true, Ordering::Release);
                let played = out.render_fixture(&mut [[0.0; 2]; 16]);
                if busy.join().unwrap() < start + CALLBACK_WAIT {
                    in_time += 1;
                    silent += usize::from(played == 0);
                }
            });
            if in_time == 50 {
                break;
            }
        }
        assert!(in_time > 0, "the lock never came free in time");
        assert_eq!(silent, 0, "silent blocks out of {in_time}");
    }

    #[test]
    fn callback_changes_track_at_the_exact_sub_buffer_boundary() {
        let out = Output::new(48_000);
        out.reset(1, 10, 1.0, false, Phase::Playing, None);
        out.for_epoch(1, |state| state.priming = false);
        out.push(1, &[[0.25, 0.25]; 3]);
        let plan = successor();
        assert_eq!(
            out.append_boundary(1, &plan, 0, &[[0.5, 0.5]; 2], Some(16.0)),
            Some(2)
        );
        let mut samples = [[0.0, 0.0]; 5];
        assert_eq!(out.render_fixture(&mut samples), 5);
        assert_eq!(out.snapshot().track_key, 11);
        assert_eq!(out.snapshot().position, 2.0 / 48_000.0);
        assert_eq!(samples[..3], [[0.2, 0.2]; 3]);
        assert_eq!(samples[3..], [[0.4, 0.4]; 2]);
    }

    #[test]
    fn playback_meter_follows_rendered_stereo_levels() {
        let out = Output::new(48_000);
        out.reset(1, 10, 0.0, false, Phase::Playing, None);
        out.for_epoch(1, |state| state.priming = false);
        assert_eq!(out.push(1, &[[0.0; 2]; 320]), 320);
        assert_eq!(out.push(1, &[[0.5, -0.5]; 320]), 320);
        let mut frames = [[0.0; 2]; 640];
        assert_eq!(out.render_fixture(&mut frames), 640);
        assert_eq!(out.snapshot().playback_levels[7..], [0.0, 0.5]);
        out.reset(2, 11, 0.0, false, Phase::Buffering, None);
        assert_eq!(out.snapshot().playback_levels, [0.0; PLAYBACK_LEVELS]);
    }

    #[test]
    fn cancelling_a_boundary_discards_only_the_successor_samples() {
        let out = Output::new(48_000);
        out.reset(1, 10, 1.0, false, Phase::Playing, None);
        out.for_epoch(1, |state| state.priming = false);
        out.push(1, &[[0.25, 0.25]; 3]);
        let plan = successor();
        out.append_boundary(1, &plan, 0, &[[0.5, 0.5]; 2], None);
        plan.stop.cancel();
        out.cancel_boundary(1, 11);
        let mut samples = [[0.0, 0.0]; 5];
        assert_eq!(out.render_fixture(&mut samples), 3);
        assert_eq!(out.snapshot().track_key, 10);
        assert_eq!(samples[..3], [[0.2, 0.2]; 3]);
        assert_eq!(samples[3..], [[0.0, 0.0]; 2]);
    }
}
