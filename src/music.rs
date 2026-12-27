//! Opt-in, local Sendspin visualizer. No audio, playback control or device commands.
mod tracks;
use std::{
    collections::VecDeque,
    net::Ipv4Addr,
    time::{Duration, Instant},
};
pub(crate) use tracks::{Choice, LiveChoice};

use anyhow::{Result, bail, ensure};
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::{
    sync::watch,
    time::{interval, sleep, timeout},
};
use tokio_tungstenite::{
    connect_async_with_config,
    tungstenite::{Message, protocol::WebSocketConfig},
};

use crate::config::{Input, InputMode};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Command {
    pub running: bool,
    server: Option<Ipv4Addr>,
    pub epoch: u64,
}

impl Command {
    pub fn new(input: Input, running: bool, old: Self) -> Self {
        let server = if running && input.mode != InputMode::Video {
            input.server
        } else {
            None
        };
        let changed = (running, server) != (old.running, old.server);
        Self {
            running,
            server,
            epoch: old.epoch.wrapping_add(u64::from(changed)),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Connection {
    #[default]
    Disabled,
    Connecting,
    Connected,
    Retrying,
}

#[derive(Clone, Copy, Default)]
pub struct Features {
    pub choice: Option<Choice>,
    pub live: Option<LiveChoice>,
    pub listening: bool,
    pub analyzing: bool,
    pub has_title: bool,
    pub level: Option<f32>,
    pub bands: Option<[f32; 32]>,
    pub beat: Option<Instant>,
    pub pulse: Option<(Instant, f32)>,
    pub sampled: Option<Instant>,
}

#[derive(Clone, Copy, Default)]
pub struct Feed {
    pub epoch: u64,
    pub connection: Connection,
    pub features: Features,
}

pub fn start(
    mut commands: watch::Receiver<Command>,
    mut shutdown: watch::Receiver<bool>,
) -> watch::Receiver<Feed> {
    let (tx, rx) = watch::channel(Feed::default());
    tokio::spawn(async move {
        loop {
            let cmd = *commands.borrow_and_update();
            if *shutdown.borrow() {
                return;
            }
            let connection = if cmd.server.is_some() {
                Connection::Connecting
            } else {
                Connection::Disabled
            };
            tx.send_replace(Feed {
                epoch: cmd.epoch,
                connection,
                ..Default::default()
            });
            tokio::select! {
                _ = shutdown.changed() => return,
                changed = commands.changed() => if changed.is_err(){return;},
                _ = reconnect(cmd, &tx), if cmd.server.is_some() => return,
            }
        }
    });
    rx
}

async fn reconnect(command: Command, tx: &watch::Sender<Feed>) {
    let Some(ip) = command.server else {
        return;
    };
    let url = format!("ws://{ip}:8927/sendspin");
    loop {
        let _ = session(&url, command.epoch, tx).await;
        tx.send_replace(Feed {
            epoch: command.epoch,
            connection: Connection::Retrying,
            ..Default::default()
        });
        sleep(Duration::from_secs(5)).await;
    }
}

#[derive(Clone, Copy)]
enum Sample {
    Level(f32),
    Spectrum([f32; 32]),
    Pulse(f32),
    Beat(f32),
}

fn parse(bytes: &[u8]) -> Option<(i64, Sample)> {
    let ts = i64::from_be_bytes(bytes.get(1..9)?.try_into().ok()?);
    let value = |pair: &[u8]| f32::from(u16::from_be_bytes([pair[0], pair[1]])) / 65535.;
    let payload = &bytes[9..];
    let sample = match (bytes[0], payload.len()) {
        (16, 2) => Sample::Level(value(payload)),
        (19, 64) => Sample::Spectrum(std::array::from_fn(|i| value(&payload[2 * i..]))),
        (17, 1) => Sample::Beat(if payload[0] & 1 == 1 { 1. } else { 0.75 }),
        (20, 1) => Sample::Pulse(f32::from(payload[0]) / 255.),
        _ => return None,
    };
    Some((ts, sample))
}

#[derive(Default)]
struct Timeline {
    queue: VecDeque<(i64, Sample)>,
    current: Features,
    last: Option<i64>,
}

impl Timeline {
    fn push(&mut self, ts: i64, sample: Sample, now: i64) {
        if ts.saturating_sub(now) > 5_000_000
            || now.saturating_sub(ts) > 250_000
            || self.last.is_some_and(|last| last > ts)
            || self.queue.len() >= 256
        {
            return;
        }
        self.last = Some(ts);
        self.queue.push_back((ts, sample));
    }

    fn due(&mut self, server: i64, now: Instant) -> bool {
        let mut changed = false;
        while let Some(&(ts, sample)) = self.queue.front() {
            if ts > server {
                break;
            }
            self.queue.pop_front();
            let age = server.saturating_sub(ts);
            if age > 250_000 {
                continue;
            }
            let Some(at) = now.checked_sub(Duration::from_micros(age as u64)) else {
                continue;
            };
            match sample {
                Sample::Level(v) => self.current.level = Some(v),
                Sample::Spectrum(v) => self.current.bands = Some(v),
                Sample::Pulse(v) | Sample::Beat(v) => {
                    if matches!(sample, Sample::Beat(_)) {
                        self.current.beat = Some(at);
                    }
                    self.current.pulse = Some((at, v));
                    changed = true;
                    continue;
                }
            }
            self.current.sampled = Some(at);
            changed = true;
        }
        changed
    }
}

fn message(kind: &str, payload: Value) -> Message {
    Message::Text(json!({"type":kind,"payload":payload}).to_string().into())
}

async fn session(url: &str, epoch: u64, tx: &watch::Sender<Feed>) -> Result<()> {
    let config = WebSocketConfig::default()
        .max_message_size(Some(65536))
        .max_frame_size(Some(65536));
    let (mut socket, _) = timeout(
        Duration::from_secs(5),
        connect_async_with_config(url, Some(config), true),
    )
    .await??;
    let request = json!({"types":["loudness","spectrum","beat","peak"],"rate_max":20,
        "spectrum":{"n_disp_bins":32,"scale":"log","f_min":40,"f_max":16000}});
    let mut support = request.clone();
    // Keep the advertised window inside the 5 s timeline at 20 Hz.
    // 32-bin spectrum and loudness together use 1,680 bytes per second.
    support["buffer_capacity"] = json!(4096);
    socket
        .send(message(
            "client/hello",
            json!({
                "client_id":"lumo-room-visualizer","name":"Lumo Room","version":1,
                "supported_roles":["visualizer@v1","metadata@v1"],"visualizer@v1_support":support,
                "device_info":{"product_name":"Lumo","manufacturer":"Lumo"}
            }),
        ))
        .await?;
    let origin = Instant::now();
    let micros = || origin.elapsed().as_micros() as i64;
    let mut offset = None;
    let mut timeline = Timeline::default();
    let mut tracks = tracks::Tracks::default();
    let mut active = false;
    let mut connected = false;
    let mut sync = interval(Duration::from_secs(2));
    let mut last_reply = origin;
    let mut received = 0u64;
    let mut presented = 0u64;
    let mut lead_ms = None;
    let publish = |features| {
        tx.send_replace(Feed {
            epoch,
            connection: Connection::Connected,
            features,
        });
    };
    loop {
        let server = micros().saturating_add(offset.unwrap_or_default());
        if timeline.due(server, Instant::now()) {
            presented += 1;
            publish(tracks.present(server, timeline.current));
        }
        let wait = timeline
            .queue
            .front()
            .map(|(ts, _)| Duration::from_micros(ts.saturating_sub(server).max(0) as u64));
        let frame = tokio::select! {
            _ = sleep(wait.unwrap_or_default()), if wait.is_some() => continue,
            _ = sync.tick() => {
                ensure!(last_reply.elapsed() < Duration::from_secs(12), "Sendspin timeout");
                if connected {
                    tracing::debug!(active, received, presented, queued = timeline.queue.len(), ?lead_ms, synced = offset.is_some(), "Sendspin visualizer");
                    socket.send(message("client/time", json!({"client_transmitted":micros()}))).await?;
                }
                continue;
            }
            frame = socket.next() => frame,
        };
        match frame.transpose()? {
            Some(Message::Text(text)) => {
                let msg: Value = serde_json::from_str(&text)?;
                let p = &msg["payload"];
                match msg["type"].as_str() {
                    Some("server/hello") if !connected => {
                        ensure!(
                            p["active_roles"]
                                .as_array()
                                .is_some_and(|roles| roles.iter().any(|r| r == "visualizer@v1")),
                            "role unavailable"
                        );
                        connected = true;
                        publish(Features::default());
                        socket
                            .send(message("client/state", json!({"visualizer":request})))
                            .await?;
                        socket
                            .send(message(
                                "client/time",
                                json!({"client_transmitted":micros()}),
                            ))
                            .await?;
                    }
                    Some("server/time") if connected => {
                        let end = micros();
                        if let (Some(a), Some(b), Some(c)) = (
                            p["client_transmitted"].as_i64(),
                            p["server_received"].as_i64(),
                            p["server_transmitted"].as_i64(),
                        ) && (0..=end).contains(&a)
                            && end - a < 500_000
                            && b >= 0
                            && c >= b
                            && c - b <= end - a
                        {
                            // Midpoint estimate for the local LAN. Refresh without moving the local clock.
                            offset = Some((b - a) / 2 + (c - end) / 2);
                            last_reply = Instant::now();
                        }
                    }
                    Some("server/state") if connected && p["metadata"].is_object() => {
                        tracks.metadata(&p["metadata"]);
                    }
                    Some("stream/start") if connected && p["visualizer"].is_object() => {
                        tracks.start();
                        active = true;
                    }
                    Some("stream/end" | "stream/clear") if connected => {
                        if p["roles"].as_array().is_some_and(|roles| {
                            !roles
                                .iter()
                                .any(|r| r == "visualizer" || r == "visualizer@v1")
                        }) {
                            continue;
                        }
                        if msg["type"] == "stream/clear"
                            && let Some(from) = p["from_timestamp"].as_i64()
                        {
                            timeline.queue.retain(|(ts, _)| *ts < from);
                            timeline.last = timeline.queue.back().map(|item| item.0);
                        } else {
                            active = msg["type"] == "stream/clear" && active;
                            timeline = Timeline::default();
                            publish(Features::default());
                        }
                    }
                    Some("server/goodbye") => bail!("session ended"),
                    _ => {}
                }
            }
            Some(Message::Binary(data)) => {
                received += 1;
                if !active {
                    continue;
                }
                if let Some((ts, sample)) = parse(&data)
                    && let Some(delta) = offset
                {
                    let server = micros().saturating_add(delta);
                    lead_ms = Some(ts.saturating_sub(server) / 1000);
                    timeline.push(ts, sample, server);
                }
            }
            Some(Message::Ping(_)) => socket.flush().await?,
            Some(Message::Close(_)) | None => return Ok(()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        capture::Capture,
        config::{MusicEffect, Settings},
        lighting,
        performance::Metrics,
        vision::Vision,
    };
    use std::sync::Arc;

    #[test]
    fn periodic_data_can_share_a_timestamp_but_events_cannot_wake_lights() {
        let now = Instant::now();
        let mut t = Timeline::default();
        for malformed in [
            vec![],
            vec![19; 72],
            vec![16; 10],
            vec![20; 11],
            vec![18; 10],
        ] {
            assert!(parse(&malformed).is_none());
        }
        t.push(i64::MAX, Sample::Level(1.), 0);
        t.push(i64::MIN, Sample::Level(1.), 0);
        t.push(10, Sample::Pulse(1.), 0);
        assert!(t.due(10, now));
        assert!(t.current.sampled.is_none());
        t.push(30, Sample::Level(0.), 10);
        t.push(30, Sample::Spectrum([0.; 32]), 10);
        t.push(29, Sample::Level(1.), 10);
        assert!(!t.due(29, now));
        assert!(t.due(30, now));
        assert_eq!(t.current.sampled, Some(now));
        assert_eq!(t.current.level, Some(0.));
        assert_eq!(t.current.bands, Some([0.; 32]));
        assert!(!t.due(31, now));
    }

    #[tokio::test]
    async fn loopback_stream_wakes_real_lighting_then_parks() -> Result<()> {
        timeout(Duration::from_secs(6), exercise(MusicEffect::Spectrum)).await?
    }

    #[tokio::test]
    async fn studio_wave_from_sendspin_bass_then_standby() -> Result<()> {
        timeout(Duration::from_secs(6), exercise(MusicEffect::Studio)).await?
    }

    async fn exercise(effect: MusicEffect) -> Result<()> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("ws://{}/sendspin", listener.local_addr()?);
        let (tx, audio) = watch::channel(Feed::default());
        let input = Input {
            mode: InputMode::Music,
            server: Some(Ipv4Addr::LOCALHOST),
            automatic_standby: true,
            effect,
        };
        let cmd = Command::new(input, true, Command::default());
        let (_power, command) = watch::channel(cmd);
        let (shutdown, stop) = watch::channel(false);
        let settings = Settings {
            input,
            ..Default::default()
        };
        let settings = if effect == MusicEffect::Studio {
            settings.apply(json!({"studio":{"speakers":[{"name":"Origin","position":[1.25,1.3,0.15]}],
                "layers":[{"effect":"shockwave","enabled":true,"target":"all","ids":[],"blend":"screen",
             "palette":[[255,0,0],[0,255,255]],"intensity":1,"sensitivity":1,"speed":1,"decay":0.2,"direction":0}]}}))?
        } else {
            settings
        };
        let metrics = Arc::new(Metrics::default());
        let capture = Capture::start(settings.source.clone(), false, metrics.clone());
        let (_config, settings) = watch::channel(Arc::new(settings));
        let vision = Vision::start(
            capture.frames(),
            settings.clone(),
            stop.clone(),
            metrics.clone(),
        );
        let (status, mut activity) = watch::channel(lighting::music::Activity::default());
        let mut observed = audio.clone();
        let inputs = lighting::music::Inputs {
            command,
            audio,
            capture: capture.status.subscribe(),
            status,
        };
        let mut lights = lighting::start(
            vision,
            settings,
            watch::channel(None).1,
            watch::channel(None).1,
            inputs,
            stop,
            metrics,
        );
        let client = tokio::spawn(async move { session(&url, cmd.epoch, &tx).await });
        let mut socket = tokio_tungstenite::accept_async(listener.accept().await?.0).await?;
        let hello = socket.next().await.unwrap()?;
        assert!(hello.to_text()?.contains("visualizer@v1"));
        assert!(hello.to_text()?.contains("metadata@v1"));
        let metadata = effect == MusicEffect::Studio;
        let roles = if metadata {
            vec!["visualizer@v1", "metadata@v1"]
        } else {
            vec!["visualizer@v1"]
        };
        socket
            .send(message("server/hello", json!({"active_roles":roles})))
            .await?;
        let _state = socket.next().await.unwrap()?;
        let clock = socket.next().await.unwrap()?;
        let ping: Value = serde_json::from_str(clock.to_text()?)?;
        let time = &ping["payload"]["client_transmitted"];
        socket.send(message("server/time",json!({"client_transmitted":time,"server_received":1000000,"server_transmitted":1000000}))).await?;
        activity
            .wait_for(|a| a.music_connection == Connection::Connected && !a.processing_active)
            .await?;
        socket
            .send(message(
                "stream/start",
                json!({"visualizer":{"types":["spectrum"]}}),
            ))
            .await?;
        if metadata {
            socket
                .send(message(
                    "server/state",
                    json!({"metadata":{"timestamp":1050000,"title":"Fixture"}}),
                ))
                .await?;
        }
        let mut frame = vec![19];
        frame.extend(1_100_000i64.to_be_bytes());
        frame.extend([255; 32]);
        frame.extend([0; 32]);
        socket.send(Message::Binary(frame.into())).await?;
        activity
            .wait_for(|a| a.music_active && a.processing_active)
            .await?;
        let features = observed
            .wait_for(|feed| feed.features.sampled.is_some())
            .await?
            .features;
        assert_eq!(features.has_title, metadata);
        lights
            .wait_for(|o| {
                o.as_ref().is_some_and(|o| {
                    !o.off && o.lights[0].brightness > o.lights[1].brightness + 0.05
                })
            })
            .await?;
        socket
            .send(message("stream/end", json!({"roles":["visualizer"]})))
            .await?;
        activity
            .wait_for(|a| a.power_state == lighting::music::Power::Draining)
            .await?;
        activity
            .wait_for(|a| a.power_state == lighting::music::Power::Standby)
            .await?;
        lights
            .wait_for(|o| {
                o.as_ref()
                    .is_some_and(|o| o.off && o.lights.iter().all(|l| l.brightness == 0.))
            })
            .await?;
        assert!(
            timeout(Duration::from_millis(100), lights.changed())
                .await
                .is_err()
        );
        socket.close(None).await?;
        client.await??;
        shutdown.send_replace(true);
        Ok(())
    }
}
