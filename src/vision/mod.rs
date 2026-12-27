mod adaptive;
pub(crate) mod highlights;
pub(crate) mod image;
mod palette;
mod pan;
mod radiance;
mod temporal;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use axum::body::Bytes;
use serde::Serialize;
use tokio::sync::watch;

use crate::{
    capture::{Frame, Frames, Pixels, mjpeg_part, native},
    config::{Analysis, Calibration, Profile, Settings},
    performance::Metrics,
};
use image::Cell;
pub(crate) use image::Rect;
use palette::Color;
pub(crate) use palette::LIMIT as PALETTE_LIMIT;
use temporal::{Events, Temporal};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneState {
    pub(crate) generation: u64,
    pub(crate) sequence: u64,
    pub(crate) settings_revision: u64,
    #[serde(skip)]
    pub(crate) received: Instant,
    #[serde(skip)]
    pub(crate) frame_interval: Duration,
    pub(crate) rectified_size: [u32; 2],
    calibration_needs_review: bool,
    pub(crate) active: Rect,
    pub(crate) grid: [u32; 2],
    pub(crate) cells: Vec<Cell>,
    pub(crate) palette: Vec<Color>,
    pub(crate) affinity: Vec<palette::Affinity>,
    brightness: f32,
    saturation: f32,
    pub(crate) events: Events,
    pub(crate) sources: Vec<radiance::Source>,
    pan_delta: [f32; 2],
    pub(crate) highlights: Vec<highlights::Highlight>,
    pub(crate) last_flash: Option<Arc<FlashSummary>>,
    capture_overwrites: u64,
    skipped_sequences: u64,
    timings_ms: Timings,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FlashSummary {
    pub(crate) sequence: u64,
    #[serde(skip)]
    pub(crate) received: Instant,
    local_event_id: Option<u64>,
    global_event_id: Option<u64>,
    pub(crate) global_score: f32,
    pub(crate) local_scores: Vec<f32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Timings {
    warp: f64,
    correction: f64,
    bars: f64,
    spatial: f64,
    palette: f64,
    temporal: f64,
    highlights: f64,
    total: f64,
}

struct ResultFrame {
    scene: Arc<SceneState>,
    rectified: Arc<Pixels>,
    corrected: Arc<Pixels>,
}

#[derive(Default)]
struct Processor {
    algorithms: Option<crate::config::Algorithms>,
    geometry: Option<Geometry>,
    history: History,
    previous: Option<(u64, u64, Instant)>,
    event_id: u64,
    skipped: u64,
}

struct Geometry {
    calibration: Calibration,
    input: [u32; 2],
    analysis: Analysis,
    matrix: [f64; 9],
    needs_review: bool,
}

#[derive(Default)]
struct History {
    active: Option<Rect>,
    candidate: Option<(Rect, Instant)>,
    palette: Vec<Color>,
    temporal: Temporal,
    tracker: highlights::Tracker,
    radiance: radiance::Detector,
    last_flash: Option<Arc<FlashSummary>>,
}

fn millis(start: Instant, end: Instant) -> f64 {
    end.duration_since(start).as_secs_f64() * 1000.
}

impl Processor {
    fn process(
        &mut self,
        frame: &Frame,
        settings: &Settings,
        capture_overwrites: u64,
    ) -> Option<ResultFrame> {
        let start = Instant::now();
        let input = [frame.pixels.width, frame.pixels.height];
        let network = settings.source.is_network();
        // Network sources supply digital frames. Skip camera calibration.
        static DIRECT: std::sync::LazyLock<Calibration> =
            std::sync::LazyLock::new(Calibration::default);
        let calibration = if network {
            &*DIRECT
        } else {
            &settings.calibration
        };
        let needs_review = !network && calibration.needs_review(&settings.source, input);
        let reconfigure = self.geometry.as_ref().is_none_or(|geometry| {
            geometry.input != input
                || geometry.needs_review != needs_review
                || geometry.analysis != settings.analysis
                || geometry.calibration != *calibration
        });
        if reconfigure {
            let mut effective = calibration.clone();
            if needs_review {
                effective.corners = crate::config::FULL_FRAME;
                effective.inset = 0.;
            }
            self.geometry = Some(Geometry {
                matrix: image::matrix(&effective, input, settings.analysis.size)?,
                needs_review,
                calibration: calibration.clone(),
                input,
                analysis: settings.analysis.clone(),
            });
        }
        let (elapsed, discontinuity) = match self.previous {
            Some((generation, seq, time))
                if generation == frame.generation && frame.sequence > seq =>
            {
                self.skipped += frame.sequence - seq - 1;
                let elapsed = frame.received.saturating_duration_since(time);
                (
                    elapsed,
                    elapsed.is_zero() || elapsed > Duration::from_millis(250),
                )
            }
            _ => {
                self.skipped = frame.sequence;
                (Duration::ZERO, true)
            }
        };
        let algorithms = settings.lighting.algorithms;
        if self.algorithms.replace(algorithms) != Some(algorithms) || reconfigure || discontinuity {
            self.history = History::default();
        }
        self.previous = Some((frame.generation, frame.sequence, frame.received));
        let geometry = self.geometry.as_ref()?;
        let rectified = Arc::new(native::warp(
            &frame.pixels,
            geometry.analysis.size,
            &geometry.matrix,
        )?);
        let warped = Instant::now();
        let mut corrected = if geometry.calibration.correction == Default::default() {
            rectified.clone()
        } else {
            Arc::new(image::correct(
                (*rectified).clone(),
                &geometry.calibration.correction,
            ))
        };
        let analysis = &geometry.analysis;
        if analysis.brightness != 1. || analysis.saturation != 1. {
            image::adjust(
                Arc::make_mut(&mut corrected),
                analysis.brightness,
                analysis.saturation,
            );
        }
        let corrected_at = Instant::now();

        let full = Rect::full(&corrected);
        let previous_active = self.history.active.unwrap_or(full);
        let mut active = previous_active;
        if geometry.analysis.detect_bars
            && let Some(candidate) = image::bar_candidate(&corrected, geometry.analysis.grid)
            && candidate != previous_active
        {
            let (_, since) = *self
                .history
                .candidate
                .get_or_insert((candidate, frame.received));
            if self
                .history
                .candidate
                .is_some_and(|(rect, _)| rect != candidate)
            {
                self.history.candidate = Some((candidate, frame.received));
            } else {
                let wait = if candidate == full { 300 } else { 150 };
                if frame.received.saturating_duration_since(since) >= Duration::from_millis(wait) {
                    active = candidate;
                }
            }
        } else {
            self.history.candidate = None;
        }
        if active != previous_active {
            self.history.temporal = Temporal::default();
            self.history.tracker = highlights::Tracker::default();
            self.history.radiance = radiance::Detector::default();
            self.history.palette.clear();
            self.history.last_flash = None;
            self.history.candidate = None;
        }
        self.history.active = Some(active);
        let cropped = Instant::now();
        let (cells, weights, brightness, saturation) =
            image::spatial(&corrected, active, geometry.analysis.grid);
        let mapped = Instant::now();
        let colors: Vec<_> = cells
            .iter()
            .map(|cell| crate::color::oklab(cell.rgb))
            .collect();
        let (palette, affinity) = if algorithms.base_colors {
            palette::cluster(&cells, &colors, &weights, &self.history.palette)
        } else {
            (Vec::new(), Vec::new())
        };
        self.history.palette.clone_from(&palette);
        let clustered = Instant::now();
        let events = self.history.temporal.update(
            frame.received,
            elapsed,
            temporal::Grid {
                cells: &cells,
                weights: &weights,
                colors,
            },
            &mut self.event_id,
            algorithms.flash_detection,
        );
        if events.local_event_id.is_some() || events.global_event_id.is_some() {
            self.history.last_flash = Some(Arc::new(FlashSummary {
                sequence: frame.sequence,
                received: frame.received,
                local_event_id: events.local_event_id,
                global_event_id: events.global_event_id,
                global_score: events.global_flash,
                local_scores: events.local_flash.clone(),
            }));
        }
        let temporal_at = Instant::now();
        let (highlights, pan_delta) = if algorithms.motion {
            #[cfg(feature = "flow")]
            {
                self.history.tracker.disable_flow = !algorithms.optical_flow;
            }
            self.history
                .tracker
                .update(&corrected, active, frame.received, events.cut)
        } else {
            self.history.tracker.measurement.disabled = true;
            (Vec::new(), [0.; 2])
        };
        let sources = if algorithms.radiance {
            self.history.radiance.stabilize = algorithms.stabilize;
            self.history.radiance.update(
                &cells,
                geometry.analysis.grid,
                &events,
                frame.received,
                elapsed,
                pan_delta != [0., 0.],
            )
        } else {
            Vec::new()
        };
        let done = Instant::now();
        Some(ResultFrame {
            scene: Arc::new(SceneState {
                generation: frame.generation,
                sequence: frame.sequence,
                settings_revision: settings.revision,
                received: frame.received,
                frame_interval: elapsed,
                rectified_size: geometry.analysis.size,
                calibration_needs_review: needs_review,
                active,
                grid: geometry.analysis.grid,
                cells,
                palette,
                affinity,
                brightness,
                saturation,
                events,
                highlights,
                pan_delta,
                sources,
                last_flash: self.history.last_flash.clone(),
                capture_overwrites,
                skipped_sequences: self.skipped,
                timings_ms: Timings {
                    warp: millis(start, warped),
                    correction: millis(warped, corrected_at),
                    bars: millis(corrected_at, cropped),
                    spatial: millis(cropped, mapped),
                    palette: millis(mapped, clustered),
                    temporal: millis(clustered, temporal_at),
                    highlights: millis(temporal_at, done),
                    total: millis(start, done),
                },
            }),
            rectified,
            corrected,
        })
    }
}

#[derive(Clone)]
pub struct PreviewJpeg {
    pub generation: u64,
    pub revision: u64,
    pub bytes: Bytes,
}

#[derive(Clone)]
pub struct Vision {
    suspended: watch::Sender<bool>,
    frames: Frames,
    result: watch::Receiver<Option<Arc<ResultFrame>>>,
    rectified: watch::Sender<Option<Bytes>>,
    corrected: watch::Sender<Option<Bytes>>,
    corrected_jpeg: watch::Sender<Option<PreviewJpeg>>,
}

impl Vision {
    pub fn start(
        frames: Frames,
        settings: watch::Receiver<Arc<Settings>>,
        shutdown: watch::Receiver<bool>,
        metrics: Arc<Metrics>,
    ) -> Self {
        let (sender, result) = watch::channel(None);
        let (rectified, _) = watch::channel(None);
        let (corrected, _) = watch::channel(None);
        let (corrected_jpeg, _) = watch::channel(None);
        let (suspended, pause) = watch::channel(false);
        tokio::spawn(run(
            pause,
            frames.clone(),
            settings,
            shutdown.clone(),
            sender,
            metrics.clone(),
        ));
        tokio::spawn(encode(
            frames.clone(),
            result.clone(),
            rectified.clone(),
            corrected.clone(),
            corrected_jpeg.clone(),
            shutdown,
            metrics,
        ));
        Self {
            suspended,
            frames,
            result,
            rectified,
            corrected,
            corrected_jpeg,
        }
    }

    pub fn suspend(&self, paused: bool) {
        self.suspended.send_if_modified(|old| {
            let changed = *old != paused;
            *old = paused;
            changed
        });
    }

    pub fn latest_capture(&self) -> Option<Arc<Frame>> {
        self.frames.peek()
    }

    pub async fn changed(&mut self) -> bool {
        self.result.changed().await.is_ok()
    }

    pub fn current(&self, revision: u64) -> Option<Arc<SceneState>> {
        let result = self.result.borrow().clone()?;
        let scene = &result.scene;
        (scene.settings_revision == revision && self.frames.is_current(scene.generation))
            .then(|| scene.clone())
    }

    pub fn corrected_jpeg(&self) -> watch::Receiver<Option<PreviewJpeg>> {
        self.corrected_jpeg.subscribe()
    }

    pub fn preview(&self, corrected: bool) -> watch::Receiver<Option<Bytes>> {
        if corrected {
            self.corrected.subscribe()
        } else {
            self.rectified.subscribe()
        }
    }
}

impl SceneState {
    pub fn age_ms(&self) -> f64 {
        millis(self.received, Instant::now())
    }
}

// Allow up to one frame of jitter credit. A slow first decode must not
// permanently delay a source running at the analysis rate. Never bank idle time.
fn next_deadline(
    previous: Option<tokio::time::Instant>,
    now: tokio::time::Instant,
    period: Duration,
) -> tokio::time::Instant {
    // At higher rates keep the regular cadence to limit phase jitter against
    // the independent 60 Hz lighting clock.
    if period < Duration::from_secs_f64(1. / 30.) {
        return match previous {
            Some(last) if now < last + period => last + period,
            _ => now + period,
        };
    }
    let earliest = now + period.saturating_sub(Duration::from_millis(33));
    previous.map_or(earliest, |last| (last + period).max(earliest))
}

async fn run(
    mut suspended: watch::Receiver<bool>,
    frames: Frames,
    mut settings: watch::Receiver<Arc<Settings>>,
    mut shutdown: watch::Receiver<bool>,
    sender: watch::Sender<Option<Arc<ResultFrame>>>,
    metrics: Arc<Metrics>,
) {
    let mut changes = frames.changes();
    let mut policy = adaptive::Adaptive::default();
    let mut requested = None;
    let mut effective: Option<Arc<Settings>> = None;
    let mut processor = Processor::default();
    let mut last = None;
    let mut deadline = None;
    loop {
        if *shutdown.borrow() {
            return;
        }
        if *suspended.borrow_and_update() {
            sender.send_replace(None);
            processor = Processor {
                event_id: processor.event_id,
                ..Default::default()
            };
            last = None;
            deadline = None;
            requested = None;
            // Keep the latest capture available for a direct handoff. No warp,
            // palette, tracking or preview work until lighting releases the hold.
            loop {
                tokio::select! {
                    _ = shutdown.changed() => return,
                    res = suspended.changed() => {
                        if res.is_err() {return;}
                        break;
                    }
                    res = changes.changed() => {
                        if res.is_err() {return;}
                        // Count deliberately skipped frames as consumed.
                        frames.latest();
                    }
                }
            }
            continue;
        }
        let current = settings.borrow_and_update().clone();
        changes.borrow_and_update();
        let (frame, overwrites) = frames.latest();
        if let Some(frame) = frame {
            let id = (frame.generation, frame.sequence, current.revision);
            if Some(id) != last {
                let key = (frame.generation, current.analysis.profile);
                if requested != Some(key) {
                    policy = adaptive::Adaptive::default();
                    requested = Some(key);
                    effective = None;
                }
                let profile = if current.analysis.profile == Profile::Auto {
                    policy.profile()
                } else {
                    current.analysis.profile
                };
                if effective
                    .as_ref()
                    .is_none_or(|s| s.revision != current.revision || s.analysis.profile != profile)
                {
                    let mut configured = (*current).clone();
                    configured.analysis = configured.analysis.effective(profile);
                    effective = Some(Arc::new(configured));
                    metrics.configure(profile);
                    deadline = None;
                }
                let current = effective.as_ref().unwrap().clone();
                let period = Duration::from_secs_f64(1. / f64::from(current.analysis.max_fps));
                deadline = Some(next_deadline(deadline, tokio::time::Instant::now(), period));
                let Ok((returned, result)) = tokio::task::spawn_blocking(move || {
                    let result = processor.process(&frame, &current, overwrites);
                    (processor, result)
                })
                .await
                else {
                    return;
                };
                processor = returned;
                last = Some(id);
                if !*suspended.borrow()
                    && frames.is_current(id.0)
                    && settings.borrow().revision == id.2
                {
                    if let Some(output) = &result {
                        let time = output.scene.timings_ms.total;
                        let scene = &output.scene;
                        metrics.analysis(
                            time,
                            crate::performance::MotionFrame {
                                received: scene.received,
                                generation: scene.generation,
                                cut: scene.events.cut,
                                brightness: scene.brightness,
                                pan: scene.pan_delta != [0., 0.],
                                tracking: processor.history.tracker.measurement,
                            },
                        );
                        if settings.borrow().analysis.profile == Profile::Auto {
                            policy.observe(time);
                        }
                    }
                    sender.send_replace(result.map(Arc::new));
                }
            }
        } else if last.take().is_some() {
            processor = Processor {
                event_id: processor.event_id,
                ..Processor::default()
            };
            sender.send_replace(None);
        }
        tokio::select! {
            _ = shutdown.changed() => return,
            state = suspended.changed() => if state.is_err() {return;},
            config = settings.changed() => if config.is_err() { return; },
            update = changes.changed() => {
                if update.is_err() { return; }
                if let Some(at) = deadline && at > tokio::time::Instant::now() {
                    tokio::select! {
                        _ = shutdown.changed() => return,
                        res = suspended.changed() => if res.is_err() {return;},
                        _ = tokio::time::sleep_until(at) => {},
                    }
                }
            }
        }
    }
}

async fn encode(
    frames: Frames,
    results: watch::Receiver<Option<Arc<ResultFrame>>>,
    rectified: watch::Sender<Option<Bytes>>,
    corrected: watch::Sender<Option<Bytes>>,
    corrected_jpeg: watch::Sender<Option<PreviewJpeg>>,
    mut shutdown: watch::Receiver<bool>,
    metrics: Arc<Metrics>,
) {
    let mut last = [None; 2];
    loop {
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = tokio::time::sleep(metrics.preview_period()) => {},
        }
        let result = results.borrow().clone();
        for (i, sender) in [&rectified, &corrected].into_iter().enumerate() {
            let Some(frame) = result.as_ref().filter(|frame| {
                (sender.receiver_count() > 0 || (i == 1 && corrected_jpeg.receiver_count() > 0))
                    && frames.is_current(frame.scene.generation)
            }) else {
                if last[i].take().is_some() {
                    sender.send_replace(None);
                    if i == 1 {
                        corrected_jpeg.send_replace(None);
                    }
                }
                continue;
            };
            let scene = &frame.scene;
            let id = (scene.generation, scene.sequence, scene.settings_revision);
            if last[i] == Some(id) {
                continue;
            }
            let frame = frame.clone();
            let encoded = tokio::task::spawn_blocking(move || {
                native::jpeg(if i == 0 {
                    &frame.rectified
                } else {
                    &frame.corrected
                })
            })
            .await;
            if let Ok(Some(jpeg)) = encoded
                && frames.is_current(id.0)
                && results.borrow().as_ref().is_some_and(|latest| {
                    latest.scene.generation == id.0 && latest.scene.settings_revision == id.2
                })
            {
                let part = mjpeg_part(&jpeg, id.0, id.1, Some(id.2));
                if i == 1 {
                    let end = part.len() - 2;
                    corrected_jpeg.send_replace(Some(PreviewJpeg {
                        generation: id.0,
                        revision: id.2,
                        bytes: part.slice(end - jpeg.len()..end),
                    }));
                }
                sender.send_replace(Some(part));
                last[i] = Some(id);
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn fixture_processor() -> impl FnMut(&Frame, &Settings) -> Arc<SceneState> {
    let mut processor = Processor::default();
    move |frame, settings| processor.process(frame, settings, 0).unwrap().scene
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        capture::pattern,
        config::{CalibrationReference, Pattern, Source},
    };

    #[test]
    fn cadence_absorbs_startup_jitter_without_unlimited_catch_up() {
        let start = tokio::time::Instant::now();
        let period = Duration::from_secs_f64(1. / 30.);
        let fast = Duration::from_secs_f64(1. / 60.);
        assert_eq!(next_deadline(None, start, fast), start + fast);
        let first = next_deadline(None, start, period);
        let second = start + Duration::from_millis(20);
        assert!(first <= second);
        let mut deadline = next_deadline(Some(first), second, period);
        for i in 2..=30 {
            deadline = next_deadline(Some(deadline), deadline, period);
            assert_eq!(deadline, first + period * i);
        }
        let resume = start + Duration::from_secs(10);
        let after = next_deadline(Some(deadline), resume, period);
        assert_eq!(after - resume, first - start);
    }

    #[test]
    fn network_inputs_apply_image_settings_without_camera_correction() {
        for source in [
            Source::HyperHdr,
            Source::LumoUdp {
                tv_ip: std::net::Ipv4Addr::LOCALHOST,
            },
        ] {
            let mut settings = Settings {
                source,
                ..Default::default()
            };
            settings.calibration.inset = 0.1;
            settings.calibration.correction.gamma = 2.;
            settings.analysis.brightness = 0.5;
            settings.analysis.saturation = 0.;
            let mut processor = Processor::default();
            let start = Instant::now();
            for sequence in 0..5 {
                let mut bgr = vec![0; 64 * 36 * 3];
                for pixel in bgr[64 * 6 * 3..64 * 30 * 3].as_chunks_mut::<3>().0 {
                    pixel.copy_from_slice(&[50, 100, 150]);
                }
                settings.analysis.detect_bars = sequence < 4;
                let frame = Frame {
                    generation: 1,
                    sequence,
                    received: start + Duration::from_millis(sequence * 140),
                    pixels: Pixels {
                        width: 64,
                        height: 36,
                        bgr,
                    },
                };
                let result = processor.process(&frame, &settings, 0).unwrap();
                assert!(!result.scene.calibration_needs_review);
                assert_eq!(
                    result.scene.active != Rect::full(&result.corrected),
                    (2..4).contains(&sequence)
                );
                assert_eq!(result.corrected.bgr[0], 0);
                let mid = result.corrected.bgr.len() / 2;
                assert_eq!(&result.corrected.bgr[mid..mid + 3], &[54; 3]);
            }
        }
    }

    fn fixture(settings: &mut Settings, kind: Pattern, sequence: u64, base: Instant) -> Frame {
        settings.source = Source::Synthetic { pattern: kind };
        Frame {
            generation: 1,
            sequence,
            received: base + Duration::from_millis(sequence * 33),
            pixels: pattern::draw(kind, 160, 96, 0, sequence),
        }
    }

    #[test]
    fn switching_trackers_clears_history_and_reports_only_executed_paths() {
        let mut settings = Settings::default();
        let mut processor = Processor::default();
        let start = Instant::now();
        for (i, (motion, flow)) in [(true, true), (true, false), (false, true), (true, true)]
            .into_iter()
            .enumerate()
        {
            settings.lighting.algorithms.motion = motion;
            settings.lighting.algorithms.optical_flow = flow;
            let frame = fixture(&mut settings, Pattern::Comet, i as u64, start);
            let scene = processor.process(&frame, &settings, 0).unwrap().scene;
            let stats = processor.history.tracker.measurement;
            assert_eq!(stats.disabled, !motion);
            assert_eq!(
                stats.flow.is_some(),
                cfg!(feature = "flow") && motion && flow
            );
            assert!(!stats.used_flow);
            if !motion {
                assert!(scene.highlights.is_empty());
            }
        }
    }

    #[test]
    fn warp_fast_paths_match_perspective_sampling() {
        let mut calibration = Settings::default().calibration;
        let mut input = pattern::draw(Pattern::ColorBars, 1920, 1080, 0, 0);
        // High-frequency detail exposes even a single interpolation phase error.
        for (i, byte) in input.bgr.iter_mut().enumerate() {
            *byte = (i.wrapping_mul(2654435761) >> 17) as u8;
        }
        let original =
            native::warp(&input, [1920, 1080], &[1., 0., 0., 0., 1., 0., 0., 0., 1.]).unwrap();
        assert_eq!(input.bgr, original.bgr);
        let skew = [[0.2, 0.1], [0.8, 0.2], [0.9, 0.8], [0.1, 0.7]];
        for (corners, inset) in [
            (crate::config::FULL_FRAME, 0.),
            (crate::config::FULL_FRAME, 0.1),
            (skew, 0.),
            (skew, 0.05),
        ] {
            calibration.corners = corners;
            calibration.inset = inset;
            for size in [
                [1, 1],
                [1, 57],
                [101, 1],
                [161, 97],
                [320, 180],
                [480, 270],
                [640, 360],
                [641, 361],
            ] {
                let matrix =
                    image::matrix(&calibration, [input.width, input.height], size).unwrap();
                // Scaling the entire homography preserves coordinates and forces
                // the general perspective path by changing the bottom-right entry.
                let expected = native::warp(&input, size, &matrix.map(|v| v * 2.)).unwrap();
                let actual = native::warp(&input, size, &matrix).unwrap();
                let differences = actual
                    .bgr
                    .iter()
                    .zip(&expected.bgr)
                    .filter(|(a, b)| a != b)
                    .count();
                assert_eq!(differences, 0, "{size:?} {corners:?} inset={inset}");
            }
        }
    }

    #[test]
    fn skewed_calibration_projects_known_corners_and_inset() {
        let mut settings = Settings::default();
        settings.calibration.corners = [[0.2, 0.1], [0.8, 0.2], [0.9, 0.8], [0.1, 0.7]];
        let input = pattern::draw(Pattern::Gradient, 256, 256, 0, 0);
        let transform = image::matrix(&settings.calibration, [256, 256], [101, 57]).unwrap();
        let warped = native::warp(&input, [101, 57], &transform).unwrap();
        for ((x, y), [u, v]) in [(0, 0), (100, 0), (100, 56), (0, 56)]
            .into_iter()
            .zip(settings.calibration.corners)
        {
            let i = (y * 101 + x) * 3;
            assert_eq!(warped.bgr[i], 96);
            assert!((f64::from(warped.bgr[i + 1]) - v * 255.).abs() <= 1.);
            assert!((f64::from(warped.bgr[i + 2]) - u * 255.).abs() <= 1.);
        }
        settings.calibration.corners = crate::config::FULL_FRAME;
        settings.calibration.inset = 0.1;
        let transform = image::matrix(&settings.calibration, [256, 256], [101, 57]).unwrap();
        let warped = native::warp(&input, [101, 57], &transform).unwrap();
        assert!((25..=26).contains(&warped.bgr[2]));
        assert!((229..=230).contains(warped.bgr.last().unwrap()));
        assert_eq!(
            image::correct(input.clone(), &settings.calibration.correction).bgr,
            input.bgr
        );
    }

    #[test]
    fn correction_tracks_edits_and_preserves_the_rectified_preview() {
        let mut settings = Settings::default();
        let mut processor = Processor::default();
        let base = Instant::now();
        for (i, gamma) in [1., 1.2, 1.2, 0.8, 1.].into_iter().enumerate() {
            let frame = fixture(&mut settings, Pattern::Gradient, i as u64, base);
            settings.calibration.correction.gamma = gamma;
            let result = processor.process(&frame, &settings, 0).unwrap();
            assert_eq!(
                Arc::ptr_eq(&result.rectified, &result.corrected),
                gamma == 1.
            );
            let expected = image::correct(
                (*result.rectified).clone(),
                &settings.calibration.correction,
            );
            assert_eq!(result.corrected.bgr, expected.bgr);
            if gamma != 1. {
                assert_ne!(result.rectified.bgr, result.corrected.bgr);
            }
        }
    }

    #[test]
    fn calibration_is_reviewed_after_source_or_aspect_change() {
        let mut settings = Settings::default();
        settings.calibration.inset = 0.1;
        assert!(
            settings
                .calibration
                .needs_review(&settings.source, [640, 360])
        );
        settings.calibration.reference = Some(CalibrationReference {
            source: settings.source.clone(),
            size: [640, 360],
        });
        assert!(
            !settings
                .calibration
                .needs_review(&settings.source, [1280, 720])
        );
        assert!(
            settings
                .calibration
                .needs_review(&settings.source, [640, 480])
        );
        assert!(settings.calibration.needs_review(
            &Source::File {
                path: "/video.mp4".into(),
                looping: true
            },
            [640, 360]
        ));
    }

    #[test]
    fn diagonal_comet_survives_skipped_frames_at_high_detail() {
        let start = Instant::now();
        let mut settings = Settings::default();
        settings.analysis = settings.analysis.effective(Profile::HighDetail);
        let mut processor = Processor::default();
        for sequence in [8, 11, 15, 18, 22, 29] {
            let frame = Frame {
                generation: 1,
                sequence,
                received: start + Duration::from_secs_f64(sequence as f64 / 30.),
                pixels: pattern::draw(Pattern::DiagonalComet, 640, 360, 0, sequence),
            };
            let scene = processor.process(&frame, &settings, 0).unwrap().scene;
            let moving = scene
                .highlights
                .iter()
                .any(|h| h.velocity > 0.3 && h.velocity_y < -0.6);
            assert_eq!(moving, matches!(sequence, 18 | 22), "frame {sequence}");
        }
    }

    #[test]
    fn high_detail_tracks_a_highlight_lost_at_quality_resolution() {
        let start = Instant::now();
        for profile in [Profile::Quality, Profile::HighDetail] {
            let mut settings = Settings::default();
            settings.analysis = settings.analysis.effective(profile);
            let mut processor = Processor::default();
            for sequence in 0..8 {
                let mut pixels = Pixels {
                    width: 640,
                    height: 360,
                    bgr: vec![30; 640 * 360 * 3],
                };
                let x = 200 + sequence as usize * 6;
                for y in 120..122 {
                    let offset = (y * 640 + x) * 3;
                    pixels.bgr[offset..offset + 6].fill(255);
                }
                let frame = Frame {
                    generation: 1,
                    sequence,
                    received: start + Duration::from_millis(sequence * 33),
                    pixels,
                };
                let scene = processor.process(&frame, &settings, 0).unwrap().scene;
                if profile == Profile::Quality {
                    assert!(scene.highlights.is_empty());
                } else if sequence == 7 {
                    assert_eq!(scene.highlights.len(), 1);
                    assert!(scene.highlights[0].velocity > 0.25);
                    assert_eq!(scene.highlights[0].velocity_y, 0.);
                }
            }
        }
    }

    #[test]
    fn compact_palette_preserves_scene_json() {
        let mut settings = Settings::default();
        let frame = fixture(&mut settings, Pattern::ColorBars, 0, Instant::now());
        let scene = Processor::default()
            .process(&frame, &settings, 0)
            .unwrap()
            .scene;
        let json = serde_json::to_value(&scene).unwrap();
        assert_eq!(
            json["affinity"].as_array().unwrap().len(),
            scene.cells.len()
        );
        for (i, slot) in scene.affinity.iter().enumerate() {
            let mut expected = [0_f32; 5];
            expected[slot.index()] = 1.;
            assert_eq!(json["affinity"][i], serde_json::json!(expected));
        }
        for (i, color) in scene.palette.iter().enumerate() {
            assert_eq!(
                json["palette"][i],
                serde_json::json!({"rgb":color.rgb,"weight":color.weight})
            );
            assert_eq!(color.lab, crate::color::oklab(color.rgb));
        }
    }

    #[test]
    fn spatial_fixtures_cover_palette_order_channels_and_motion() {
        use Pattern::*;
        let mut settings = Settings::default();
        settings.analysis.size = [161, 97];
        settings.analysis.grid = [31, 17];
        let time = Instant::now();
        for kind in [SolidColor, ColorBars, Gradient, MovingObject, ColorCycle] {
            let mut processor = Processor::default();
            let first = fixture(&mut settings, kind, 0, time);
            let scene = processor.process(&first, &settings, 0).unwrap().scene;
            assert_eq!(scene.cells.len(), 31 * 17);
            assert!(
                (scene.palette.iter().map(|color| color.weight).sum::<f32>() - 1.).abs() < 1e-4
            );
            assert!(
                scene
                    .affinity
                    .iter()
                    .all(|slot| slot.index() < scene.palette.len())
            );
            match kind {
                SolidColor => {
                    assert_eq!(scene.palette.len(), 1);
                    assert!(
                        scene
                            .cells
                            .iter()
                            .all(|cell| cell.rgb[0] > cell.rgb[1] && cell.rgb[1] > cell.rgb[2])
                    );
                }
                ColorBars => {
                    assert!(scene.cells[21].rgb[0] > 0.99 && scene.cells[21].rgb[2] < 0.01);
                    assert!(scene.cells[25].rgb[2] > 0.99 && scene.cells[25].rgb[0] < 0.01);
                }
                Gradient => assert!(
                    scene.cells[..31]
                        .windows(2)
                        .all(|pair| pair[0].rgb[0] <= pair[1].rgb[0])
                ),
                MovingObject => {
                    let later = fixture(&mut settings, kind, 15, time);
                    let moved = processor.process(&later, &settings, 0).unwrap().scene;
                    let light_x = |scene: &SceneState| {
                        scene
                            .cells
                            .iter()
                            .enumerate()
                            .filter(|(_, c)| c.luminance > 0.3)
                            .map(|(i, _)| i % 31)
                            .max()
                            .unwrap()
                    };
                    assert!(light_x(&moved) > light_x(&scene));
                }
                ColorCycle => {
                    let mut before_wrap = fixture(&mut settings, kind, 359, time);
                    let mut wrap = fixture(&mut settings, kind, 360, time);
                    before_wrap.generation += 1;
                    wrap.generation += 1;
                    let before = processor.process(&before_wrap, &settings, 0).unwrap().scene;
                    let after = processor.process(&wrap, &settings, 0).unwrap().scene;
                    assert!((before.palette[0].rgb[0] - after.palette[0].rgb[0]).abs() < 0.001);
                    assert!(before.palette[0].rgb[2] < 0.005);
                    assert_eq!(after.events.global_flash, 0.);
                }
                _ => unreachable!(),
            }
        }
        let pixels = Pixels {
            width: 7,
            height: 5,
            bgr: {
                let mut data = vec![0; 7 * 5 * 3];
                data[7 * 5 * 3 - 1] = 255;
                data
            },
        };
        let (_, weights, brightness, _) = image::spatial(&pixels, Rect::full(&pixels), [3, 2]);
        assert!((weights.iter().sum::<f32>() - 1.).abs() < 1e-6);
        assert!((brightness - 0.2126 / 35.).abs() < 1e-6);
    }

    #[test]
    fn letterbox_persists_through_black_and_releases_with_hysteresis() {
        let mut settings = Settings::default();
        let base = Instant::now();
        let mut processor = Processor::default();
        let mut rect = None;
        for i in 0..=191 {
            let frame = fixture(&mut settings, Pattern::Letterbox, i, base);
            let scene = processor.process(&frame, &settings, 0).unwrap().scene;
            match i {
                0 | 191 => assert_eq!(scene.active.height, 180),
                8 => {
                    assert!((20..=24).contains(&scene.active.y));
                    rect = Some(scene.active);
                }
                130 => {
                    assert_eq!(Some(scene.active), rect);
                    assert_eq!(scene.brightness, 0.);
                }
                181 => assert_eq!(Some(scene.active), rect),
                _ => {}
            }
        }
    }

    #[test]
    fn confirms_local_and_global_pulses_and_rejects_cuts_and_discontinuities() {
        let mut settings = Settings::default();
        let base = Instant::now();
        let mut processor = Processor::default();
        let mut previous_flash = None;
        for i in [59, 60, 61, 62, 119, 120, 121, 122] {
            let frame = fixture(&mut settings, Pattern::Lightning, i, base);
            let scene = processor.process(&frame, &settings, 0).unwrap().scene;
            let events = &scene.events;
            if matches!(i, 62 | 122) {
                assert!(Arc::ptr_eq(
                    previous_flash.as_ref().unwrap(),
                    scene.last_flash.as_ref().unwrap()
                ));
            }
            previous_flash = scene.last_flash.clone();
            match i {
                61 => {
                    assert_eq!(events.local_event_id, Some(1));
                    assert_eq!(events.global_flash, 0.);
                    assert!(
                        events.local_flash[0] > 0.8 && *events.local_flash.last().unwrap() == 0.
                    );
                }
                121 => {
                    assert_eq!(events.global_event_id, Some(2));
                    assert!(events.global_flash > 0.8);
                }
                _ => assert!(events.local_event_id.is_none() && events.global_event_id.is_none()),
            }
        }
        let mut cuts = Processor::default();
        for i in 89..=98 {
            let frame = fixture(&mut settings, Pattern::SceneCuts, i, base);
            let scene = cuts.process(&frame, &settings, 0).unwrap().scene;
            assert_eq!(scene.events.global_flash, 0.);
            assert_eq!(scene.events.cut, i == 96);
        }
        let pulse = fixture(&mut settings, Pattern::Lightning, 120, base);
        let scene = cuts.process(&pulse, &settings, 0).unwrap().scene;
        assert!(!scene.events.cut && scene.events.global_event_id.is_none());
        let mut replacement = fixture(&mut settings, Pattern::Lightning, 121, base);
        replacement.generation = 2;
        let scene = cuts.process(&replacement, &settings, 0).unwrap().scene;
        assert!(scene.events.changes.iter().all(|&value| value == 0.));
    }
}
