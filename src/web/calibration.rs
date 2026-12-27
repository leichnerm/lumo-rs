mod lut;
use super::*;
use crate::{
    capture::{self, Frame, Pixels, native},
    config::{Calibration, Correction},
    vision::{highlights::Tracker, image},
};
use std::sync::OnceLock;

const GRAY: [[u8; 3]; 5] = [[0; 3], [64; 3], [128; 3], [192; 3], [255; 3]];
const RAMPS: [[[u8; 3]; 5]; 3] = [
    GRAY,
    [[0; 3], [32; 3], [64; 3], [96; 3], [128; 3]],
    [[96; 3], [136; 3], [176; 3], [216; 3], [255; 3]],
];
const COLORS: [[u8; 3]; 5] = [
    [192, 32, 32],
    [32, 192, 32],
    [32, 32, 192],
    [128; 3],
    [224; 3],
];
const SHADOWS: [[u8; 3]; 5] = [[0; 3], [12; 3], [24; 3], [40; 3], [64; 3]];
const MIXED: [[u8; 3]; 5] = [
    [32, 192, 192],
    [192, 32, 192],
    [192, 192, 32],
    [224, 112, 32],
    [96, 48, 176],
];
const MOTION_FRAMES: usize = 40;
const LUT_FRAME: usize = 5;
const MOTION_START: usize = 6;
const RAMP_FRAMES: [usize; 3] = [1, 3, 4];

#[derive(Clone, Copy, Default)]
enum Stage {
    #[default]
    Anchors,
    Brightness(usize),
    Color,
    Lut,
    Motion(Instant),
}

#[derive(Default)]
pub(super) struct Target {
    stage: watch::Sender<Stage>,
    running: Mutex<()>,
    media: Mutex<Option<(SocketAddr, tokio::task::JoinHandle<()>)>>,
    images: OnceLock<Option<Vec<Vec<u8>>>>,
}

fn draw(index: usize) -> Pixels {
    let mut bgr = Vec::with_capacity(640 * 360 * 3);
    for y in 0..360usize {
        for x in 0..640usize {
            let rgb = match index {
                0 => {
                    let side = x.abs_diff(64) < 24 || x.abs_diff(575) < 24;
                    let top = y.abs_diff(48) < 20;
                    if (side && (top || y.abs_diff(311) < 20)) || (top && x.abs_diff(320) < 24) {
                        [0; 3]
                    } else {
                        [255; 3]
                    }
                }
                LUT_FRAME => lut::draw(y / 40 * 16 + x / 40),
                1 => GRAY[x / 128],
                3 | 4 => RAMPS[index - 2][x / 128],
                2 => [SHADOWS, COLORS, MIXED][y / 120][x / 128],
                _ if x.abs_diff(48 + (index - MOTION_START) * 14) < 16 && y.abs_diff(180) < 16 => {
                    [255; 3]
                }
                _ => [24; 3],
            };
            bgr.extend(rgb.into_iter().rev());
        }
    }
    Pixels {
        width: 640,
        height: 360,
        bgr,
    }
}

