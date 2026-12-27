mod cadence;
mod effects;
mod field;
use crate::config::{MovieStyle, MusicEffect};
mod mapping;
pub mod music;
mod scenes;
pub(crate) mod stability;
mod strip;
pub(crate) mod studio;

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use serde::Serialize;
use tokio::sync::watch;

use crate::{
    capture::CaptureStatus,
    color::{self, Rgb, oklab, srgb_to_linear},
    config::{ColorMode, Lighting, Mapping, PointLight, Settings},
    vision::{PALETTE_LIMIT, SceneState, Vision},
};
use mapping::MapKey;

const MAX_SCENE_AGE: Duration = Duration::from_secs(2);
const FLASH_MAX_AGE: Duration = Duration::from_millis(250);
const DARK_SIGNAL: f32 = 0.008;

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LightOutput {
    pub(crate) id: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) pixels: Vec<strip::Pixel>,
    pub(crate) rgb: Rgb,
    pub(crate) brightness: f32,
    flash: f32,
    accent: f32,
    sampled_rgb: Option<Rgb>,
    #[serde(skip)]
    weights: Option<Arc<[f32]>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Output {
    music: Option<studio::Meter>,
    revision: u64,
    generation: Option<u64>,
    sequence: Option<u64>,
    scene_revision: Option<u64>,
    grid: Option<[u32; 2]>,
    #[serde(skip)]
    active: Option<crate::vision::Rect>,
    #[serde(skip)]
    rectified_size: Option<[u32; 2]>,
    uptime_ms: f64,
    tick_ms: f64,
    input_age_ms: Option<f64>,
    ambient_rgb: Option<Rgb>,
    pub(crate) lights: Vec<LightOutput>,
    #[serde(skip)]
    pub(crate) off: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Weights {
    revision: u64,
    generation: Option<u64>,
    sequence: Option<u64>,
    scene_revision: Option<u64>,
    grid: [u32; 2],
    active: crate::vision::Rect,
    rectified_size: [u32; 2],
    weights: Arc<[f32]>,
}

#[cfg(test)]
impl LightOutput {
    pub(crate) fn fixture(id: &str, rgb: Rgb, brightness: f32) -> Self {
        Self {
            id: id.into(),
            rgb,
            brightness,
            ..Self::default()
        }
    }
}

impl Output {
    pub fn weights(&self, light_id: &str) -> Option<Weights> {
        Some(Weights {
            revision: self.revision,
            generation: self.generation,
            sequence: self.sequence,
            scene_revision: self.scene_revision,
            grid: self.grid?,
            active: self.active?,
            rectified_size: self.rectified_size?,
            weights: self
                .lights
                .iter()
                .find(|light| light.id == light_id)?
                .weights
                .clone()?,
        })
    }
}

#[derive(Default)]
struct Engine {
    cadence: cadence::Cadence,
    movie_phase: f32,
    player: Option<studio::Player>,
    audio: Option<crate::music::Features>,
    lights: HashMap<String, strip::Group>,
    last_tick: Option<Instant>,
    input: Option<(u64, u64, u64, u64)>,
    last_input: Option<Arc<SceneState>>,
    last_lighting: Option<Lighting>,
    flash: Option<(u64, u64)>,
    flash_after: Option<Instant>,
    cut_at: Option<Instant>,
}

struct Lamp {
    map: Option<(MapKey, Arc<[f32]>)>,
    lab: Rgb,
    target: Rgb,
    base: f32,
    intensity: f32,
    secondary: Option<Rgb>,
    reliable: Rgb,
    winner: Option<Rgb>,
    sampled_rgb: Option<Rgb>,
    pulse: Option<(Instant, f32)>,
}

impl Default for Lamp {
    fn default() -> Self {
        let white = [1., 0., 0.];
        Self {
            map: None,
            lab: white,
            target: white,
            base: 0.,
            intensity: 0.,
            secondary: None,
            reliable: white,
            winner: None,
            sampled_rgb: None,
            pulse: None,
        }
    }
}

fn seconds(duration: Duration) -> f32 {
    duration.as_secs_f32()
}

fn alpha(dt: f32, tau: f32) -> f32 {
    if tau == 0. { 1. } else { -(-dt / tau).exp_m1() }
}

fn time_constant(dynamics: f64) -> f32 {
    let anchors = [2., 0.8, 0.3, 0.09, 0.];
    let x = dynamics as f32 * 4.;
    let i = (x as usize).min(3);
    anchors[i] + (x - i as f32) * (anchors[i + 1] - anchors[i])
}

impl Lamp {
    fn sample(
        &mut self,
        settings: &Settings,
        light: &PointLight,
        scene: &SceneState,
        textured: bool,
    ) {
        self.secondary = None;
        let key = MapKey::new(scene, settings.room.tv.diagonal_inches, light);
        if self.map.as_ref().is_none_or(|(old, _)| *old != key) {
            let weights = key.weights().into();
            self.map = Some((key, weights));
        }
        let l = &settings.lighting;
        let o = &light.overrides;
        if !matches!(light.mapping, Mapping::Fixed { .. })
            && (!l.algorithms.base_colors || scene.palette.is_empty())
        {
            self.intensity = 0.;
            self.winner = None;
            self.sampled_rgb = None;
            self.target = [1., 0., 0.];
            return;
        }
        let weights = &self.map.as_ref().unwrap().1;
        let mode = if matches!(l.movie_style, MovieStyle::Halo | MovieStyle::Aurora) {
            o.mode.unwrap_or(ColorMode::Natural)
        } else {
            o.mode.unwrap_or(l.mode)
        };
        let (rgb, luminance) = if let Mapping::Fixed { rgb } = light.mapping {
            self.winner = None;
            self.sampled_rgb = None;
            (rgb.map(|c| srgb_to_linear(f32::from(c) / 255.)), 1.)
        } else {
            let aurora = l.movie_style == MovieStyle::Aurora;
            let mut natural = [0.; 3];
            let mut support = [0.; PALETTE_LIMIT];
            let mut luminance = 0.;
            for ((cell, affinity), &weight) in
                scene.cells.iter().zip(&scene.affinity).zip(weights.iter())
            {
                luminance += cell.luminance * weight;
                for (sum, component) in natural.iter_mut().zip(cell.rgb) {
                    *sum += weight * component;
                }
                if mode != ColorMode::Natural || textured {
                    // Independent sums avoid a serial dependency on the dominant color.
                    for (sum, affinity) in support.iter_mut().zip(affinity.weights()) {
                        *sum += weight * affinity;
                    }
                }
            }
            self.sampled_rgb = Some(natural.map(color::linear_to_srgb));
            let rgb = if mode == ColorMode::Natural {
                self.winner = None;
                natural
            } else {
                let distance = |lab: Rgb, previous: Rgb| {
                    lab.into_iter()
                        .zip(previous)
                        .map(|(a, b)| (a - b).powi(2))
                        .sum::<f32>()
                };
                let score = |i: usize| {
                    support[i]
                        + self
                            .winner
                            .filter(|&previous| distance(scene.palette[i].lab, previous) < 0.012)
                            .map_or(0., |_| 0.045)
                };
                let winner = (0..scene.palette.len())
                    .max_by(|&a, &b| score(a).total_cmp(&score(b)))
                    .unwrap();
                self.winner = Some(scene.palette[winner].lab);
                scene.palette[winner].rgb
            };
            if aurora && luminance >= DARK_SIGNAL {
                let gains = o.rgb_gains.unwrap_or([1.; 3]);
                let washed = ambient_linear(scene);
                let tint: Rgb = std::array::from_fn(|i| washed[i] * gains[i] as f32);
                let peak = tint.into_iter().fold(0., f32::max);
                if peak > 0. {
                    self.secondary = Some(oklab(tint.map(|v| v / peak)));
                }
            } else if textured && luminance >= DARK_SIGNAL {
                let gains = o.rgb_gains.unwrap_or([1.; 3]);
                self.secondary = scene
                    .palette
                    .iter()
                    .zip(support)
                    .filter(|(color, weight)| {
                        *weight > 0.08 && color.rgb != rgb && color.lab[0] > 0.25
                    })
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                    .and_then(|(color, _)| {
                        let tint: Rgb =
                            std::array::from_fn(|i| (color.rgb[i] * gains[i] as f32).min(1.));
                        let peak = tint.into_iter().fold(0., f32::max);
                        (peak > 0.).then(|| oklab(tint.map(|v| v / peak)))
                    });
            }
            (rgb, luminance)
        };
        let gains = o.rgb_gains.unwrap_or([1.; 3]);
        let rgb: Rgb = std::array::from_fn(|i| (rgb[i] * gains[i] as f32).clamp(0., 1.));
        let maximum = rgb.into_iter().fold(0., f32::max);
        if matches!(light.mapping, Mapping::Fixed { .. }) {
            self.reliable = oklab(rgb);
        } else if luminance >= DARK_SIGNAL && maximum > 0. {
            let mut lab = oklab(rgb.map(|v| v / maximum));
            let saturation = o.saturation.unwrap_or(l.saturation) as f32
                * if mode == ColorMode::Vibrant { 1.3 } else { 1. };
            lab[1] *= saturation;
            lab[2] *= saturation;
            if let Some(tint) = &mut self.secondary {
                tint[1] *= saturation;
                tint[2] *= saturation;
            }
            self.reliable = lab;
        }
        self.target = self.reliable;
        self.intensity = (l.brightness as f32
            * o.gain.unwrap_or(1.) as f32
            * luminance.sqrt().max(o.floor.unwrap_or(l.floor) as f32))
        .clamp(0., 1.);
    }

    fn envelope(&self, now: Instant, response: &crate::config::ResponseTuning) -> f32 {
        let Some((start, peak)) = self.pulse else {
            return 0.;
        };
        let age = seconds(now.saturating_duration_since(start));
        let attack = response.flash_attack as f32;
        let decay = response.flash_decay as f32;
        if age < attack {
            peak * age / attack
        } else if decay > 0. {
            peak * (-(age - attack) / decay).exp()
        } else if age == attack {
            peak
        } else {
            0.
        }
    }
}

impl Engine {
    fn tick(
        &mut self,
        now: Instant,
        settings: &Settings,
        scene: Option<Arc<SceneState>>,
        capture: &CaptureStatus,
        started: Instant,
    ) -> Output {
        let dt = self
            .last_tick
            .replace(now)
            .map_or(0., |last| seconds(now.saturating_duration_since(last)));
        let off = capture.state == "off";
        let accepts = matches!(capture.state, "streaming" | "ended" | "starting");
        let scene = scene.or_else(|| self.last_input.clone()).filter(|scene| {
            accepts
                && scene.generation == capture.generation
                && (capture.state == "ended"
                    || now.saturating_duration_since(scene.received) <= MAX_SCENE_AGE)
        });
        let input = scene.as_ref().map(|s| {
            (
                s.generation,
                s.sequence,
                s.settings_revision,
                settings.revision,
            )
        });
        let refresh = input != self.input;
        let hold_base = settings.lighting.algorithms.stabilize
            && scene.as_ref().is_some_and(|s| {
                s.events.still_since.is_some()
                    && self.last_input.as_ref().is_some_and(|last| {
                        last.events.still_since == s.events.still_since
                            && last.generation == s.generation
                            && last.settings_revision == s.settings_revision
                    })
            })
            && self.input.is_some_and(|id| id.3 == settings.revision);
        let tuning_changed = self.last_lighting.as_ref() != Some(&settings.lighting);
        if tuning_changed {
            self.last_lighting = Some(settings.lighting.clone());
        }
        if input.map(|id| id.0) != self.input.map(|id| id.0) {
            self.cut_at = None;
            for lamp in self.lights.values_mut().flat_map(|group| &mut group.lamps) {
                lamp.winner = None;
                lamp.reliable = [1., 0., 0.];
                lamp.pulse = None;
            }
        }
        if input.is_none() {
            self.flash_after = Some(now);
        }
        if refresh
            && scene.as_ref().is_some_and(|s| {
                s.events.cut && now.saturating_duration_since(s.received) <= FLASH_MAX_AGE
            })
        {
            self.cut_at = scene.as_ref().map(|s| s.received);
        }
        if refresh && let Some(next) = &scene {
            self.cadence.observe(self.last_input.as_deref(), next);
        }
        self.input = input;
        self.last_input = scene.clone();
        let event = scene.as_ref().and_then(|s| {
            let flash = s.last_flash.as_ref()?;
            let id = (s.generation, flash.sequence);
            if self.flash == Some(id) {
                return None;
            }
            self.flash = Some(id);
            (now.saturating_duration_since(flash.received) <= FLASH_MAX_AGE
                && self.flash_after.is_none_or(|after| flash.received > after))
            .then_some(flash)
        });
        if off {
            self.lights.clear();
        }
        let studio_mode = settings.input.effect == crate::config::MusicEffect::Studio;
        if let Some(audio) = self.audio {
            self.player
                .get_or_insert_default()
                .advance(now, dt, audio, settings);
        } else {
            self.player = None;
        }
        let mut lights = Vec::with_capacity(settings.room.lights.len());
        let l = &settings.lighting;
        let r = &l.response;
        let movie = scene.is_some() && self.audio.is_none() && l.movie_style != MovieStyle::Classic;
        if movie
            && matches!(l.movie_style, MovieStyle::Flow | MovieStyle::Aurora)
            && capture.state != "ended"
            && let Some(s) = &scene
            && s.events.still_since.is_none()
        {
            self.movie_phase = (self.movie_phase
                + dt.min(0.1) * l.dynamics as f32 * (0.32 + s.events.activity))
                .rem_euclid(std::f32::consts::TAU);
        }
        let music_field =
            self.audio.is_some() && scene.is_none() && settings.input.effect.is_room();
        let echo = music_field
            && self
                .player
                .as_ref()
                .is_some_and(|p| p.effect() == MusicEffect::Echo);
        for light in &settings.room.lights {
            let group = match self.lights.get_mut(&light.id) {
                Some(group) => group,
                None => self.lights.entry(light.id.clone()).or_default(),
            };
            let dynamics = light.overrides.dynamics.unwrap_or(l.dynamics) as f32;
            let layout = light
                .strip
                .as_ref()
                .filter(|s| s.mode == crate::config::StripMode::Addressable && s.count > 1);
            let levels = strip::Strengths::from_overrides(&light.overrides);
            let textured = !movie
                && layout.is_some()
                && levels.enabled()
                && l.algorithms.radiance
                && l.algorithms.base_colors
                && l.flashes
                && light.overrides.flashes.unwrap_or(true)
                && dynamics > 0.
                && !matches!(light.mapping, Mapping::Fixed { .. });
            let active = textured
                && capture.state != "ended"
                && scene.as_ref().is_some_and(|s| {
                    s.settings_revision == settings.revision
                        && !(l.algorithms.stabilize && s.events.still_since.is_some())
                });
            if active {
                group
                    .texture
                    .advance(dt, scene.as_ref().unwrap().events.activity, dynamics);
            }
            let texture = group.texture;
            let fixture = light;
            lights.push(group.render(light, |lamp, light, index| {
                if let Some(scene) = &scene
                    && ((refresh && !hold_base) || tuning_changed)
                {
                    lamp.sample(settings, light, scene, textured && levels.waves > 0.);
                }
                let music_only = self.audio.is_some() && scene.is_none();
                let studio = self
                    .player
                    .as_ref()
                    .filter(|_| studio_mode && !matches!(light.mapping, Mapping::Fixed { .. }));
                let composition =
                    studio.map(|player| player.target(settings, fixture, light, index));
                let fixed = matches!(light.mapping, Mapping::Fixed { .. });
                if music_field
                    && !fixed
                    && let Some(player) = &self.player
                {
                    (lamp.target, lamp.intensity) =
                        player.room_target(settings, fixture, light, index);
                } else if music_only && let Some(result) = composition {
                    (lamp.target, lamp.intensity) = result;
                } else if let Some(audio) = self.audio.filter(|_| music_only) {
                    (lamp.target, lamp.intensity) = music::target(
                        &audio,
                        settings,
                        light,
                        now.saturating_duration_since(started).as_secs_f32(),
                    );
                }
                let live = (scene.is_some() || music_only) && l.brightness > 0.;
                let flashes = live
                    && !movie
                    && l.flashes
                    && light.overrides.flashes.unwrap_or(true)
                    && !matches!(light.mapping, Mapping::Fixed { .. });
                if !flashes || !l.algorithms.flash_detection {
                    lamp.pulse = None;
                } else if let Some(event) = event {
                    let spatial = lamp.map.as_ref().map_or(0., |(_, weights)| {
                        weights
                            .iter()
                            .zip(&event.local_scores)
                            .map(|(w, s)| w * s)
                            .sum()
                    });
                    let peak = (spatial.max(event.global_score)
                        * light
                            .overrides
                            .flash_sensitivity
                            .unwrap_or(r.flash_sensitivity) as f32
                        * light.overrides.dynamics.unwrap_or(l.dynamics) as f32)
                        .min(1.);
                    if peak > 0. {
                        lamp.pulse = Some((now, peak.max(lamp.envelope(now, r))));
                    }
                }
                let mut target = if live { lamp.intensity } else { 0. };
                if !music_only
                    && !matches!(light.mapping, Mapping::Fixed { .. })
                    && let Some(audio) = self.audio
                {
                    let (_, level) = music::energy(&audio, settings, light);
                    target *= 0.45 + 0.55 * composition.map_or(level, |v| v.1);
                }
                if movie && !fixed && l.movie_style == MovieStyle::Flow {
                    let flow = field::flow(light.position, self.movie_phase);
                    target *= 1. - dynamics * 0.28 * (1. - flow);
                }
                let ribbon = if movie && !fixed && l.movie_style == MovieStyle::Aurora {
                    let ribbon = field::curtain(light.position, self.movie_phase, 0.65, 0.16);
                    let floor = light.overrides.floor.unwrap_or(l.floor) as f32
                        * l.brightness as f32
                        * light.overrides.gain.unwrap_or(1.) as f32;
                    target -= (target - floor).max(0.) * dynamics * 0.36 * (1. - ribbon * ribbon);
                    Some(ribbon)
                } else {
                    None
                };
                let base_tau = time_constant(light.overrides.dynamics.unwrap_or(l.dynamics));
                let tau = if off || l.brightness == 0. {
                    0.
                } else if !live {
                    0.28
                } else if (music_field || movie) && !fixed {
                    let response = if target >= lamp.base {
                        r.attack
                    } else {
                        r.release
                    };

                    let minimum = if echo { 0.045 } else { 0.12 };
                    response
                        .map_or(if echo { base_tau * 0.4 } else { base_tau }, |v| v as f32)
                        .max(minimum)
                } else if target >= lamp.base {
                    r.attack.map_or(base_tau, |v| v as f32)
                } else {
                    r.release.map_or(base_tau, |v| v as f32)
                };
                let cut = self.cut_at.is_some_and(|at| {
                    now.saturating_duration_since(at) < Duration::from_millis(150)
                });
                let blend = if movie && !fixed && tau >= 0.12 {
                    self.cadence.blend(dt, tau)
                } else if live && cut && !movie {
                    alpha(dt, tau * (1. - r.cut as f32))
                } else {
                    alpha(dt, tau)
                };
                lamp.base += blend * (target - lamp.base);
                if lamp.base < 0.00001 {
                    lamp.base = 0.;
                }
                let mut color_target = lamp.target;
                if let (Some(ribbon), Some(tint)) = (ribbon, lamp.secondary) {
                    for (value, other) in color_target.iter_mut().zip(tint) {
                        *value += (other - *value) * dynamics * 0.55 * ribbon;
                    }
                }
                let mut modulation = 0.;
                if active && let Some(strip) = layout {
                    let (delta, mix) = texture.sample(strip, index, dynamics, levels);
                    let gain = l.brightness as f32 * light.overrides.gain.unwrap_or(1.) as f32;
                    let floor = gain * light.overrides.floor.unwrap_or(l.floor) as f32;
                    modulation =
                        ((lamp.base - floor).max(0.) * delta).min((gain - lamp.base).max(0.));
                    if delta > 1. && lamp.base > floor {
                        let headroom = (gain.min(1.) - lamp.base).max(0.);
                        modulation = modulation.max(
                            headroom * (delta - 1.).min(1.) * ((lamp.base - floor) * 10.).min(1.),
                        );
                    }
                    if let Some(tint) = lamp.secondary {
                        for (v, other) in color_target.iter_mut().zip(tint) {
                            *v += (other - *v) * mix;
                        }
                    }
                }
                for (value, target) in lamp.lab.iter_mut().zip(color_target) {
                    *value += blend * (target - *value);
                }
                let base_enabled =
                    l.algorithms.base_colors || matches!(light.mapping, Mapping::Fixed { .. });
                let brightness = if base_enabled { lamp.base } else { 0. };
                let pulse = self
                    .audio
                    .and_then(|a| a.pulse)
                    .filter(|_| {
                        flashes && settings.input.effect == crate::config::MusicEffect::Pulse
                    })
                    .map_or(0., |(t, strength)| {
                        strength
                            * dynamics
                            * (-seconds(now.saturating_duration_since(t)) / 0.16).exp()
                    });
                let flash = (lamp.envelope(now, r).max(pulse)
                    * r.flash_gain as f32
                    * l.brightness as f32
                    * light.overrides.gain.unwrap_or(1.) as f32)
                    .min((r.flash_limit as f32 - brightness).max(0.));
                let base = brightness + flash;
                let mut lab = if base_enabled { lamp.lab } else { [1., 0., 0.] };
                let mut accent = 0.;
                if flashes
                    && l.immersion > 0.
                    && let Some(scene) = &scene
                    && scene.settings_revision == settings.revision
                    && let Some((strength, rgb)) = effects::accent(scene, settings, light, now)
                {
                    let o = &light.overrides;
                    accent = (strength
                        * l.immersion as f32
                        * l.brightness as f32
                        * o.gain.unwrap_or(1.) as f32
                        * r.flash_gain as f32
                        * o.flash_sensitivity.unwrap_or(r.flash_sensitivity) as f32)
                        .min((r.flash_limit as f32 - base).max(0.));
                    let gains = o.rgb_gains.unwrap_or([1.; 3]);
                    let mut tint =
                        oklab(std::array::from_fn(|i| (rgb[i] * gains[i] as f32).min(1.)));
                    let saturation = o.saturation.unwrap_or(l.saturation) as f32;
                    tint[1] *= saturation;
                    tint[2] *= saturation;
                    let mix = accent / (base + accent).max(f32::EPSILON);
                    for (value, target) in lab.iter_mut().zip(tint) {
                        *value += mix * (target - *value);
                    }
                }
                // Keep the full event contribution and respect its output ceiling.
                if flash + accent > 0. {
                    modulation = modulation.min((r.flash_limit as f32 - base - accent).max(0.));
                }
                LightOutput {
                    id: String::new(),
                    pixels: Vec::new(),
                    rgb: color::display(lab),
                    brightness: (base + accent + modulation).clamp(0., 1.),
                    accent,
                    flash,
                    sampled_rgb: scene.as_ref().and(lamp.sampled_rgb),
                    weights: lamp
                        .map
                        .as_ref()
                        .filter(|(_, w)| scene.is_some() && !w.is_empty())
                        .map(|(_, weights)| weights.clone()),
                }
            }));
        }
        // All configured IDs are now present. Only deletions require a sweep.
        if self.lights.len() > lights.len() {
            self.lights
                .retain(|id, _| settings.room.lights.iter().any(|light| &light.id == id));
        }
        self.cadence.advance(dt);
        Output {
            music: self.player.as_ref().and_then(studio::Player::meter),
            revision: settings.revision,
            generation: input.map(|id| id.0),
            sequence: input.map(|id| id.1),
            scene_revision: input.map(|id| id.2),
            grid: scene.as_ref().map(|s| s.grid),
            active: scene.as_ref().map(|s| s.active),
            rectified_size: scene.as_ref().map(|s| s.rectified_size),
            uptime_ms: now.saturating_duration_since(started).as_secs_f64() * 1000.,
            tick_ms: now.elapsed().as_secs_f64() * 1000.,
            input_age_ms: scene
                .as_ref()
                .map(|s| now.saturating_duration_since(s.received).as_secs_f64() * 1000.),
            ambient_rgb: scene
                .as_ref()
                .filter(|s| !s.palette.is_empty())
                .map(|scene| ambient_rgb(scene)),
            lights,
            off,
        }
    }
}

fn ambient_linear(scene: &SceneState) -> Rgb {
    let mut rgb = [0.; 3];
    for color in &scene.palette {
        for (sum, component) in rgb.iter_mut().zip(color.rgb) {
            *sum += color.weight * component;
        }
    }
    rgb
}
fn ambient_rgb(scene: &SceneState) -> Rgb {
    ambient_linear(scene).map(color::linear_to_srgb)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftSample {
    #[serde(flatten)]
    map: Weights,
    pixels: Vec<strip::Pixel>,
    rgb: Rgb,
    sampled_rgb: Option<Rgb>,
    brightness: f32,
}

pub fn draft_sample(
    scene: &SceneState,
    settings: &Settings,
    light: &PointLight,
) -> Option<DraftSample> {
    let output = strip::Group::default().render(light, |lamp, point, _| {
        lamp.sample(settings, point, scene, false);
        LightOutput {
            rgb: color::display(lamp.target),
            sampled_rgb: lamp.sampled_rgb,
            brightness: lamp.intensity,
            weights: lamp
                .map
                .as_ref()
                .filter(|(_, w)| !w.is_empty())
                .map(|(_, w)| w.clone()),
            ..Default::default()
        }
    });
    let weights = output.weights?;
    Some(DraftSample {
        map: Weights {
            revision: settings.revision,
            generation: Some(scene.generation),
            sequence: Some(scene.sequence),
            scene_revision: Some(scene.settings_revision),
            grid: scene.grid,
            active: scene.active,
            rectified_size: scene.rectified_size,
            weights,
        },
        rgb: output.rgb,
        sampled_rgb: output.sampled_rgb,
        brightness: output.brightness,
        pixels: output.pixels,
    })
}

pub(crate) struct Preview {
    pub owner: [u32; 4],
    pub settings: Arc<Settings>,
    pub expires: Instant,
}

pub(crate) struct Identification {
    pub id: String,
    pub started: Instant,
}

impl Identification {
    // Override only the published frame. The scene and lamp histories keep advancing.
    fn apply(&self, now: Instant, settings: &Settings, lights: &mut [LightOutput]) {
        let phase = now.saturating_duration_since(self.started).as_millis() / 250;
        if phase >= 6 {
            return;
        }
        let Some((light, point)) = lights
            .iter_mut()
            .zip(&settings.room.lights)
            .find(|(light, _)| light.id == self.id)
        else {
            return;
        };
        let on = phase.is_multiple_of(2);
        light.rgb = if on { [1.; 3] } else { [0.; 3] };
        light.brightness = if on {
            (settings.lighting.brightness * point.overrides.gain.unwrap_or(1.)).min(1.) as f32
        } else {
            0.
        };
        if let Some(strip) = &point.strip
            && strip.mode == crate::config::StripMode::Monochrome
            && on
        {
            light.rgb = strip.tint.map(|v| f32::from(v) / 255.);
        }
        light.pixels.fill(strip::Pixel {
            rgb: light.rgb,
            brightness: light.brightness,
        });
        light.flash = 0.;
        light.accent = 0.;
    }
}

pub fn start(
    mut vision: Vision,
    mut settings: watch::Receiver<Arc<Settings>>,
    preview: watch::Receiver<Option<Preview>>,
    identify: watch::Receiver<Option<Identification>>,
    mut inputs: music::Inputs,
    mut shutdown: watch::Receiver<bool>,
    metrics: Arc<crate::performance::Metrics>,
) -> watch::Receiver<Option<Arc<Output>>> {
    let (sender, receiver) = watch::channel(None);
    tokio::spawn(async move {
        let started = Instant::now();
        let mut previous = None;
        let mut engine = Engine::default();
        let mut timer = tokio::time::interval(Duration::from_secs_f64(1. / 60.));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut coordinator = music::Coordinator::default();
        let mut handoff = music::Handoff::default();
        let mut music_settings: Option<(Arc<Settings>, Arc<Settings>)> = None;
        let mut parked = false;
        loop {
            tokio::select! {
                _ = shutdown.changed() => return,
                res = inputs.command.changed() => if res.is_err(){return;},
                res = settings.changed() => if res.is_err(){return;},
                res = inputs.audio.changed(), if parked => if res.is_err(){return;},
                changed = vision.changed(), if parked => if !changed{return;},
                _ = timer.tick(), if !parked => {},
            }
            let settings = settings.borrow().clone();
            let now = Instant::now();
            let adjustment = preview
                .borrow()
                .as_ref()
                .filter(|preview| {
                    preview.expires > now && preview.settings.revision == settings.revision
                })
                .map(|preview| preview.settings.clone());
            let editing = adjustment.is_some();
            let settings = adjustment.unwrap_or(settings);
            let mut capture = inputs.capture.borrow().clone();
            let mut scene = vision.current(settings.revision);
            let audio = *inputs.audio.borrow_and_update();
            let command = *inputs.command.borrow();
            let video = scene.as_ref().is_some_and(|s| {
                s.generation == capture.generation
                    && ((capture.state == "streaming"
                        && now.saturating_duration_since(s.received) < MAX_SCENE_AGE)
                        || (capture.state == "ended" && !settings.input.automatic_standby))
            });
            // The analyzed scene is cleared during music. Only a fresh raw
            // capture can justify bridging an interruption back to TV.
            let auto = settings.input.mode == crate::config::InputMode::Auto;
            let available = video
                || (auto
                    && capture.state == "streaming"
                    && vision.latest_capture().is_some_and(|f| {
                        f.generation == capture.generation
                            && now.saturating_duration_since(f.received) < MAX_SCENE_AGE
                    }));
            let audio = handoff.select(now, settings.input, command, audio, available);
            let activity = coordinator.update(now, settings.input, command, audio, video);
            vision.suspend(auto && activity.music_active);
            let settings = if settings.input.uses_music_levels(activity.music_active)
                && let Some(levels) = settings.lighting.music_levels
            {
                if music_settings
                    .as_ref()
                    .is_none_or(|(source, _)| !Arc::ptr_eq(source, &settings))
                {
                    let mut effective = (*settings).clone();
                    effective.lighting.brightness = levels.brightness;
                    effective.lighting.dynamics = levels.dynamics;
                    music_settings = Some((settings, Arc::new(effective)));
                }
                music_settings.as_ref().unwrap().1.clone()
            } else {
                music_settings = None;
                settings
            };
            inputs.status.send_if_modified(|old| {
                let changed = *old != activity;
                *old = activity;
                changed
            });
            let was_parked = parked;
            parked = !activity.processing_active;
            if parked
                && was_parked
                && sender
                    .borrow()
                    .as_ref()
                    .is_some_and(|o: &Arc<Output>| o.revision == settings.revision)
            {
                continue;
            }
            if parked || was_parked {
                engine = Engine::default();
                timer.reset();
            }
            if parked
                || !activity.video_active
                    && (activity.music_active || settings.input.automatic_standby)
            {
                scene = None;
                capture.state = if parked { "off" } else { "waiting" };
            } else if command.running && settings.input.mode == crate::config::InputMode::Music {
                capture.state = "waiting";
            }
            engine.audio = activity.music_active.then_some(audio.features);
            let received = scene.as_ref().map(|s| s.received);
            let tick = Instant::now();
            let mut output = engine.tick(tick, &settings, scene, &capture, started);
            let mut identifying = false;
            if !output.off
                && let Some(request) = identify.borrow().as_ref()
            {
                identifying =
                    tick.saturating_duration_since(request.started) < Duration::from_millis(1500);
                request.apply(Instant::now(), &settings, &mut output.lights);
            }
            let sample = engine.last_input.as_ref().and_then(|scene| {
                if editing
                    || identifying
                    || scene.settings_revision != settings.revision
                    || tick.saturating_duration_since(scene.received) > Duration::from_millis(250)
                {
                    return None;
                }
                stability::Tick::sample(tick, &output, settings, scene.events.still_since)
            });
            let output = Arc::new(output);
            let id = output.generation.zip(output.sequence);
            let first = id.is_some() && id != previous;
            if first {
                previous = id;
            }
            let ms = output.tick_ms;
            sender.send_replace(Some(output));
            if !parked {
                metrics.lighting(ms, received.filter(|_| first).map(|t| t.elapsed()), sample);
            }
        }
    });
    receiver
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        capture::{Frame, Pixels},
        vision::fixture_processor,
    };

    #[test]
    fn identification_overrides_only_the_target_for_three_pulses() {
        let mut settings = Settings::default();
        settings.room.lights[1].overrides.gain = Some(0.5);
        let started = Instant::now();
        let request = Identification {
            id: "right".into(),
            started,
        };
        for phase in 0..=6 {
            let mut lights = [
                LightOutput::fixture("left", [1., 0., 0.], 0.3),
                LightOutput::fixture("right", [0., 0., 1.], 0.4),
            ];
            request.apply(
                started + Duration::from_millis(phase * 250),
                &settings,
                &mut lights,
            );
            assert_eq!(lights[0].brightness, 0.3);
            assert_eq!(lights[0].rgb, [1., 0., 0.]);
            let expected = match phase {
                0 | 2 | 4 => ([1.; 3], 0.35),
                1 | 3 | 5 => ([0.; 3], 0.),
                _ => ([0., 0., 1.], 0.4),
            };
            assert_eq!((lights[1].rgb, lights[1].brightness), expected);
        }
    }

    fn frame(
        base: Instant,
        sequence: u64,
        generation: u64,
        left: [u8; 3],
        right: [u8; 3],
    ) -> Frame {
        let bgr = (0..160 * 90)
            .flat_map(|i| {
                let rgb = if i % 160 < 80 { left } else { right };
                [rgb[2], rgb[1], rgb[0]]
            })
            .collect();
        Frame {
            generation,
            sequence,
            received: base + Duration::from_millis(sequence * 33),
            pixels: Pixels {
                width: 160,
                height: 90,
                bgr,
            },
        }
    }

    fn capture(state: &'static str, generation: u64) -> CaptureStatus {
        CaptureStatus {
            state,
            generation,
            width: None,
            height: None,
            nominal_fps: None,
            fps: None,
            overwritten: 0,
            recovery: None,
            error: None,
        }
    }

    #[test]
    fn tuning_resamples_a_held_frame_without_changing_revision() {
        let start = Instant::now();
        let mut settings = Settings::default();
        settings.lighting.dynamics = 1.;
        settings.lighting.mode = ColorMode::Natural;
        settings.lighting.saturation = 1.;
        let scene = fixture_processor()(&frame(start, 0, 1, [0, 255, 0], [0, 255, 0]), &settings);
        let status = capture("ended", 1);
        let mut engine = Engine::default();
        let before = engine.tick(start, &settings, Some(scene), &status, start);
        assert!(before.lights[0].rgb[1] > 0.99);
        settings.lighting.saturation = 0.;
        let preview = engine.tick(
            start + Duration::from_millis(17),
            &settings,
            None,
            &status,
            start,
        );
        assert_eq!(preview.revision, before.revision);
        assert_eq!(preview.sequence, before.sequence);
        let [red, green, blue] = preview.lights[0].rgb;
        assert!((red - green).abs() < 0.001 && (blue - green).abs() < 0.001);
        settings.lighting.saturation = 1.;
        let restored = engine.tick(
            start + Duration::from_millis(34),
            &settings,
            None,
            &status,
            start,
        );
        assert!(restored.lights[0].rgb[1] > 0.99 && restored.lights[0].rgb[0] < 0.01);
    }

    #[test]
    fn wave_travels_by_distance_and_firelight_follows_local_changes() {
        use crate::{capture::pattern, config::Pattern};
        let start = Instant::now();
        let mut settings = Settings::default();
        settings.lighting.immersion = 1.;
        let mut process = fixture_processor();
        let mut engine = Engine::default();
        for (generation, kind) in [
            (1, Pattern::Explosion),
            (2, Pattern::Firelight),
            (3, Pattern::SolidColor),
            (4, Pattern::Lightning),
        ] {
            let status = capture("streaming", generation);
            let mut peaks = [(0_f32, 0); 4];
            let mut alternating = [false; 2];
            for sequence in 0..70 {
                let now = start + Duration::from_millis(((generation - 1) * 70 + sequence) * 33);
                let frame = Frame {
                    generation,
                    sequence,
                    received: now,
                    pixels: pattern::draw(kind, 640, 360, 0, sequence),
                };
                let scene = process(&frame, &settings);
                let output = engine.tick(now, &settings, Some(scene.clone()), &status, start);
                for (i, lamp) in output.lights.iter().enumerate() {
                    if lamp.accent > peaks[i].0 {
                        peaks[i] = (lamp.accent, sequence);
                    }
                }
                match kind {
                    Pattern::Explosion => {
                        if sequence == 17 {
                            assert!(scene.sources.iter().any(|s| s.wave && s.position[0] < 0.3));
                        }
                        if sequence >= 50 {
                            assert!(scene.sources.is_empty());
                        }
                    }
                    Pattern::Firelight => {
                        assert!(scene.sources.iter().all(|s| !s.wave));
                        let diff = output.lights[0].accent - output.lights[1].accent;
                        if diff.abs() > 0.01 && scene.sources.len() >= 2 {
                            alternating[usize::from(diff > 0.)] = true;
                        }
                    }
                    _ => assert!(scene.sources.is_empty()),
                }
            }
            if kind == Pattern::Explosion {
                assert!(
                    peaks.iter().all(|p| p.0 > 0.04) && peaks.windows(2).all(|p| p[0].1 < p[1].1),
                    "{peaks:?}"
                );
            }
            if kind == Pattern::Firelight {
                assert_eq!(alternating, [true, true], "{peaks:?}");
            }
        }
    }

    #[test]
    fn diagonal_tracks_continue_on_ceiling_and_floor_while_panning_stays_quiet() {
        use crate::{capture::pattern, config::Pattern};
        let start = Instant::now();
        let mut settings = Settings::default();
        settings.lighting.immersion = 1.;
        settings.room.lights[0].position = [1.5, 1.3, 1.8];
        settings.room.lights[1].position = [-1.5, -1.2, 1.8];
        let mut process = fixture_processor();
        let mut engine = Engine::default();
        for (generation, kind, frames) in
            [(1, Pattern::Panorama, 45), (2, Pattern::DiagonalComet, 136)]
        {
            let status = capture("streaming", generation);
            let mut peaks = [0_f32; 2];
            for sequence in 0..frames {
                let now = start + Duration::from_millis(((generation - 1) * 50 + sequence) * 33);
                let frame = Frame {
                    generation,
                    sequence,
                    received: now,
                    pixels: pattern::draw(kind, 640, 360, 0, sequence),
                };
                let scene = process(&frame, &settings);
                let output = engine.tick(now, &settings, Some(scene.clone()), &status, start);
                if kind == Pattern::Panorama {
                    assert!(!scene.highlights.is_empty());
                    assert!(
                        output.lights.iter().all(|l| l.accent == 0.),
                        "pan frame {sequence}"
                    );
                    assert!(
                        scene
                            .highlights
                            .iter()
                            .all(|h| h.velocity == 0. && h.velocity_y == 0.)
                    );
                } else if sequence % 72 == 25 {
                    let sign = if sequence < 72 { -1. } else { 1. };
                    assert!(
                        scene
                            .highlights
                            .iter()
                            .any(|h| h.velocity_y * sign > 0.6 && h.velocity * sign < -0.3)
                    );
                } else if sequence % 72 > 42 {
                    let index = (sequence / 72) as usize;
                    peaks[index] = peaks[index].max(output.lights[index].accent);
                    assert_eq!(output.lights[1 - index].accent, 0.);
                }
            }
            if kind == Pattern::DiagonalComet {
                assert!(peaks.iter().all(|peak| *peak > 0.08), "{peaks:?}");
            }
        }
    }

    #[cfg(feature = "flow")]
    #[test]
    fn dim_textured_motion_drives_an_accent_below_the_highlight_threshold() {
        let start = Instant::now();
        let mut settings = Settings::default();
        settings.lighting.immersion = 1.;
        let mut process = fixture_processor();
        let mut engine = Engine::default();
        let status = capture("streaming", 1);
        let mut lit = 0;
        for sequence in 0..18 {
            let now = start + Duration::from_millis(sequence * 33);
            let mut pixels = Pixels {
                width: 320,
                height: 180,
                bgr: vec![0; 320 * 180 * 3],
            };
            let left = 40 + sequence as usize * 5;
            for (i, pixel) in pixels.bgr.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let (x, y) = (i % 320, i / 320);
                let value = if (left..left + 40).contains(&x) && (62..102).contains(&y) {
                    34 + 28 * (((x - left) / 6 + y / 6) % 2)
                } else {
                    10 + (x / 5 * 37 + y / 4 * 13 + x / 5 * y / 4) % 16
                };
                pixel.fill(value as u8);
            }
            let frame = Frame {
                generation: 1,
                sequence,
                received: now,
                pixels,
            };
            let scene = process(&frame, &settings);
            let tracked = scene.highlights.iter().any(|spot| spot.velocity > 0.25);
            let output = engine.tick(now, &settings, Some(scene), &status, start);
            if tracked && output.lights.iter().any(|lamp| lamp.accent > 0.01) {
                lit += 1;
            }
        }
        assert!(lit >= 10, "lit {lit}");
    }

    #[test]
    fn paused_warm_picture_rejects_exposure_ripple_and_releases_on_change() {
        let start = Instant::now();
        let mut settings = Settings::default();
        settings.lighting.immersion = 1.;
        settings.lighting.dynamics = 1.;
        let mut process = fixture_processor();
        let mut engine = Engine::default();
        let status = capture("streaming", 1);
        let mut levels = Vec::new();
        let mut peak = 0_f32;
        for sequence in 0..=45 {
            let now = start + Duration::from_millis(sequence * 34);
            let d = (sequence % 2) as u8 * 4;
            let pixel = if sequence == 45 {
                [220, 40, 20]
            } else {
                [48 + d, 133 + d, 198 + d]
            };
            let frame = Frame {
                generation: 1,
                sequence,
                received: now,
                pixels: Pixels {
                    width: 320,
                    height: 180,
                    bgr: pixel.repeat(320 * 180),
                },
            };
            let scene = process(&frame, &settings);
            let output = engine.tick(now, &settings, Some(scene), &status, start);
            if (20..45).contains(&sequence) {
                for lamp in &output.lights {
                    peak = peak.max(lamp.accent);
                }
                levels.push(output.lights[0].brightness);
            }
            if sequence == 45 {
                let [r, _, b] = output.lights[0].rgb;
                assert!(b > r);
            }
        }
        let span =
            levels.iter().copied().fold(0., f32::max) - levels.iter().copied().fold(1., f32::min);
        assert!(peak == 0. && span < 0.001, "peak {peak}, span {span}");
    }

    #[test]
    fn immersion_ignores_bright_texture_and_tracks_dim_motion() {
        let start = Instant::now();
        let mut settings = Settings::default();
        settings.lighting.immersion = 1.;
        let mut peaks = [0_f32; 4];
        for (case, background) in [195, 18, 195, 195].into_iter().enumerate() {
            let mut process = fixture_processor();
            let mut engine = Engine::default();
            let status = capture("streaming", 1);
            for sequence in 0..12 {
                let now = start + Duration::from_millis(sequence * 33);
                let mut pixels = Pixels {
                    width: 320,
                    height: 180,
                    bgr: vec![background; 320 * 180 * 3],
                };
                let mut square = |x: usize, top: usize, size: usize, value| {
                    for y in top..top + size {
                        let offset = (y * 320 + x) * 3;
                        pixels.bgr[offset..offset + size * 3].fill(value);
                    }
                };
                let x = 45 + sequence as usize * 5;
                match case {
                    0 => square(90, 85, 5, if sequence % 2 == 0 { 223 } else { 227 }),
                    1 => square(x, 85, 12, 118),
                    2 if sequence == 4 => square(90, 85, 5, 255),
                    3 => {
                        // More fragments than the track budget, above a real moving object.
                        for i in 0..60 {
                            square(10 + i % 20 * 15, 10 + i / 20 * 15, 3, 255);
                        }
                        square(x, 85, 12, 255);
                    }
                    _ => {}
                }
                let frame = Frame {
                    generation: 1,
                    sequence,
                    received: now,
                    pixels,
                };
                let scene = process(&frame, &settings);
                let output = engine.tick(now, &settings, Some(scene), &status, start);
                for lamp in output.lights {
                    peaks[case] = peaks[case].max(lamp.accent);
                }
            }
        }
        assert_eq!(peaks[0], 0.);
        assert!(peaks[1] > 0.01, "{peaks:?}");
        assert_eq!(peaks[2], 0.);
        assert!(peaks[3] > 0.01, "{peaks:?}");
    }

    #[test]
    fn spatial_effects_follow_pixels_and_respect_controls() {
        use crate::{capture::pattern, config::Pattern};
        let start = Instant::now();
        let mut settings = Settings::default();
        settings.lighting.immersion = 1.;
        let mut process = fixture_processor();
        let mut engine = Engine::default();
        for (generation, kind) in [(1, Pattern::Confetti), (2, Pattern::Comet)] {
            let status = capture("streaming", generation);
            let mut peaks = [(0., 0); 4];
            for sequence in 0..68 {
                let now = start + Duration::from_millis(((generation - 1) * 70 + sequence) * 33);
                let frame = Frame {
                    generation,
                    sequence,
                    received: now,
                    pixels: pattern::draw(kind, 640, 360, 0, sequence),
                };
                let scene = process(&frame, &settings);
                let output = engine.tick(now, &settings, Some(scene.clone()), &status, start);
                for (i, lamp) in output.lights.iter().enumerate() {
                    if lamp.accent > peaks[i].0 {
                        peaks[i] = (lamp.accent, sequence);
                    }
                    if sequence == 0 {
                        assert_eq!(lamp.accent, 0.);
                    }
                }
                if kind == Pattern::Comet && sequence == 30 {
                    assert!(scene.highlights.iter().any(|spot| spot.velocity > 0.6));
                    assert!(output.lights[1].accent > 0.15);
                    assert!(output.lights[1].rgb[2] > output.lights[1].rgb[0]);
                    for (immersion, flashes) in [(0., true), (1., false)] {
                        let mut disabled = settings.clone();
                        disabled.lighting.immersion = immersion;
                        disabled.lighting.flashes = flashes;
                        let quiet =
                            engine.tick(now, &disabled, Some(scene.clone()), &status, start);
                        assert!(quiet.lights.iter().all(|l| l.accent == 0.));
                    }
                }
                if kind == Pattern::Comet && sequence == 67 {
                    assert!(output.lights.iter().all(|l| l.accent == 0.));
                }
            }
            if kind == Pattern::Confetti {
                assert!(peaks.iter().all(|p| p.0 > 0.08), "{peaks:?}");
                assert!(
                    peaks
                        .iter()
                        .enumerate()
                        .all(|(i, p)| peaks[..i].iter().all(|q| q.1 != p.1)),
                    "{peaks:?}"
                );
            } else {
                assert_eq!(peaks[2].0, 0., "{peaks:?}");
                assert!(peaks[0].1 < peaks[1].1 && peaks[1].1 < 40, "{peaks:?}");
                assert!(peaks[3].1 > 40 && peaks[3].0 > 0.1, "{peaks:?}");
            }
        }
    }

    #[test]
    fn aurora_follows_screen_colors_and_freezes_on_still_frames() {
        let mut settings = Settings::default();
        settings.lighting.movie_style = MovieStyle::Aurora;
        settings.lighting.dynamics = 1.;
        let start = Instant::now();
        let mut process = fixture_processor();
        let mut engine = Engine::default();
        let capture = capture("streaming", 1);
        let mut frozen = None;
        for i in 0..36 {
            let now = start + Duration::from_millis(i * 200);
            let mut f = frame(start, i, 1, [220, 30, 10], [10, 30, 220]);
            f.received = now;
            let scene = process(&f, &settings);
            let result = engine.tick(now, &settings, Some(scene.clone()), &capture, start);
            if i >= 25 {
                assert!(scene.events.still_since.is_some());
                assert!(engine.movie_phase > 0.);
                assert_eq!(
                    *frozen.get_or_insert(engine.movie_phase),
                    engine.movie_phase
                );
                assert!(result.lights[0].rgb[0] > result.lights[0].rgb[2]);
                assert!(result.lights[1].rgb[2] > result.lights[1].rgb[0]);
                assert!(
                    result
                        .lights
                        .iter()
                        .all(|l| l.flash == 0. && l.accent == 0.)
                );
            }
        }
    }

    #[test]
    fn halo_spreads_slow_frame_changes_and_resets_after_a_drop() {
        let start = Instant::now();
        let mut settings = Settings::default();
        settings.lighting.movie_style = MovieStyle::Halo;
        settings.lighting.dynamics = 1.;
        let capture = capture("streaming", 1);
        let mut engine = Engine::default();
        let mut process = fixture_processor();
        let mut tick = |i: u64, next: Option<(u64, u8)>| {
            let now = start + Duration::from_secs_f64(i as f64 / 60.);
            let scene = next.map(|(seq, v)| {
                let mut f = frame(start, seq, 1, [v; 3], [v; 3]);
                f.received = now;
                process(&f, &settings)
            });
            engine.tick(now, &settings, scene, &capture, start).lights[0].brightness
        };
        let mut last = tick(0, Some((0, 120)));
        for i in 1..12 {
            last = tick(i, None);
        }
        let mut steps = Vec::new();
        for i in 12..24 {
            let value = tick(i, (i == 12).then_some((1, 130)));
            steps.push(value - last);
            last = value;
        }
        assert!(steps[0] > 0.);
        assert!(
            steps.iter().all(|v| (v - steps[0]).abs() < 1e-5),
            "{steps:?}"
        );
        for i in 24..36 {
            last = tick(i, None);
        }
        let first = tick(36, Some((3, 140)));
        let second = tick(37, None);
        assert!(first - last > second - first && second > first);
    }

    #[test]
    fn streamer_still_frame_stops_strip_texture() {
        use crate::config::{Strip, StripMode};
        let mut settings = Settings::default();
        settings.room.lights.truncate(1);
        settings.room.lights[0].strip = Some(Strip {
            matrix: None,
            panels: None,
            count: 60,
            spacing_mm: 25.,
            yaw: 0.,
            pitch: 0.,
            mode: StripMode::Addressable,
            tint: [255; 3],
        });
        let start = Instant::now();
        for gaps in [
            &[200][..],
            &[167],
            &[143],
            &[100],
            &[144, 167, 180, 155, 200],
        ] {
            let mut process = fixture_processor();
            let mut engine = Engine::default();
            let mut now = start;
            let mut reference = None;
            for i in 0..40 {
                let mut f = frame(start, i, 1, [160; 3], [160; 3]);
                f.received = now;
                let scene = process(&f, &settings);
                let out = engine.tick(
                    now,
                    &settings,
                    Some(scene.clone()),
                    &capture("streaming", 1),
                    start,
                );
                if now.duration_since(start) >= Duration::from_secs(3) {
                    assert!(scene.events.still_since.is_some());
                    let pixels = &out.lights[0].pixels;
                    let baseline = reference.get_or_insert_with(|| pixels.clone());
                    for (pixel, first) in pixels.iter().zip(baseline) {
                        assert!((pixel.brightness - first.brightness).abs() < 0.001);
                    }
                }
                now += Duration::from_millis(gaps[i as usize % gaps.len()]);
            }
        }
    }

    #[test]
    fn studio_dynamics_changes_response_across_the_range() {
        let start = Instant::now();
        for preset in ["Electronic", "Minimal", "Piano", "Aurora"] {
            let steps = [0.1, 0.5, 0.8].map(|dynamics| {
                let mut settings = Settings::default();
                settings.input.effect = crate::config::MusicEffect::Studio;
                settings.studio.per_track = crate::config::studio::PerTrack::Both;
                settings.lighting.dynamics = dynamics;
                let mut engine = Engine {
                    last_tick: Some(start),
                    audio: Some(crate::music::Features {
                        sampled: Some(start),
                        level: Some(0.8),
                        bands: Some([0.8; 32]),
                        choice: Some(crate::music::Choice {
                            preset,
                            palette: "Glacier",
                        }),
                        ..Default::default()
                    }),
                    ..Default::default()
                };
                engine
                    .tick(
                        start + Duration::from_secs_f64(1. / 60.),
                        &settings,
                        None,
                        &capture("waiting", 0),
                        start,
                    )
                    .lights[1]
                    .brightness
            });
            assert!(
                steps[0] < steps[1] && steps[1] < steps[2],
                "{preset} {steps:?}"
            );
        }
    }

    #[test]
    fn addressable_texture_follows_scene_and_controls() {
        use crate::config::{LedMatrix, Strip, StripMode};
        let now = Instant::now();
        let mut settings = Settings::default();
        settings.room.lights.truncate(1);
        settings.lighting.dynamics = 1.;
        settings.lighting.algorithms.flash_detection = false;
        settings.room.lights[0].mapping = Mapping::Ambient;
        settings.room.lights[0].strip = Some(Strip {
            matrix: Some(LedMatrix {
                columns: 8,
                rows: 8,
                serpentine: true,
                tilt: 0.,
            }),
            panels: None,
            count: 64,
            spacing_mm: 20.,
            yaw: 0.,
            pitch: 0.,
            mode: StripMode::Addressable,
            tint: [255; 3],
        });
        let mut process = fixture_processor();
        let mut engine = Engine::default();
        let mut render = |n, left, right, settings: &Settings| {
            let frame = frame(now, n, 1, left, right);
            let scene = process(&frame, settings);
            let activity = scene.events.activity;
            let out = engine.tick(
                frame.received,
                settings,
                Some(scene),
                &capture("streaming", 1),
                now,
            );
            (activity, out.lights.into_iter().next().unwrap().pixels)
        };
        let red = [255, 0, 0];
        let (quiet, pixels) = render(0, red, red, &settings);
        assert_eq!(quiet, 0.);
        assert!(pixels.iter().all(|p| p.rgb[0] > 0.95 && p.rgb[2] < 0.05));
        assert!(
            pixels
                .iter()
                .any(|p| (p.brightness - pixels[0].brightness).abs() > 0.03)
        );
        let (_, later) = render(1, red, red, &settings);
        assert!(
            later
                .iter()
                .zip(&pixels)
                .any(|(a, b)| (a.brightness - b.brightness).abs() > 0.001)
        );
        for n in 2..20 {
            let (_, held) = render(n, red, red, &settings);
            if n == 19 {
                assert!(held.iter().all(|p| p.brightness == held[0].brightness));
            }
        }
        let (busy, split) = render(20, red, [0, 0, 255], &settings);
        assert!(busy > 0.5);
        assert!(
            split
                .iter()
                .any(|p| (p.rgb[0] - split[0].rgb[0]).abs() > 0.05)
        );
        settings.lighting.flashes = false;
        let (_, muted) = render(21, red, red, &settings);
        assert!(muted.iter().all(|p| p.brightness == muted[0].brightness));
        settings.lighting.flashes = true;
        for (n, [noise, shimmer, waves]) in [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]
            .into_iter()
            .enumerate()
        {
            let o = &mut settings.room.lights[0].overrides;
            o.noise = Some(noise);
            o.shimmer = Some(shimmer);
            o.waves = Some(waves);
            let (_, pixels) = render(22 + n as u64, red, red, &settings);
            let low = pixels.iter().map(|p| p.brightness).fold(1., f32::min);
            let high = pixels.iter().map(|p| p.brightness).fold(0., f32::max);
            assert!(high <= settings.lighting.brightness as f32);
            if n == 0 {
                assert_eq!(low, high);
            } else {
                assert!(
                    high - low > muted[0].brightness,
                    "effect {n}: {low}..{high}"
                );
            }
        }
        let o = &mut settings.room.lights[0].overrides;
        o.noise = Some(1.01);
        assert!(settings.validate().is_err());
    }

    #[test]
    fn strip_pixels_follow_wiring_order_and_uniform_modes_share_brightness() {
        use crate::config::{Strip, StripMode};
        let now = Instant::now();
        let mut settings = Settings::default();
        settings.lighting.dynamics = 1.;
        settings.lighting.mode = ColorMode::Natural;
        settings.room.lights.truncate(1);
        settings.room.lights[0].position = [0.; 3];
        let mut strip = Strip {
            matrix: None,
            panels: None,
            count: 51,
            spacing_mm: 20.,
            yaw: 0.,
            pitch: 0.,
            mode: StripMode::Addressable,
            tint: [255, 128, 0],
        };
        let scene = fixture_processor()(&frame(now, 0, 1, [255, 0, 0], [0, 0, 255]), &settings);
        let mut engine = Engine::default();
        let status = capture("streaming", 1);
        let mut render = |strip| {
            settings.room.lights[0].strip = Some(strip);
            settings.revision += 1;
            let draft = draft_sample(&scene, &settings, &settings.room.lights[0]).unwrap();
            let out = engine.tick(now, &settings, Some(scene.clone()), &status, now);
            let lamp = out.lights.into_iter().next().unwrap();
            assert_eq!(draft.pixels.len(), lamp.pixels.len());
            assert!(
                draft
                    .rgb
                    .iter()
                    .zip(lamp.rgb)
                    .all(|(a, b)| (a - b).abs() < 1e-5)
            );
            assert!((lamp.weights.as_ref().unwrap().iter().sum::<f32>() - 1.).abs() < 1e-5);
            lamp
        };
        let forward = render(strip.clone());
        assert_eq!(forward.pixels.len(), 51);
        assert!(forward.pixels[0].rgb[0] > 0.95 && forward.pixels[50].rgb[2] > 0.95);
        let matrix = render(Strip {
            matrix: Some(crate::config::LedMatrix {
                columns: 3,
                rows: 2,
                serpentine: true,
                tilt: 0.,
            }),
            count: 6,
            spacing_mm: 500.,
            ..strip.clone()
        });
        assert_eq!(matrix.pixels.len(), 6);
        for i in [0, 5] {
            assert!(matrix.pixels[i].rgb[0] > 0.95);
        }
        for i in [2, 3] {
            assert!(matrix.pixels[i].rgb[2] > 0.95);
        }
        let panels = render(Strip {
            panels: Some(crate::config::panels::Panels {
                tilt: 0.,
                tiles: [0., -1., 1.]
                    .map(|x| crate::config::panels::Tile {
                        x,
                        y: 0.,
                        angle: 0.,
                        sides: 4,
                    })
                    .to_vec(),
            }),
            count: 3,
            spacing_mm: 500.,
            ..strip.clone()
        });
        assert_eq!(panels.pixels.len(), 3);
        assert!(panels.pixels[1].rgb[0] > 0.95 && panels.pixels[2].rgb[2] > 0.95);
        strip.yaw = 180.;
        let reverse = render(strip.clone());
        assert!(reverse.pixels[0].rgb[2] > 0.95 && reverse.pixels[50].rgb[0] > 0.95);
        strip.mode = StripMode::Uniform;
        let uniform = render(strip.clone());
        assert!(uniform.pixels.is_empty() && uniform.rgb[0] > 0.5 && uniform.rgb[2] > 0.5);
        strip.mode = StripMode::Monochrome;
        let mono = render(strip);
        assert_eq!(mono.rgb, [1., 128. / 255., 0.]);
        assert_eq!(mono.brightness, uniform.brightness);
        assert!(mono.brightness > 0.);
    }

    #[test]
    fn split_frame_follows_position_and_maps_remain_normalized() {
        let now = Instant::now();
        let mut settings = Settings::default();
        settings.lighting.dynamics = 1.;
        settings.lighting.mode = ColorMode::Natural;
        let mut process = fixture_processor();
        let frame = frame(now, 0, 1, [255, 0, 0], [0, 0, 255]);
        let scene = process(&frame, &settings);
        let mut engine = Engine::default();
        let status = capture("streaming", 1);
        for count in [1, 4, 16, 4] {
            let template = settings.room.lights[0].clone();
            settings.room.lights = (0..count)
                .map(|i| {
                    let mut light = template.clone();
                    light.id = format!("light-{i}");
                    light.position = [if i % 2 == 0 { -0.5 } else { 0.5 }, 0., -0.08];
                    light
                })
                .collect();
            settings.revision += 1;
            let output = engine.tick(now, &settings, Some(scene.clone()), &status, now);
            assert_eq!(output.lights.len(), count);
            assert_eq!(engine.lights.len(), count);
            for (i, light) in output.lights.iter().enumerate() {
                let (high, low) = if i % 2 == 0 { (0, 2) } else { (2, 0) };
                assert!(
                    light.rgb[high] > 0.95 && light.rgb[low] < 0.4,
                    "{:?}",
                    light.rgb
                );
                let weights = light.weights.as_ref().unwrap();
                assert!((weights.iter().sum::<f32>() - 1.).abs() < 0.00001);
                assert!(weights.iter().all(|w| w.is_finite() && *w >= 0.));
            }
        }
        let near = engine.lights["light-0"].lamps[0]
            .map
            .as_ref()
            .unwrap()
            .1
            .clone();
        settings.room.lights[0].position[2] = 3.;
        settings.revision += 1;
        let wide = engine.tick(now, &settings, Some(scene.clone()), &status, now);
        let max = |weights: &[f32]| weights.iter().copied().fold(0., f32::max);
        assert!(max(wide.lights[0].weights.as_ref().unwrap()) < max(&near));

        for (strategy, position, channel) in [
            (Mapping::Edge, [4., 0., 0.], 2),
            (Mapping::Edge, [-4., 0., 0.], 0),
            (
                Mapping::Custom {
                    rect: [0.6, 0., 1., 1.],
                },
                [-0.5, 0., 0.],
                2,
            ),
            (Mapping::Spatial, [0.5, 0., -0.08], 2),
        ] {
            settings.room.lights[0].mapping = strategy;
            settings.room.lights[0].position = position;
            settings.revision += 1;
            let output = engine.tick(now, &settings, Some(scene.clone()), &status, now);
            assert!(output.lights[0].rgb[channel] > 0.95);
        }
        settings.room.lights[0].mapping = Mapping::Ambient;
        settings.revision += 1;
        let output = engine.tick(now, &settings, Some(scene), &status, now);
        assert!((output.lights[0].rgb[0] - output.lights[0].rgb[2]).abs() < 0.0001);
    }

    #[test]
    fn elapsed_time_and_override_reset_keep_independent_histories() {
        let start = Instant::now();
        let mut settings = Settings::default();
        settings.lighting.dynamics = 0.5;
        settings.room.lights.truncate(2);
        settings.room.lights[1].overrides.dynamics = Some(1.);
        let scene = fixture_processor()(&frame(start, 0, 1, [255; 3], [255; 3]), &settings);
        let status = capture("streaming", 1);
        let mut results = Vec::new();
        for rate in [30, 60] {
            let mut engine = Engine::default();
            let initial = engine.tick(start, &settings, Some(scene.clone()), &status, start);
            assert_eq!(initial.lights[0].brightness, 0.);
            assert!(initial.lights[1].brightness > 0.69);
            let final_output = (1..=rate)
                .map(|n| {
                    engine.tick(
                        start + Duration::from_secs_f64(n as f64 / rate as f64),
                        &settings,
                        Some(scene.clone()),
                        &status,
                        start,
                    )
                })
                .last()
                .unwrap();
            results.push(final_output.lights[0].brightness);
            let mut edited = settings.clone();
            edited.room.lights[1].overrides.dynamics = None;
            let reset = Engine::default().tick(start, &edited, Some(scene.clone()), &status, start);
            assert_eq!(reset.lights[1].brightness, 0.);
        }
        assert!((results[0] - results[1]).abs() < 0.00001);
    }

    #[test]
    fn local_pulse_favors_the_light_on_the_same_side() {
        let start = Instant::now();
        let mut settings = Settings::default();
        settings.room.lights.truncate(2);
        settings.room.lights[0].position = [-0.5, 0., 0.];
        settings.room.lights[1].position = [0.5, 0., 0.];
        settings.lighting.dynamics = 1.;
        settings.lighting.response.flash_attack = 0.;
        let mut process = fixture_processor();
        let mut engine = Engine::default();
        let status = capture("streaming", 1);
        for sequence in 0..4 {
            let frame = frame(
                start,
                sequence,
                1,
                [if sequence == 2 { 255 } else { 30 }; 3],
                [30; 3],
            );
            let scene = process(&frame, &settings);
            let output = engine.tick(frame.received, &settings, Some(scene), &status, start);
            if sequence == 3 {
                assert!(output.lights[0].flash > 0.1);
                assert!(output.lights[0].flash > 5. * output.lights[1].flash);
            }
        }
    }

    #[test]
    fn algorithms_isolate_flash_output_and_keep_fixed_lights() {
        let start = Instant::now();
        let mut settings = Settings::default();
        settings.room.lights[1].mapping = Mapping::Fixed { rgb: [0, 255, 0] };
        settings.lighting.dynamics = 1.;
        settings.lighting.response.flash_attack = 0.;
        settings.lighting.algorithms.base_colors = false;
        settings.lighting.algorithms.motion = false;
        settings.lighting.algorithms.radiance = false;
        let mut process = fixture_processor();
        let mut engine = Engine::default();
        let status = capture("streaming", 1);
        for sequence in 0..8 {
            if sequence == 4 {
                settings.revision += 1;
                settings.lighting.algorithms.flash_detection = false;
            }
            let value = if sequence % 4 == 2 { 255 } else { 30 };
            let frame = frame(start, sequence, 1, [value; 3], [value; 3]);
            let scene = process(&frame, &settings);
            assert!(scene.palette.is_empty() && scene.affinity.is_empty());
            assert!(scene.sources.is_empty() && scene.highlights.is_empty());
            assert_eq!(scene.last_flash.is_some(), sequence == 3);
            let output = engine.tick(frame.received, &settings, Some(scene), &status, start);
            assert!(output.lights[1].brightness > 0.6);
            let lamp = &output.lights[0];
            assert_eq!(lamp.brightness, lamp.flash);
            assert_eq!(lamp.flash > 0., sequence == 3);
        }
    }

    #[test]
    fn confirmed_flash_runs_once_and_clears_on_loss_or_disable() {
        let start = Instant::now();
        let mut settings = Settings::default();
        settings.room.lights.truncate(2);
        settings.room.lights[1].mapping = Mapping::Fixed { rgb: [0, 255, 0] };
        settings.lighting.dynamics = 1.;
        settings.lighting.response.flash_attack = 0.;
        let mut process = fixture_processor();
        let mut engine = Engine::default();
        let status = capture("streaming", 1);
        let mut last = None;
        for (sequence, value) in [30, 30, 255, 30].into_iter().enumerate() {
            let frame = frame(start, sequence as u64, 1, [value; 3], [value; 3]);
            let scene = process(&frame, &settings);
            let output = engine.tick(
                frame.received,
                &settings,
                Some(scene.clone()),
                &status,
                start,
            );
            last = Some((scene, output));
        }
        let (scene, output) = last.unwrap();
        assert!(output.lights[0].flash > 0.1);
        assert_eq!(output.lights[1].flash, 0.);
        assert!(output.lights[1].weights.is_none());
        let next = scene.received + Duration::from_millis(100);
        let repeated = engine.tick(next, &settings, Some(scene.clone()), &status, start);
        assert!(repeated.lights[0].flash > 0. && repeated.lights[0].flash < output.lights[0].flash);

        settings.lighting.flashes = false;
        settings.revision += 1;
        let disabled = engine.tick(next, &settings, Some(scene.clone()), &status, start);
        assert_eq!(disabled.lights[0].flash, 0.);
        assert!(disabled.lights[0].brightness > 0.);
        settings.lighting.flashes = true;
        let lost = engine.tick(
            next + Duration::from_millis(100),
            &settings,
            None,
            &capture("reconnecting", 2),
            start,
        );
        assert!(lost.lights[0].brightness < disabled.lights[0].brightness);
        assert!(lost.lights[0].brightness > 0.);
        assert!(lost.generation.is_none());

        let frame = frame(start, 10, 2, [30; 3], [30; 3]);
        let restored = engine.tick(
            frame.received,
            &settings,
            Some(process(&frame, &settings)),
            &capture("streaming", 2),
            start,
        );
        assert_eq!(restored.generation, Some(2));
        assert_eq!(restored.lights[0].flash, 0.);
        let off = engine.tick(frame.received, &settings, None, &capture("off", 3), start);
        assert!(off.lights.iter().all(|light| light.brightness == 0.));
        settings.lighting.brightness = 0.;
        let zero = engine.tick(
            frame.received,
            &settings,
            Some(process(&frame, &settings)),
            &capture("streaming", 2),
            start,
        );
        assert!(zero.lights.iter().all(|light| light.brightness == 0.));
    }
}
