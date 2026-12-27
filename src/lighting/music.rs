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