pub(super) async fn stream(State(app): State<App>) -> Result<Response, ApiError> {
    let service = app.clone();
    tokio::task::spawn_blocking(move || {
        let images = &service.0.target.images;
        images.get_or_init(|| {
            (0..MOTION_START + MOTION_FRAMES)
                .map(|i| native::jpeg(&draw(i)))
                .collect()
        });
    })
    .await
    .map_err(ApiError::internal)?;
    if app.0.target.images.get().is_none_or(Option::is_none) {
        return Err(failed("Could not encode calibration targets."));
    }
    let stage = app.0.target.stage.subscribe();
    let shutdown = app.0.shutdown.clone();
    let frames = futures_util::stream::unfold((app, stage, 0u64), move |(app, stage, n)| {
        let mut stop = shutdown.clone();
        async move {
            if *stop.borrow() {
                return None;
            }
            tokio::select! {
                _ = stop.changed() => return None,
                _ = tokio::time::sleep(Duration::from_millis(33)) => {}
            }
            let index = match *stage.borrow() {
                Stage::Anchors => 0,
                Stage::Brightness(i) => RAMP_FRAMES[i],
                Stage::Color => 2,
                Stage::Lut => LUT_FRAME,
                Stage::Motion(start) => {
                    MOTION_START + (start.elapsed().as_millis() / 40) as usize % MOTION_FRAMES
                }
            };
            let jpeg = &app.0.target.images.get()?.as_ref()?[index];
            let part = capture::mjpeg_part(jpeg, 0, n, None);
            Some((Ok::<_, std::convert::Infallible>(part), (app, stage, n + 1)))
        }
    });
    Ok((
        [
            (
                header::CONTENT_TYPE,
                "multipart/x-mixed-replace; boundary=lumo",
            ),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Body::from_stream(frames),
    )
        .into_response())
}

pub(super) async fn airplay(State(app): State<App>) -> Result<Json<Value>, ApiError> {
    let ip =
        super::lan_ip().ok_or_else(|| failed("Connect to a private IPv4 network and retry."))?;
    let mut media = app.0.target.media.lock().await;
    if let Some((address, task)) = &*media
        && address.ip() == ip
        && !task.is_finished()
    {
        return Ok(Json(
            json!({"url":format!("http://{address}/calibration.mp4")}),
        ));
    }
    let listener = tokio::net::TcpListener::bind((ip, 0))
        .await
        .map_err(|_| failed("Could not start the AirPlay video server."))?;
    let address = listener
        .local_addr()
        .map_err(|_| failed("Could not determine the video address."))?;
    let mut shutdown = app.0.shutdown.clone();
    let task = tokio::spawn(async move {
        let media_only = Router::new().route("/calibration.mp4", get(video));
        let _ = axum::serve(listener, media_only)
            .with_graceful_shutdown(async move {
                let _ = shutdown.wait_for(|stop| *stop).await;
            })
            .await;
    });
    if let Some((_, previous)) = media.replace((address, task)) {
        previous.abort();
    }
    Ok(Json(
        json!({"url":format!("http://{address}/calibration.mp4")}),
    ))
}

// AirPlay receivers fetch the generated chart directly, without a browser session.
pub(super) async fn video(headers: axum::http::HeaderMap) -> Response {
    let Some(asset) = Assets::get("calibration.mp4") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let bytes = axum::body::Bytes::from(asset.data.into_owned());
    let len = bytes.len();
    let mut response = Response::builder()
        .header(header::CONTENT_TYPE, "video/mp4")
        .header(header::ACCEPT_RANGES, "bytes");
    let Some(range) = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("bytes="))
        .and_then(|s| s.split_once('-'))
    else {
        return response.body(Body::from(bytes)).unwrap();
    };
    let (start, end) = match range {
        ("", suffix) => (len.saturating_sub(suffix.parse().unwrap_or(0)), len),
        (start, end) => (
            start.parse().unwrap_or(len),
            if end.is_empty() {
                len
            } else {
                end.parse::<usize>()
                    .map_or(0, |n| n.saturating_add(1).min(len))
            },
        ),
    };
    if start >= end {
        return response
            .status(StatusCode::RANGE_NOT_SATISFIABLE)
            .header(header::CONTENT_RANGE, format!("bytes */{len}"))
            .body(Body::empty())
            .unwrap();
    }
    response = response.status(StatusCode::PARTIAL_CONTENT).header(
        header::CONTENT_RANGE,
        format!("bytes {start}-{}/{len}", end - 1),
    );
    response.body(Body::from(bytes.slice(start..end))).unwrap()
}

pub(super) async fn stage_events(State(app): State<App>) -> impl IntoResponse {
    use axum::response::{Sse, sse::Event};
    let stages = app.0.target.stage.subscribe();
    let stream = futures_util::stream::unfold(
        (stages, app.0.shutdown.clone(), true),
        |(mut stages, mut stop, initial)| async move {
            if *stop.borrow() {
                return None;
            }
            if !initial {
                tokio::select! {
                    _=stop.changed()=>return None,
                    changed=stages.changed()=>changed.ok()?,
                }
            }
            let seconds = match *stages.borrow_and_update() {
                Stage::Anchors => "0",
                Stage::Brightness(i) => ["20", "80", "100"][i],
                Stage::Color => "40",
                Stage::Lut => "120",
                Stage::Motion(_) => "60",
            };
            Some((
                Ok::<_, std::convert::Infallible>(Event::default().data(seconds)),
                (stages, stop, false),
            ))
        },
    );
    Sse::new(stream).keep_alive(Default::default())
}

