mod hyperhdr;
mod lumo_udp;
pub(crate) mod native;
pub(crate) mod pattern;

use std::{
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use axum::body::Bytes;
use serde::Serialize;
use tokio::sync::watch;

use crate::{config::Source, performance::Metrics};

pub use native::{Device, devices, version};

#[derive(Clone)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub bgr: Vec<u8>,
}

pub struct Frame {
    pub generation: u64,
    pub sequence: u64,
    pub received: Instant,
    pub pixels: Pixels,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureStatus {
    pub state: &'static str,
    pub generation: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub nominal_fps: Option<f64>,
    pub fps: Option<f64>,
    pub overwritten: u64,
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery: Option<Recovery>,
}

impl CaptureStatus {
    pub(crate) fn new(state: &'static str, generation: u64) -> Self {
        Self {
            state,
            generation,
            width: None,
            height: None,
            nominal_fps: None,
            fps: None,
            overwritten: 0,
            error: None,
            recovery: None,
        }
    }
}

struct Queue {
    source: Source,
    running: bool,
    shutdown: bool,
    command: u64,
    generation: u64,
    frame: Option<Arc<Frame>>,
    unread: bool,
    overwritten: u64,
    changed: watch::Sender<u64>,
}

#[derive(Clone)]
pub struct Frames(Arc<Mutex<Queue>>);

impl Frames {
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.0.lock().unwrap().changed.subscribe()
    }

    pub fn peek(&self) -> Option<Arc<Frame>> {
        self.0.lock().unwrap().frame.clone()
    }

    pub fn latest(&self) -> (Option<Arc<Frame>>, u64) {
        let mut queue = self.0.lock().unwrap();
        queue.unread = false;
        (queue.frame.clone(), queue.overwritten)
    }

    pub fn is_current(&self, generation: u64) -> bool {
        self.0
            .lock()
            .unwrap()
            .frame
            .as_ref()
            .is_some_and(|frame| frame.generation == generation)
    }
}

fn notify(queue: &Queue) {
    queue
        .changed
        .send_modify(|value| *value = value.wrapping_add(1));
}

pub struct Capture {
    queue: Arc<Mutex<Queue>>,
    pub status: watch::Sender<CaptureStatus>,
    preview: watch::Sender<Option<Bytes>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Capture {
    pub fn start(source: Source, running: bool, metrics: Arc<Metrics>) -> Self {
        let queue = Arc::new(Mutex::new(Queue {
            source,
            running,
            shutdown: false,
            command: 0,
            generation: 0,
            frame: None,
            unread: false,
            overwritten: 0,
            changed: watch::channel(0).0,
        }));
        let (status, _) = watch::channel(CaptureStatus::new(
            if running { "starting" } else { "off" },
            0,
        ));
        let (preview, _) = watch::channel(None);
        let status_tx = status.clone();
        let worker_queue = queue.clone();
        let worker_preview = preview.clone();
        let worker_metrics = metrics.clone();
        let worker =
            thread::spawn(move || run(&worker_queue, &status_tx, &worker_preview, &worker_metrics));
        tokio::spawn(encode(queue.clone(), preview.clone(), metrics));
        Self {
            queue,
            status,
            preview,
            worker: Some(worker),
        }
    }

    pub fn configure(&self, source: &Source, running: bool) {
        let mut queue = self.queue.lock().unwrap();
        if queue.source != *source || queue.running != running {
            queue.source = source.clone();
            queue.running = running;
            queue.command += 1;
            queue.frame = None;
            queue.unread = false;
            notify(&queue);
            self.status.send_replace(CaptureStatus::new(
                if running { "starting" } else { "off" },
                queue.generation + 1,
            ));
            self.preview.send_replace(None);
            self.worker.as_ref().unwrap().thread().unpark();
        }
    }

    pub fn frames(&self) -> Frames {
        Frames(self.queue.clone())
    }

    pub fn preview(&self) -> watch::Receiver<Option<Bytes>> {
        self.preview.subscribe()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.queue.lock().unwrap().shutdown = true;
        self.worker.take().unwrap().thread().unpark();
    }
}

#[derive(Clone, Copy, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recovery {
    recovered_frames: u64,
    interpolated_blocks: u64,
}

fn read_udp(
    rx: &mut lumo_udp::Receiver,
    recovery: &mut Recovery,
    mut bgr: Vec<u8>,
    mut poll: impl FnMut() -> bool,
) -> anyhow::Result<Option<Pixels>> {
    while !poll() {
        let Some(f) = rx.step()? else { continue };
        let (w, h) = (f.width, f.height);
        let (y, uv) = f.nv12.split_at(w * h);
        bgr.resize(w * h * 3, 0);
        // SAFETY: validated even geometry, tight Y and UV strides and w*h*3 output.
        let ok = unsafe {
            hyperhdr::lumo_nv12_bgr(
                y.as_ptr(),
                uv.as_ptr(),
                w as i32,
                h as i32,
                w as i32,
                w as i32,
                bgr.as_mut_ptr(),
            )
        };
        anyhow::ensure!(ok, "NV12 conversion failed");
        recovery.recovered_frames += u64::from(f.recovered);
        recovery.interpolated_blocks += f.interpolated_blocks as u64;
        return Ok(Some(Pixels {
            width: w as u32,
            height: h as u32,
            bgr,
        }));
    }
    Ok(None)
}

