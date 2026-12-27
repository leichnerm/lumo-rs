use super::*;
use crate::{
    config::{InputMode, MusicEffect},
    music::{Command, Connection, Features, Feed},
};

pub struct Inputs {
    pub command: watch::Receiver<Command>,
    pub audio: watch::Receiver<Feed>,
    pub capture: watch::Receiver<CaptureStatus>,
    pub status: watch::Sender<Activity>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub processing_active: bool,
    pub power_state: Power,
    pub music_connection: Connection,
    pub music_active: bool,
    pub video_active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Power {
    #[default]
    Off,
    Standby,
    Active,
    Draining,
}

#[derive(Default)]
pub(super) struct Coordinator {
    live: bool,
    lost: Option<Instant>,
}

impl Coordinator {
    pub fn update(
        &mut self,
        now: Instant,
        input: crate::config::Input,
        cmd: Command,
        feed: Feed,
        video: bool,
    ) -> Activity {
        let connected = cmd.running && cmd.epoch == feed.epoch && input.mode != InputMode::Video;
        let music_active = connected
            && feed
                .features
                .sampled
                .is_some_and(|t| now.saturating_duration_since(t) < MAX_SCENE_AGE);
        let video_active = cmd.running
            && video
            && input.mode != InputMode::Music
            && !(music_active && input.mode == InputMode::Auto);
        let power_state = if !cmd.running {
            Power::Off
        } else if video_active || music_active || !input.automatic_standby {
            Power::Active
        } else if self.live
            && now.saturating_duration_since(*self.lost.get_or_insert(now))
                < Duration::from_millis(500)
        {
            Power::Draining
        } else {
            Power::Standby
        };
        if power_state != Power::Draining {
            self.lost = None;
        }
        self.live = matches!(power_state, Power::Active | Power::Draining);
        Activity {
            processing_active: self.live,
            power_state,
            music_connection: if connected {
                feed.connection
            } else {
                Connection::Disabled
            },
            music_active,
            video_active,
        }
    }
}

/// Bridge short track gaps only when Auto would otherwise switch to TV.
#[derive(Default)]
pub(super) struct Handoff(Option<Feed>);

impl Handoff {
    pub fn select(
        &mut self,
        now: Instant,
        input: crate::config::Input,
        cmd: Command,
        mut feed: Feed,
        video: bool,
    ) -> Feed {
        if !cmd.running
            || input.mode != InputMode::Auto
            || feed.epoch != cmd.epoch
            || feed.connection != Connection::Connected
        {
            self.0 = None;
        } else if feed.features.sampled.is_some() {
            self.0 = Some(feed);
        } else if video
            && let Some(last) = self.0
            && last.epoch == cmd.epoch
            && last
                .features
                .sampled
                .is_some_and(|at| now.saturating_duration_since(at) < Duration::from_millis(1200))
        {
            feed.features = Features {
                beat: None,
                pulse: None,
                ..last.features
            };
        } else {
            self.0 = None;
        }
        feed
    }
}

pub(super) fn energy(audio: &Features, settings: &Settings, light: &PointLight) -> (f32, f32) {
    let x = ((light.position[0] + settings.room.tv.center[0]) / settings.room.size[0]).clamp(0., 1.)
        as f32;
    let band = (x * 31.).round() as usize;
    let level = audio.level.unwrap_or_else(|| {
        audio
            .bands
            .as_ref()
            .map_or(0., |bins| bins.iter().copied().fold(0., f32::max))
    });
    let local = audio.bands.as_ref().map_or(level, |bins| bins[band]);
    (
        x,
        if settings.input.effect == MusicEffect::Spectrum {
            local
        } else {
            0.8 * level + 0.2 * local
        },
    )
}

pub(super) fn target(
    audio: &Features,
    settings: &Settings,
    light: &PointLight,
    elapsed: f32,
) -> (Rgb, f32) {
    let l = &settings.lighting;
    let o = &light.overrides;
    let gain = l.brightness as f32 * o.gain.unwrap_or(1.) as f32;
    let gains = o.rgb_gains.unwrap_or([1.; 3]);
    if let Mapping::Fixed { rgb } = light.mapping {
        return (
            oklab(std::array::from_fn(|i| {
                (srgb_to_linear(rgb[i] as f32 / 255.) * gains[i] as f32).min(1.)
            })),
            gain.min(1.),
        );
    }
    let (x, energy) = energy(audio, settings, light);
    let spectral = settings.input.effect == MusicEffect::Spectrum;
    let phase =
        elapsed * 0.22 + x * if spectral { 4.8 } else { 2.1 } + light.position[2] as f32 * 0.38;
    let rgb = std::array::from_fn(|i| {
        ((0.51 + 0.49 * (phase - i as f32 * std::f32::consts::TAU / 3.).cos()) * gains[i] as f32)
            .min(1.)
    });
    let mut lab = oklab(rgb);
    let saturation = o.saturation.unwrap_or(l.saturation) as f32;
    lab[1] *= saturation;
    lab[2] *= saturation;
    (
        lab,
        (gain * energy.powi(2).max(o.floor.unwrap_or(l.floor) as f32)).min(1.),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Input;

    #[test]
    fn auto_bridges_only_short_music_gaps_with_video() {
        let start = Instant::now();
        let input = Input {
            mode: InputMode::Auto,
            ..Default::default()
        };
        let cmd = Command::new(input, true, Command::default());
        let empty = Feed {
            epoch: cmd.epoch,
            connection: Connection::Connected,
            ..Default::default()
        };
        let mut playing = empty;
        playing.features.sampled = Some(start);
        playing.features.beat = Some(start);
        let mut gap = Handoff::default();
        gap.select(start, input, cmd, playing, true);
        let held = gap.select(start + Duration::from_secs(1), input, cmd, empty, true);
        assert_eq!(held.features.sampled, Some(start));
        assert!(held.features.beat.is_none());
        assert!(
            gap.select(start + Duration::from_millis(1200), input, cmd, empty, true)
                .features
                .sampled
                .is_none()
        );
        gap.select(start, input, cmd, playing, true);
        assert!(
            gap.select(start, input, cmd, empty, false)
                .features
                .sampled
                .is_none()
        );
    }

    #[test]
    fn auto_recovers_from_disconnect_and_parks_after_both_signals_end() {
        let start = Instant::now();
        let input = Input {
            mode: InputMode::Auto,
            automatic_standby: true,
            ..Default::default()
        };
        let cmd = Command::new(input, true, Command::default());
        let mut gap = Handoff::default();
        let mut coordinator = Coordinator::default();
        let mut step = |ms, connection, sampled: bool, video| {
            let now = start + Duration::from_millis(ms);
            let feed = Feed {
                epoch: cmd.epoch,
                connection,
                features: Features {
                    sampled: sampled.then_some(now),
                    ..Default::default()
                },
            };
            let selected = gap.select(now, input, cmd, feed, video);
            coordinator.update(now, input, cmd, selected, video)
        };
        use Connection::{Connected, Retrying};
        assert!(step(0, Connected, true, true).music_active);
        assert!(step(200, Connected, false, true).music_active);
        assert!(step(300, Retrying, false, true).video_active);
        assert!(step(400, Connected, false, true).video_active);
        assert!(step(500, Connected, true, true).music_active);
        assert_eq!(
            step(600, Connected, false, false).power_state,
            Power::Draining
        );
        assert_eq!(
            step(1100, Connected, false, false).power_state,
            Power::Standby
        );
        assert!(step(1150, Connected, false, true).video_active);
        assert!(step(1200, Connected, true, true).music_active);
    }

    #[test]
    fn input_priority_and_manual_off() {
        let now = Instant::now();
        for (mode, both) in [
            (InputMode::Video, (true, false)),
            (InputMode::Music, (false, true)),
            (InputMode::Auto, (false, true)),
            (InputMode::Hybrid, (true, true)),
        ] {
            let input = Input {
                mode,
                server: Some(std::net::Ipv4Addr::LOCALHOST),
                automatic_standby: true,
                ..Default::default()
            };
            let cmd = Command::new(input, true, Command::default());
            let mut coordinator = Coordinator::default();
            let audio = Feed {
                epoch: cmd.epoch,
                connection: Connection::Connected,
                features: Features {
                    level: Some(0.),
                    sampled: Some(now),
                    ..Default::default()
                },
            };
            let running = coordinator.update(now, input, cmd, audio, true);
            assert_eq!((running.video_active, running.music_active), both);
            let expired = coordinator.update(now + MAX_SCENE_AGE, input, cmd, audio, true);
            assert_eq!(expired.video_active, mode != InputMode::Music);
            assert!(!expired.music_active);
            let off = Command::new(input, false, cmd);
            assert_eq!(
                coordinator.update(now, input, off, audio, true).power_state,
                Power::Off
            );
            let rearmed = Command::new(input, true, off);
            assert_eq!(
                coordinator
                    .update(now, input, rearmed, audio, false)
                    .power_state,
                Power::Standby
            );
        }
    }

    #[test]
    fn standby_fade_can_be_interrupted_by_video() {
        let mut coordinator = Coordinator::default();
        let start = Instant::now();
        let input = Input {
            automatic_standby: true,
            ..Default::default()
        };
        let cmd = Command::new(input, true, Command::default());
        let mut state = |ms, video| {
            coordinator
                .update(
                    start + Duration::from_millis(ms),
                    input,
                    cmd,
                    Feed::default(),
                    video,
                )
                .power_state
        };
        assert_eq!(state(0, false), Power::Standby);
        assert_eq!(state(1, true), Power::Active);
        assert_eq!(state(2, false), Power::Draining);
        assert_eq!(state(501, true), Power::Active);
        assert_eq!(state(502, false), Power::Draining);
        assert_eq!(state(1001, false), Power::Draining);
        assert_eq!(state(1002, false), Power::Standby);
    }
}

#[cfg(test)]
#[tokio::test]
async fn auto_parks_vision_and_resumes_with_a_new_frame() {
    use crate::{capture::Capture, music::Features};
    use tokio::time::{sleep, timeout};
    timeout(Duration::from_secs(8), async {
        let settings = Settings::default().apply(serde_json::json!({
            "input":{"mode":"auto","effect":"halo","server":"192.168.1.10","automaticStandby":true},
            "lighting":{"musicLevels":{"brightness":0.0,"dynamics":0.8}}
        })).unwrap();
        let metrics = Arc::new(crate::performance::Metrics::default());
        let capture = Capture::start(settings.source.clone(), true, metrics.clone());
        let cmd = Command::new(settings.input, true, Command::default());
        let (_power, command) = watch::channel(cmd);
        let (_config, settings) = watch::channel(Arc::new(settings));
        let (shutdown, stop) = watch::channel(false);
        let mut vision = Vision::start(
            capture.frames(),
            settings.clone(),
            stop.clone(),
            metrics.clone(),
        );
        let (tx, audio) = watch::channel(Feed::default());
        let (status, _) = watch::channel(Activity::default());
        let mut output = super::start(
            vision.clone(),
            settings,
            watch::channel(None).1,
            watch::channel(None).1,
            Inputs {
                command,
                audio,
                capture: capture.status.subscribe(),
                status,
            },
            stop,
            metrics.clone(),
        );
        output
            .wait_for(|o| {
                o.as_ref()
                    .is_some_and(|o| o.sequence.is_some() && o.lights[0].brightness > 0.)
            })
            .await
            .unwrap();
        let feed = Feed {
            epoch: cmd.epoch,
            connection: Connection::Connected,
            features: Features {
                level: Some(0.8),
                sampled: Some(Instant::now()),
                ..Default::default()
            },
        };
        tx.send_replace(feed);
        output
            .wait_for(|o| {
                o.as_ref()
                    .is_some_and(|o| o.music.is_some() && o.lights[0].brightness == 0.)
            })
            .await
            .unwrap();
        while vision.current(1).is_some() {
            assert!(vision.changed().await);
        }
        let before = metrics.report()["visionMs"]["count"].clone();
        let sequence = capture.frames().peek().unwrap().sequence;
        sleep(Duration::from_millis(250)).await;
        let latest = capture.frames().peek().unwrap().sequence;
        assert!(latest > sequence);
        assert_eq!(metrics.report()["visionMs"]["count"], before);
        tx.send_replace(Feed {
            features: Features::default(),
            ..feed
        });
        output
            .wait_for(|o| {
                o.as_ref().is_some_and(|o| {
                    o.sequence.is_some_and(|n| n >= latest) && o.lights[0].brightness > 0.
                })
            })
            .await
            .unwrap();
        shutdown.send_replace(true);
    })
    .await
    .expect("Auto should resume current video");
}