fn failed(message: &str) -> ApiError {
    ApiError(StatusCode::UNPROCESSABLE_ENTITY, message.into())
}

fn rectified(frame: &Frame, calibration: &Calibration) -> Option<Pixels> {
    let input = &frame.pixels;
    let size = [320, 180];
    let matrix = image::matrix(calibration, [input.width, input.height], size)?;
    native::warp(input, size, &matrix)
}

type Samples = [[f32; 3]; 5];

fn samples(pixels: &Pixels, row: usize) -> Samples {
    std::array::from_fn(|i| {
        let mut sums = [0.; 3];
        for y in row * 60 + 14..row * 60 + 46 {
            for x in 16..48 {
                let offset = (y * 320 + i * 64 + x) * 3;
                for (c, sum) in sums.iter_mut().enumerate() {
                    *sum += pixels.bgr[offset + 2 - c] as f32;
                }
            }
        }
        sums.map(|v| v / (32. * 32. * 255.))
    })
}

fn separated(levels: [f32; 5], gap: f32) -> bool {
    levels.windows(2).all(|pair| pair[1] - pair[0] >= gap)
}

fn corrected_ramp(gray: Samples, correction: &Correction) -> [f32; 5] {
    gray.map(|rgb| {
        let corrected = std::array::from_fn(|c| image::correct_channel(rgb[c], c, correction));
        image::luminance(corrected)
    })
}

// Search on stripe means. Keep the same transfer function as live processing.
fn fit(gray: Samples, reference: [[u8; 3]; 5], colors: Option<Samples>) -> Option<Correction> {
    let levels = gray.map(image::luminance);
    if !separated(levels, 1.5 / 255.) {
        return None;
    }
    let mut patches: Vec<_> = gray.into_iter().zip(reference).collect();
    if let Some(colors) = colors {
        if !color_chart(&colors) {
            return None;
        }
        patches.extend(colors.into_iter().zip(COLORS));
    }
    let mut best = None;
    let mut loss = f32::INFINITY;
    let floor = levels[0].min(0.5);
    for black_level in [0., floor * 0.5, floor * 0.9, floor, (floor + 0.01).min(0.5)] {
        for step in 10..=50 {
            let gamma = step as f32 / 20.;
            let mut candidate = Correction {
                black_level,
                gamma,
                ..Default::default()
            };
            let mut error = 0.;
            for c in 0..3 {
                let mut min_error = f32::INFINITY;
                let mut best_gain = 1.;
                for k in 13..=200 {
                    candidate.gains[c] = k as f32 / 50.;
                    let mut cost = 0.;
                    for (observed, expected) in &patches {
                        let value = image::correct_channel(observed[c], c, &candidate);
                        cost += (value - expected[c] as f32 / 255.).powi(2);
                    }
                    if cost < min_error {
                        min_error = cost;
                        best_gain = candidate.gains[c];
                    }
                }
                candidate.gains[c] = best_gain;
                error += min_error;
            }
            if error < loss && separated(corrected_ramp(gray, &candidate), 0.025) {
                loss = error;
                best = Some(candidate);
            }
        }
    }
    best.filter(|_| loss <= patches.len() as f32 * 3. * 0.12f32.powi(2))
}

type Patch = [[u8; 3]; 3];

fn report(correction: &Correction, patches: &[([f32; 3], [u8; 3])]) -> Vec<Patch> {
    let mut rows: Vec<_> = patches
        .iter()
        .map(|&(raw, target)| [target, raw.map(|v| (v * 255.).round() as u8), [0; 3]])
        .collect();
    let pixels = Pixels {
        width: rows.len() as u32,
        height: 1,
        bgr: rows
            .iter()
            .flat_map(|row| row[1].into_iter().rev())
            .collect(),
    };
    let corrected = image::correct(pixels, correction);
    for (row, &[b, g, r]) in rows.iter_mut().zip(corrected.bgr.as_chunks::<3>().0) {
        row[2] = [r, g, b];
    }
    rows
}

fn error(rows: &[Patch]) -> f32 {
    let sum: f32 = rows
        .iter()
        .map(|[target, _, result]| {
            (0..3)
                .map(|i| (target[i] as f32 - result[i] as f32).powi(2))
                .sum::<f32>()
        })
        .sum();
    (sum / (rows.len() * 3) as f32).sqrt() / 255.
}