enum Input {
    LumoUdp(lumo_udp::Receiver, Recovery),
    HyperHdr(hyperhdr::Receiver),
    Synthetic(crate::config::Pattern),
    Native(native::Native),
}

impl Input {
    fn open(source: &Source) -> anyhow::Result<Self> {
        Ok(match source {
            Source::LumoUdp { tv_ip } => Self::LumoUdp(
                lumo_udp::Receiver::bind(*tv_ip, 19400)?,
                Recovery::default(),
            ),
            Source::HyperHdr => Self::HyperHdr(hyperhdr::Receiver::bind()?),
            Source::Synthetic { pattern } => Self::Synthetic(*pattern),
            _ => Self::Native(native::Native::open(source)?),
        })
    }

    fn fps(&self) -> Option<f64> {
        match self {
            Self::LumoUdp(..) | Self::HyperHdr(_) => None,
            Self::Synthetic(_) => Some(30.0),
            Self::Native(native) => native.fps(),
        }
    }

    fn read(
        &mut self,
        sequence: u64,
        buffer: Vec<u8>,
        metrics: &Metrics,
        poll: impl FnMut() -> bool,
    ) -> anyhow::Result<Option<Pixels>> {
        match self {
            Self::LumoUdp(rx, recovery) => read_udp(rx, recovery, buffer, poll),
            Self::HyperHdr(receiver) => receiver.read(buffer, poll),
            Self::Synthetic(pattern) => Ok(Some(pattern::draw(*pattern, 640, 360, 0, sequence))),
            Self::Native(native) => native.read(buffer, metrics),
        }
    }
}