fn detailed_fit(
    gray: Samples,
    reference: [[u8; 3]; 5],
    [shadows, colors, mixed]: [Samples; 3],
) -> Option<(Correction, Vec<Patch>)> {
    let base = fit(gray, reference, Some(colors))?;
    let mut patches: Vec<_> = gray.into_iter().zip(reference).collect();
    // Older players show identical stripes in all three rows.
    if !(0..3).all(|i| (0..3).all(|j| i == j || mixed[i][j] - mixed[i][i] > 0.04)) {
        patches.extend(colors.into_iter().zip(COLORS));
        let rows = report(&base, &patches);
        return Some((base, rows));
    }
    patches.extend(shadows.into_iter().zip(SHADOWS));
    let chromatic: Vec<_> = colors
        .into_iter()
        .zip(COLORS)
        .chain(mixed.into_iter().zip(MIXED))
        .collect();
    patches.extend_from_slice(&chromatic);
    let fallback = report(&base, &patches);
    let usable = |a: [f32; 3], b: [f32; 3]| (0..3).all(|c| b[c] - a[c] >= 1.5 / 255.);
    if reference != GRAY || !gray.windows(2).all(|p| usable(p[0], p[1])) {
        return (error(&fallback) <= 0.12).then_some((base, fallback));
    }
    let knot = |[r, g, b]: [f32; 3], v: u8| [r, g, b, v as f32 / 255.];
    let mut knots = vec![knot(gray[0], 0)];
    let mut last = gray[0];
    for (raw, target) in shadows.into_iter().zip(SHADOWS).skip(1).take(3) {
        if usable(last, raw) && usable(raw, gray[1]) {
            knots.push(knot(raw, target[0]));
            last = raw;
        }
    }
    for (raw, target) in gray.into_iter().zip(GRAY).skip(1) {
        knots.push(knot(raw, target[0]));
    }
    let mut correction = Correction {
        profile: Some(config::ColorProfile {
            knots,
            mix: [[0.; 2]; 3],
        }),
        ..Default::default()
    };
    // Ridge regression on two color differences leaves the neutral axis fixed.
    let (mut xx, mut xy, mut yy) = (0.04, 0., 0.04);
    let mut rhs = [[0.; 2]; 3];
    for (raw, target) in chromatic {
        let rgb: [f32; 3] = std::array::from_fn(|c| image::correct_channel(raw[c], c, &correction));
        let (x, y) = (rgb[0] - rgb[1], rgb[2] - rgb[1]);
        xx += x * x;
        xy += x * y;
        yy += y * y;
        for c in 0..3 {
            let residual = target[c] as f32 / 255. - rgb[c];
            rhs[c][0] += x * residual;
            rhs[c][1] += y * residual;
        }
    }
    let det = xx * yy - xy * xy;
    correction.profile.as_mut()?.mix = rhs.map(|[a, b]| {
        [(a * yy - b * xy) / det, (b * xx - a * xy) / det].map(|v| v.clamp(-0.5, 0.5))
    });
    let rows = report(&correction, &patches);
    if error(&fallback) < error(&rows) {
        return (error(&fallback) <= 0.12).then_some((base, fallback));
    }
    (error(&rows) <= 0.12).then_some((correction, rows))
}

fn color_chart(values: &Samples) -> bool {
    (0..3).all(|i| (0..3).all(|j| i == j || values[i][i] - values[i][j] > 0.04))
}

struct Session<'a>(&'a App);

impl Drop for Session<'_> {
    fn drop(&mut self) {
        let app = &self.0.0;
        app.target.stage.send_replace(Stage::Anchors);
        let state = app.snapshot.borrow();
        app.capture.configure(
            &state.settings.source,
            state.desired_running && state.settings.input.mode != crate::config::InputMode::Music,
        );
    }
}

fn check(app: &App, revision: u64) -> Result<(), ApiError> {
    let state = app.0.snapshot.borrow();
    if state.settings.revision != revision
        || state.settings.input.mode == crate::config::InputMode::Music
        || !state.desired_running
        || *app.0.shutdown.borrow()
    {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "Settings or processing changed. Retry calibration.".into(),
        ));
    }
    if app.0.target.stage.receiver_count() == 0 {
        return Err(failed("Play the calibration video on the TV first."));
    }
    Ok(())
}