fn run(
    queue: &Mutex<Queue>,
    status: &watch::Sender<CaptureStatus>,
    preview: &watch::Sender<Option<Bytes>>,
    metrics: &Metrics,
) {
    let mut previous_command = None;
    loop {
        let (source, command, running, generation) = {
            let mut queue = queue.lock().unwrap();
            if queue.shutdown {
                return;
            }
            if previous_command == Some(queue.command) && !queue.running {
                drop(queue);
                thread::park();
                continue;
            }
            previous_command = Some(queue.command);
            queue.generation += 1;
            queue.frame = None;
            queue.unread = false;
            queue.overwritten = 0;
            notify(&queue);
            preview.send_replace(None);
            status.send_replace(CaptureStatus::new(
                if queue.running { "starting" } else { "off" },
                queue.generation,
            ));
            (
                queue.source.clone(),
                queue.command,
                queue.running,
                queue.generation,
            )
        };
        if !running {
            continue;
        }
        let network = source.is_network();
        let live = network || matches!(source, Source::Camera { .. });
        let mut state = CaptureStatus::new("streaming", generation);
        let mut sequence = 0;
        let result = Input::open(&source).and_then(|mut input| {
            if network {
                status.send_replace(CaptureStatus::new("waiting", generation));
            }
            state.nominal_fps = input.fps();
            let period =
                Duration::from_secs_f64(1.0 / state.nominal_fps.unwrap_or(30.0).clamp(1.0, 240.0));
            let mut sample_started = Instant::now();
            let mut sampled = 0;
            let mut deadline = sample_started;
            let mut buffer = Vec::new();
            loop {
                {
                    let queue = queue.lock().unwrap();
                    if queue.shutdown || queue.command != command {
                        return Ok(());
                    }
                }
                let read_started = Instant::now();
                let mut stalled = false;
                let Some(pixels) =
                    input.read(sequence, std::mem::take(&mut buffer), metrics, || {
                        let slot = queue.lock().unwrap();
                        if slot.shutdown || slot.command != command {
                            return true;
                        }
                        // Called while waiting for network data, including socket timeouts.
                        if sequence > 0
                            && !stalled
                            && read_started.elapsed() >= Duration::from_secs(2)
                        {
                            stalled = true;
                            let mut paused = state.clone();
                            paused.state = "stalled";
                            paused.fps = None;
                            status.send_replace(paused);
                        }
                        false
                    })?
                else {
                    if network {
                        return Ok(());
                    }
                    if live {
                        anyhow::bail!("Camera stopped delivering frames.");
                    }
                    if sequence == 0 {
                        anyhow::bail!("The video contains no readable frames.");
                    }
                    return Ok(());
                };
                if let Input::LumoUdp(_, recovery) = &input {
                    state.recovery = Some(*recovery);
                }
                let received = Instant::now();
                let mut slot = queue.lock().unwrap();
                if slot.shutdown || slot.command != command {
                    return Ok(());
                }
                let resized =
                    state.width != Some(pixels.width) || state.height != Some(pixels.height);
                state.width = Some(pixels.width);
                state.height = Some(pixels.height);
                if slot.unread {
                    state.overwritten += 1;
                }
                let previous = slot.frame.replace(Arc::new(Frame {
                    generation,
                    sequence,
                    received,
                    pixels,
                }));
                slot.unread = true;
                slot.overwritten = state.overwritten;
                notify(&slot);
                sampled += 1;
                let elapsed = received.duration_since(sample_started);
                if sequence == 0 || stalled || elapsed >= Duration::from_millis(500) {
                    if (sequence == 0 && network) || stalled {
                        state.fps = None;
                        sample_started = received;
                        sampled = 0;
                    } else if sequence != 0 {
                        state.fps =
                            Some((sampled as f64 / elapsed.as_secs_f64() * 10.0).round() / 10.0);
                        sampled = 0;
                        sample_started = received;
                    }
                    status.send_replace(state.clone());
                } else if resized {
                    status.send_replace(state.clone());
                }
                drop(slot);
                // Only recycle a frame once all readers have released it.
                if !matches!(input, Input::Synthetic(_))
                    && let Some(old) = previous.and_then(Arc::into_inner)
                {
                    buffer = old.pixels.bgr;
                }
                sequence += 1;
                if !live {
                    deadline = (deadline + period).max(received);
                    while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
                        thread::park_timeout(remaining);
                        let queue = queue.lock().unwrap();
                        if queue.shutdown || queue.command != command {
                            return Ok(());
                        }
                    }
                }
            }
        });
        let mut guard = queue.lock().unwrap();
        if guard.shutdown || guard.command != command {
            continue;
        }
        let looping = matches!(source, Source::File { looping: true, .. }) && result.is_ok();
        if looping {
            continue;
        }
        state.state = if live {
            "reconnecting"
        } else if result.is_ok() {
            "ended"
        } else {
            "error"
        };
        state.error = result.err().map(|error| error.to_string());
        state.fps = None;
        if state.state != "ended" {
            guard.frame = None;
            notify(&guard);
            preview.send_replace(None);
        }
        status.send_replace(state);
        drop(guard);
        if live {
            let retry = Instant::now() + Duration::from_secs(2);
            while let Some(remaining) = retry.checked_duration_since(Instant::now()) {
                thread::park_timeout(remaining);
                let guard = queue.lock().unwrap();
                if guard.shutdown || guard.command != command {
                    break;
                }
            }
        } else {
            loop {
                thread::park();
                let guard = queue.lock().unwrap();
                if guard.shutdown || guard.command != command {
                    break;
                }
            }
        }
    }
}

async fn encode(
    queue: Arc<Mutex<Queue>>,
    preview: watch::Sender<Option<Bytes>>,
    metrics: Arc<Metrics>,
) {
    let mut last = None;
    loop {
        tokio::time::sleep(metrics.preview_period()).await;
        let frame = {
            let queue = queue.lock().unwrap();
            if queue.shutdown {
                return;
            }
            if preview.receiver_count() == 0 {
                if last.take().is_some() {
                    preview.send_replace(None);
                }
                continue;
            }
            queue.frame.clone()
        };
        let Some(frame) = frame else {
            continue;
        };
        let id = (frame.generation, frame.sequence, frame.received);
        if last == Some(id) {
            continue;
        }
        let Ok(Some(jpeg)) = tokio::task::spawn_blocking(move || native::jpeg(&frame.pixels)).await
        else {
            continue;
        };
        let queue = queue.lock().unwrap();
        if queue
            .frame
            .as_ref()
            .is_some_and(|frame| frame.generation == id.0)
            && preview.receiver_count() > 0
        {
            preview.send_replace(Some(mjpeg_part(&jpeg, id.0, id.1, None)));
            last = Some(id);
        }
    }
}

pub fn mjpeg_part(jpeg: &[u8], generation: u64, sequence: u64, revision: Option<u64>) -> Bytes {
    let mut part = format!(
        "--lumo\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nX-Lumo-Generation: {generation}\r\nX-Lumo-Sequence: {sequence}\r\n",
        jpeg.len()
    ).into_bytes();
    if let Some(revision) = revision {
        part.extend_from_slice(format!("X-Lumo-Settings-Revision: {revision}\r\n").as_bytes());
    }
    part.extend_from_slice(b"\r\n");
    part.extend_from_slice(jpeg);
    part.extend_from_slice(b"\r\n");
    Bytes::from(part)
}