async fn observe<T: Send + 'static>(
    app: &App,
    revision: u64,
    stage: Stage,
    generation: Option<u64>,
    message: &str,
    mut inspect: impl FnMut(&Frame) -> Option<T> + Send + 'static,
) -> Result<(u64, T), ApiError> {
    check(app, revision)?;
    app.0.target.stage.send_replace(stage);
    let after = Instant::now() + Duration::from_millis(650);
    let frames = app.0.capture.frames();
    let mut changes = frames.changes();
    let mut last = None;
    let wait = async {
        loop {
            changes
                .changed()
                .await
                .map_err(|_| failed("Camera stopped."))?;
            check(app, revision)?;
            let Some(frame) = frames.peek() else { continue };
            if generation.is_some_and(|id| id != frame.generation) {
                return Err(failed("Camera restarted during calibration."));
            }
            if frame.received < after || last == Some(frame.sequence) {
                continue;
            }
            last = Some(frame.sequence);
            let id = frame.generation;
            let (returned, result) = tokio::task::spawn_blocking(move || {
                let result = inspect(&frame);
                (inspect, result)
            })
            .await
            .map_err(ApiError::internal)?;
            inspect = returned;
            if let Some(value) = result {
                return Ok((id, value));
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(6), wait)
        .await
        .map_err(|_| ApiError(StatusCode::REQUEST_TIMEOUT, message.into()))?
}

async fn chart(
    app: &App,
    revision: u64,
    generation: u64,
    calibration: &Calibration,
    stage: Stage,
    message: &str,
) -> Result<[Samples; 3], ApiError> {
    let geometry = calibration.clone();
    let mut readings = Vec::new();
    let (_, mean) = observe(
        app,
        revision,
        stage,
        Some(generation),
        message,
        move |frame| {
            let pixels = rectified(frame, &geometry)?;
            let rows: [Samples; 3] = std::array::from_fn(|i| samples(&pixels, i));
            let values = rows[1];
            let valid = match stage {
                Stage::Brightness(_) => separated(values.map(image::luminance), 1. / 255.),
                Stage::Color => color_chart(&values),
                _ => false,
            };
            if !valid {
                readings.clear();
                return None;
            }
            readings.push(rows);
            if readings.len() < 5 {
                return None;
            }
            let mut mean = [[[0.; 3]; 5]; 3];
            for sample in &readings {
                for (sum, value) in mean
                    .as_flattened_mut()
                    .as_flattened_mut()
                    .iter_mut()
                    .zip(sample.as_flattened().as_flattened())
                {
                    *sum += value / 5.;
                }
            }
            readings.clear();
            if let Stage::Brightness(i) = stage {
                fit(mean[1], RAMPS[i], None)?;
            }
            Some(mean)
        },
    )
    .await?;
    Ok(mean)
}

struct Trial {
    patches: Vec<Patch>,
    generation: u64,
    calibration: Calibration,
    score: f64,
    fps: f64,
    tracks: u32,
    size: [u32; 2],
}

async fn measure(app: &App, revision: u64, source: &Source) -> Result<Trial, ApiError> {
    check(app, revision)?;
    {
        let state = app.0.snapshot.borrow();
        if state.settings.revision != revision
            || state.settings.input.mode == crate::config::InputMode::Music
            || !state.desired_running
        {
            return Err(failed("Camera changed."));
        }
        app.0.capture.configure(source, true);
    }
    let (generation, (corners, size)) = observe(
        app,
        revision,
        Stage::Anchors,
        None,
        "TV markers missing. Show the entire target and keep the camera still.",
        |frame| {
            let p = &frame.pixels;
            Some((native::target(p)?, [p.width, p.height]))
        },
    )
    .await?;
    let mut calibration = Calibration {
        corners,
        inset: 0.,
        reference: None,
        correction: Correction::default(),
    };
    let mut selected = None;
    for (i, reference) in RAMPS.into_iter().enumerate() {
        let result = chart(
            app,
            revision,
            generation,
            &calibration,
            Stage::Brightness(i),
            "Gray chart timed out.",
        )
        .await;
        match result {
            Ok(gray) => {
                selected = Some((gray[1], reference));
                break;
            }
            Err(error) if error.0 == StatusCode::REQUEST_TIMEOUT => continue,
            Err(error) => return Err(error),
        }
    }
    let (gray,reference)=selected.ok_or_else(||failed("All three gray charts failed. Check that the TV switches from markers to stripes and that the screen is free of glare."))?;
    let colors = chart(
        app,
        revision,
        generation,
        &calibration,
        Stage::Color,
        "Color chart missing or excessive color error.",
    )
    .await?;
    let (correction, patches) =
        tokio::task::spawn_blocking(move || detailed_fit(gray, reference, colors))
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(|| {
                failed("Excessive calibration error. Check exposure and color settings.")
            })?;
    calibration.correction = correction;
    let geometry = calibration.clone();
    let mut tracker = Tracker::default();
    let mut first = None;
    let mut count = 0;
    let mut tracks = 0;
    let mut previous = None;
    let mut tested = 0;
    let (_, (tracks, fps, tested)) = observe(
        app,
        revision,
        Stage::Motion(Instant::now()),
        Some(generation),
        "Motion test failed. Check camera focus and TV playback.",
        move |frame| {
            let pixels = image::correct(rectified(frame, &geometry)?, &geometry.correction);
            let elapsed = frame
                .received
                .duration_since(*first.get_or_insert(frame.received))
                .as_secs_f64();
            count += 1;
            // Decimate camera repeats so the 25 Hz target advances between tracker updates.
            if previous
                .is_some_and(|time| frame.received.duration_since(time) < Duration::from_millis(55))
            {
                return None;
            }
            previous = Some(frame.received);
            tested += 1;
            let (spots, _) =
                tracker.update(&pixels, image::Rect::full(&pixels), frame.received, false);
            if spots.iter().any(|spot| {
                !spot.exited && (spot.position[1] - 0.5).abs() < 0.06 && spot.velocity > 0.15
            }) {
                tracks += 1;
            }
            if elapsed < 2. || tracks < 3 {
                return None;
            }
            Some((tracks, (count - 1) as f64 / elapsed, tested))
        },
    )
    .await?;
    let score = tracks as f64 / tested.max(1) as f64
        + fps.min(60.) / 60.
        + (size[0] as f64 / 1920.).min(1.);
    Ok(Trial {
        patches,
        generation,
        calibration,
        score,
        fps,
        tracks,
        size,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Request {
    #[serde(default)]
    use_lut: bool,
    expected_revision: u64,
}

pub(super) async fn run(
    State(app): State<App>,
    Json(request): Json<Request>,
) -> Result<Json<Value>, ApiError> {
    let _lock = app
        .0
        .target
        .running
        .try_lock()
        .map_err(|_| ApiError(StatusCode::CONFLICT, "Calibration already running.".into()))?;
    let revision = request.expected_revision;
    check(&app, revision)?;
    let current = app.0.snapshot.borrow().settings.source.clone();
    let Source::Camera { index, .. } = current else {
        return Err(failed("Select a USB camera first."));
    };
    let _session = Session(&app);
    let modes = tokio::task::spawn_blocking(native::devices)
        .await
        .map_err(ApiError::internal)?;
    let candidate = modes
        .into_iter()
        .find(|d| d.index == index)
        .into_iter()
        .flat_map(|d| d.modes)
        .filter(|m| {
            (160..=3840).contains(&m.width)
                && (120..=2160).contains(&m.height)
                && m.min_fps <= 60.
                && m.max_fps >= 24.
        })
        .max_by_key(|m| {
            (
                m.max_fps.min(60.).round() as u32,
                std::cmp::Reverse(m.width.abs_diff(1920) + m.height.abs_diff(1080)),
            )
        })
        .map(|m| Source::Camera {
            index,
            width: m.width,
            height: m.height,
            fps: m.max_fps.min(60.).round() as u32,
        });
    let mut source = current.clone();
    let mut result = measure(&app, revision, &current).await;
    if let Some(other) = candidate.filter(|s| s != &current) {
        let trial = measure(&app, revision, &other).await;
        if trial
            .as_ref()
            .is_ok_and(|t| result.as_ref().map_or(true, |r| t.score > r.score))
        {
            source = other;
            result = trial;
        } else if result.is_ok() {
            result = measure(&app, revision, &current).await;
        }
    }
    let mut trial = result?;
    let lut_errors = if request.use_lut {
        Some(lut::calibrate(&app, revision, &mut trial).await?)
    } else {
        None
    };
    check(&app, revision)?;
    let profile = if trial.size[0] >= 1280 && trial.fps >= 24. {
        "highDetail"
    } else {
        "quality"
    };
    let edit = Edit {
        expected_revision: revision,
        changes: json!({"source":source,"calibration":trial.calibration,"analysis":{"profile":profile}}),
    };
    let Json(settings) = commit(app.clone(), edit, Some(trial.generation)).await?;
    Ok(Json(
        json!({"settings":settings,"lutErrors":lut_errors,"patches":trial.patches,"motionFrames":trial.tracks,"sampleFps":trial.fps,"captureSize":trial.size}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Regenerates the bundled AirPlay video with FFmpeg"]
    fn export_calibration_video() {
        use std::{
            io::Write,
            process::{Command, Stdio},
        };
        let mut encoder = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "bgr24",
                "-s",
                "640x360",
                "-r",
                "25",
                "-i",
                "pipe:0",
                "-vf",
                "scale=flags=accurate_rnd+bitexact",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-crf",
                "12",
                "-g",
                "25",
                "-movflags",
                "+faststart",
                "frontend/public/calibration.mp4",
            ])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = encoder.stdin.take().unwrap();
        let frames: Vec<_> = (0..MOTION_START + MOTION_FRAMES).map(draw).collect();
        for stage in 0..7 {
            for tick in 0..500 {
                let index = if stage == 3 {
                    MOTION_START + tick % MOTION_FRAMES
                } else {
                    [0, 1, 2, MOTION_START, 3, 4, LUT_FRAME][stage]
                };
                input.write_all(&frames[index].bgr).unwrap();
            }
        }
        drop(input);
        assert!(encoder.wait().unwrap().success());
    }

    #[test]
    fn detailed_chart_samples_all_rows_in_rgb_order() {
        let pixels = native::warp(
            &draw(2),
            [320, 180],
            &image::matrix(
                &Calibration {
                    corners: config::FULL_FRAME,
                    inset: 0.,
                    reference: None,
                    correction: Correction::default(),
                },
                [640, 360],
                [320, 180],
            )
            .unwrap(),
        )
        .unwrap();
        let rows = std::array::from_fn(|i| samples(&pixels, i));
        for (row, target) in rows.iter().zip([SHADOWS, COLORS, MIXED]) {
            assert_eq!(row.map(|rgb| rgb.map(|v| (v * 255.).round() as u8)), target);
        }
        let gray = GRAY.map(|rgb| rgb.map(|v| v as f32 / 255.));
        let (_, patches) = detailed_fit(gray, GRAY, rows).unwrap();
        assert_eq!(patches.len(), 20);
        assert_eq!(error(&patches), 0.);
    }

    #[test]
    fn neutralizes_blue_shadows_without_erasing_dark_blue() {
        let camera = |rgb: [u8; 3]| {
            let [r, g, b] = rgb.map(|v| v as f32 / 255.);
            [
                0.02 + 0.86 * r + 0.06 * g,
                0.02 + 0.92 * g,
                0.11 + 0.78 * b + 0.06 * r,
            ]
        };
        let gray = GRAY.map(camera);
        let charts = [SHADOWS, COLORS, MIXED].map(|row| row.map(camera));
        let (correction, rows) = detailed_fit(gray, GRAY, charts).unwrap();
        assert_eq!(rows.len(), 20);
        assert!(correction.profile.is_some());
        let saved = serde_json::to_string(&correction).unwrap();
        let loaded = serde_json::from_str(&saved).unwrap();
        let targets = [[18; 3], [0, 0, 40], [168, 80, 40]];
        let patches = targets.map(|t| (camera(t), t));
        let checks = report(&loaded, &patches);
        for [target, _, result] in &checks {
            for c in 0..3 {
                assert!(target[c].abs_diff(result[c]) <= 3, "{checks:?}");
            }
        }
        let base = fit(gray, GRAY, Some(charts[1])).unwrap();
        assert!(error(&checks) < error(&report(&base, &patches)));
        assert!(
            detailed_fit(gray, GRAY, [charts[1]; 3])
                .unwrap()
                .0
                .profile
                .is_none()
        );
    }

    #[test]
    fn recovers_dim_and_compressed_gray_steps_without_accepting_flat_frames() {
        for gamma in [1., 2.2] {
            let camera =
                |patch: [u8; 3]| patch.map(|v| 0.08 + 0.29 * (v as f32 / 255.).powf(gamma));
            let gray = GRAY.map(camera);
            let colors = COLORS.map(camera);
            let correction = fit(gray, GRAY, Some(colors)).unwrap();
            let levels = corrected_ramp(gray, &correction);
            assert!(separated(levels, 0.15), "{levels:?}");
            assert!(levels[4] - levels[0] > 0.9);
        }
        assert!(fit([[0.5; 3]; 5], GRAY, None).is_none());
    }

    #[test]
    fn alternate_charts_resolve_clipped_neighbors() {
        for (index, low, high) in [(1, 0., 0.6), (2, 0.3, 1.)] {
            let camera = |rgb: [u8; 3]| rgb.map(|v| (v as f32 / 255.).clamp(low, high));
            assert!(fit(GRAY.map(camera), GRAY, None).is_none());
            let reference = RAMPS[index];
            let correction = fit(reference.map(camera), reference, None).unwrap();
            assert!(separated(
                corrected_ramp(reference.map(camera), &correction),
                0.1
            ));
        }
    }

    #[test]
    fn skewed_target_rectifies_moving_square() {
        let project = |index| {
            let screen = draw(index);
            let mut view = Pixels {
                width: 800,
                height: 480,
                bgr: vec![18; 800 * 480 * 3],
            };
            for y in 0..360 {
                let offset = ((y + 60) * 800 + 60 + (y + 60) * 9 / 100) * 3;
                view.bgr[offset..offset + 1920]
                    .copy_from_slice(&screen.bgr[y * 1920..(y + 1) * 1920]);
            }
            view
        };
        let corners = native::target(&project(0)).unwrap();
        assert!((corners[0][0] - 65.4 / 799.).abs() < 0.005);
        assert!((corners[2][0] - 736.71 / 799.).abs() < 0.005);
        let calibration = Calibration {
            corners,
            inset: 0.,
            correction: Correction::default(),
            reference: None,
        };
        let mut tracker = Tracker::default();
        let start = Instant::now();
        let mut tracked = 0;
        for i in 0..10 {
            let frame = Frame {
                generation: 1,
                sequence: i,
                received: start + Duration::from_millis(i * 80),
                pixels: project(MOTION_START + 2 * i as usize),
            };
            let pixels = rectified(&frame, &calibration).unwrap();
            let (spots, _) =
                tracker.update(&pixels, image::Rect::full(&pixels), frame.received, false);
            if spots
                .iter()
                .any(|spot| spot.velocity > 0.15 && (spot.position[1] - 0.5).abs() < 0.06)
            {
                tracked += 1;
            }
        }
        assert!(tracked >= 3);
    }

    #[test]
    fn target_geometry_and_charts_reject_wrong_stages() {
        let corners = native::target(&draw(0)).unwrap();
        assert_eq!(corners, config::FULL_FRAME);
        let calibration = Calibration {
            corners,
            inset: 0.,
            correction: Correction::default(),
            reference: None,
        };
        let chart = |index| {
            let frame = Frame {
                generation: 1,
                sequence: 1,
                received: Instant::now(),
                pixels: draw(index),
            };
            assert!(native::target(&frame.pixels).is_none());
            samples(&rectified(&frame, &calibration).unwrap(), 1)
        };
        let gray = chart(1);
        let colors = chart(2);
        assert!(fit(gray, GRAY, Some(gray)).is_none());
        assert!(fit(colors, GRAY, Some(gray)).is_none());
        let dim = |rgb: [f32; 3]| [rgb[0] * 0.8, rgb[1], rgb[2] * 0.65];
        let correction = fit(gray.map(dim), GRAY, Some(colors.map(dim))).unwrap();
        assert!((correction.gains[0] - 1.25).abs() < 0.03);
        assert!((correction.gains[2] - 1.54).abs() < 0.03);
    }
}
