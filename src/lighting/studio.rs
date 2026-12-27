//! Music features and layers share one monotonic clock across all emitters.
use super::*;
use crate::{config::studio::*, music::Features};
use std::{collections::VecDeque, f32::consts::TAU};

#[derive(Default, Clone, Serialize)]
pub(super) struct Meter {
    bands: [f32; 32],
    energy: f32,
    bpm: Option<u16>,
    beats: Vec<f32>,
    preset: Option<&'static str>,
    palette: Option<&'static str>,
    analyzing: bool,
    style: Option<MusicEffect>,
    reason: Option<&'static str>,
    #[serde(rename = "hasTitle")]
    has_title: bool,
}

#[derive(Clone, Copy, PartialEq, Default)]
struct Look {
    effect: MusicEffect,
    colors: [Rgb; 2],
}

#[derive(Default)]
pub(super) struct Player {
    meter: Meter,
    choice: Option<crate::music::Choice>,
    automatic: Vec<Layer>,
    time: f32,
    bass: f32,
    orbit: f32,
    flow: f32,
    motion: field::Motion,
    look: Look,
    track: Option<u64>,
    previous_style: Option<MusicEffect>,
    previous_palette: Option<&'static str>,
    outgoing: Option<Look>,
    fade: f32,
    peak_hold: [f32; 32],
    baseline: f32,
    last_sample: Option<Instant>,
    last_peak: Option<Instant>,
    history: VecDeque<(Instant, [f32; 32])>,
    peaks: [f32; 32],
    topology: HashMap<String, Vec<usize>>,
    surfaces: HashMap<String, Vec<(f32, Option<f32>)>>,
    revision: Option<u64>,
}

fn unit(v: f32) -> f32 {
    v.clamp(0., 1.)
}
fn band(x: f32) -> usize {
    (unit(x) * 31.).round() as usize
}
fn hash(x: f32) -> f32 {
    (x.mul_add(12.9898, 78.233).sin() * 43758.547).fract().abs()
}
fn ramp(x: f32) -> f32 {
    0.5 + 0.5 * (TAU * x).sin()
}

// Keep the classifier's choice when allowed. Rotate within a restricted set
// when the suggestion is unavailable or repeats the previous track.
fn favorite<T: Copy + PartialEq>(
    suggestion: T,
    previous: Option<T>,
    allowed: impl Iterator<Item = T> + Clone,
    sequence: u64,
) -> T {
    if Some(suggestion) != previous && allowed.clone().any(|v| v == suggestion) {
        return suggestion;
    }
    let choices = allowed.clone().filter(|v| Some(*v) != previous);
    let count = choices.clone().count();
    let mut choices = choices;
    let mut allowed = allowed;
    choices
        .nth(sequence as usize % count.max(1))
        .or_else(|| allowed.next())
        .unwrap_or(suggestion)
}

impl Player {
    pub fn advance(&mut self, now: Instant, dt: f32, audio: Features, settings: &Settings) {
        let mode = settings.studio.per_track;
        let choice = audio.choice.filter(|_| {
            mode != PerTrack::Off && settings.input.effect == crate::config::MusicEffect::Studio
        });
        if self.choice != choice || self.revision != Some(settings.revision) {
            self.choice = choice;
            self.automatic = choice
                .map(|c| super::scenes::resolve(&settings.studio, c))
                .unwrap_or_default();
        }
        if self.revision != Some(settings.revision) {
            self.topology.clear();
            self.surfaces.clear();
            for light in &settings.room.lights {
                if let Some(p) = light.strip.as_ref().and_then(|s| s.panels.as_ref()) {
                    self.topology.insert(light.id.clone(), p.hops());
                    self.surfaces.insert(light.id.clone(), panel_surface(p));
                }
            }
            self.revision = Some(settings.revision);
        }
        let m = &mut self.meter;
        if let Some(live) = audio.live
            && self.track != Some(live.sequence)
        {
            self.track = Some(live.sequence);
            self.previous_style = m.style;
            self.previous_palette = m.palette;
        }
        m.preset = choice
            .filter(|_| mode != PerTrack::Palette)
            .map(|c| c.preset);
        m.palette = choice
            .filter(|_| mode != PerTrack::Preset)
            .map(|c| c.palette);
        m.analyzing = audio.analyzing;
        m.has_title = audio.has_title;
        let mode = settings.lighting.music_per_track;
        let mut effect = settings.input.effect;
        let mut colors = settings.lighting.music_colors;
        m.style = None;
        m.reason = None;
        let room = effect.is_room();
        if room && mode != PerTrack::Off {
            m.analyzing = audio.listening;
            if let Some(live) = audio.live {
                m.reason = Some(live.reason);
                if mode != PerTrack::Palette {
                    effect = if live.style == MusicEffect::Echo && !settings.lighting.flashes {
                        MusicEffect::Flow
                    } else {
                        live.style
                    };
                    effect = favorite(
                        effect,
                        self.previous_style,
                        settings
                            .lighting
                            .favorite_styles
                            .iter()
                            .copied()
                            .filter(|e| *e != MusicEffect::Echo || settings.lighting.flashes),
                        live.sequence,
                    );
                    if !settings.lighting.flashes
                        && settings.lighting.favorite_styles == [MusicEffect::Echo]
                    {
                        effect = MusicEffect::Flow;
                    }
                    m.style = Some(effect);
                }
                if mode != PerTrack::Preset {
                    let palette = favorite(
                        live.palette,
                        self.previous_palette,
                        CATALOG
                            .iter()
                            .filter(|r| settings.lighting.favorite_palettes.contains(&r.scheme))
                            .map(|r| r.scheme.as_str()),
                        live.sequence,
                    );
                    colors = super::scenes::colors(palette).unwrap_or(colors);
                    m.palette = Some(palette);
                }
            }
        }
        let next = Look {
            effect,
            colors: colors.map(|rgb| oklab(rgb.map(|v| srgb_to_linear(v as f32 / 255.)))),
        };
        if next != self.look {
            self.outgoing =
                (room && mode != PerTrack::Off && self.look.effect.is_room()).then_some(self.look);
            self.look = next;
            self.fade = 0.;
        } else if self.outgoing.is_some() {
            self.fade = (self.fade + dt / 2.).min(1.);
            if self.fade >= 1. {
                self.outgoing = None;
            }
        }
        self.time += dt;
        for age in &mut m.beats {
            *age += dt
        }
        m.beats.retain(|age| *age <= 12.);
        m.bands = audio.bands.unwrap_or([audio.level.unwrap_or_default(); 32]);
        m.energy = audio
            .level
            .unwrap_or_else(|| m.bands.iter().copied().fold(0., f32::max));
        for (i, value) in m.bands.iter().enumerate() {
            if *value >= self.peaks[i] {
                self.peaks[i] = *value;
                self.peak_hold[i] = 0.22;
            } else {
                self.peak_hold[i] = (self.peak_hold[i] - dt).max(0.);
                if self.peak_hold[i] == 0. {
                    self.peaks[i] = value.max(self.peaks[i] - dt * 0.45);
                }
            }
        }
        let bass = m.bands[..8].iter().sum::<f32>() / 8.;
        let onset = audio.sampled != self.last_sample
            && bass > self.baseline * 1.12 + 0.025
            && bass > self.bass + 0.015;
        self.last_sample = audio.sampled;
        self.baseline += (bass - self.baseline) * alpha(dt, 0.35);
        self.bass = bass;
        let explicit = audio
            .beat
            .filter(|t| now.saturating_duration_since(*t) < FLASH_MAX_AGE);
        let hit = explicit.or_else(|| onset.then_some(now)).or_else(|| {
            audio
                .pulse
                .filter(|(t, v)| *v > 0.6 && now.saturating_duration_since(*t) < FLASH_MAX_AGE)
                .map(|p| p.0)
        });
        if let Some(at) = hit
            && self
                .last_peak
                .is_none_or(|last| at.saturating_duration_since(last) >= Duration::from_millis(240))
        {
            m.beats
                .insert(0, seconds(now.saturating_duration_since(at)));
            m.beats.truncate(32);
            self.last_peak = Some(at);
        }
        m.bpm = None;
        if m.beats.len() >= 4 && m.beats[0] < 2. {
            let mut intervals: Vec<_> = m.beats.windows(2).take(7).map(|p| p[1] - p[0]).collect();
            intervals.sort_by(f32::total_cmp);
            let median = intervals[intervals.len() / 2];
            if (0.25..=1.5).contains(&median)
                && intervals
                    .iter()
                    .filter(|v| (**v - median).abs() < 0.12 * median)
                    .count()
                    >= 3
            {
                m.bpm = Some((60. / median).round() as u16);
            }
        }
        self.orbit += dt * m.bpm.unwrap_or(100) as f32 / 480.;
        self.flow += dt * (0.2 + m.energy);
        self.motion.advance(
            dt,
            m.energy,
            &m.bands,
            m.bpm,
            settings.lighting.dynamics as f32,
        );
        if self
            .history
            .front()
            .is_none_or(|(t, _)| now.saturating_duration_since(*t) >= Duration::from_millis(50))
        {
            self.history.push_front((now, m.bands));
            self.history.truncate(96);
        }
    }

    fn spectrum(
        &self,
        layout: crate::config::SpectrumLayout,
        u: f32,
        v: Option<f32>,
    ) -> (f32, f32) {
        use crate::config::SpectrumLayout::*;
        let relief = |x, y| self.motion.relief(x, y, &self.peaks);
        match layout {
            Bars => relief(u, v),
            Mirror => relief((2. * u - 1.).abs(), v),
            Radial => {
                let x = 2. * u - 1.;
                if let Some(y) = v {
                    let y = 2. * y - 1.;
                    let angle = y.atan2(x) / TAU + 0.5;
                    relief(angle, Some(x.hypot(y) * std::f32::consts::FRAC_1_SQRT_2))
                } else {
                    let distance = x.abs();
                    relief(distance, Some(distance))
                }
            }
            Waterfall => {
                // On a line the strip length is time. A surface keeps its frequency axis.
                let row = v.unwrap_or(u) * 40.;
                let value = |i| {
                    self.history.get(i).map_or(0., |(_, bins)| {
                        if v.is_some() {
                            bins[band(u)]
                        } else {
                            bins.iter().sum::<f32>() / 32.
                        }
                    })
                };
                let i = row as usize;
                let height = value(i) * (1. - row.fract()) + value(i + 1) * row.fract();
                (height, 0.42 * height)
            }
        }
    }

    pub(super) fn room_target(
        &self,
        settings: &Settings,
        group: &PointLight,
        point: &PointLight,
        index: usize,
    ) -> (Rgb, f32) {
        let sample = |look: Look| {
            let relief = if look.effect == MusicEffect::Relief {
                let c = Coordinates::new(settings, group, point, index, None);
                let surface = match c.kind {
                    Target::Matrices => Some((c.u, Some(c.v))),
                    Target::Strips => Some((c.u, None)),
                    Target::Panels => self
                        .surfaces
                        .get(&group.id)
                        .and_then(|points| points.get(index))
                        .copied()
                        .or(Some((c.u, None))),
                    _ => None,
                };
                surface.map(|(u, v)| self.spectrum(settings.lighting.spectrum_layout, u, v))
            } else {
                None
            };
            field::music(
                settings,
                point,
                look.effect,
                look.colors,
                &self.motion,
                &self.meter.beats,
                relief,
            )
        };
        let (color, level) = sample(self.look);
        let Some(old) = self.outgoing else {
            return (color, level);
        };
        let (from, base) = sample(old);
        let t = self.fade * self.fade * (3. - 2. * self.fade);
        (
            std::array::from_fn(|i| from[i] + (color[i] - from[i]) * t),
            base + (level - base) * t,
        )
    }

    pub(super) fn effect(&self) -> MusicEffect {
        self.look.effect
    }

    pub fn meter(&self) -> Option<Meter> {
        self.last_sample.map(|_| self.meter.clone())
    }

    pub fn target(
        &self,
        settings: &Settings,
        group: &PointLight,
        point: &PointLight,
        index: usize,
    ) -> (Rgb, f32) {
        let coord = Coordinates::new(settings, group, point, index, self.topology.get(&group.id));
        let mut rgb = [0f32; 3];
        let flashes = settings.lighting.flashes && point.overrides.flashes.unwrap_or(true);
        let layers = if self.choice.is_some() {
            &self.automatic
        } else {
            &settings.studio.layers
        };
        for layer in layers {
            if !layer.enabled || !coord.matches(layer, &group.id) {
                continue;
            }
            let (amount, hue) = self.sample(layer, &coord, settings, flashes);
            let opacity = unit(amount * layer.sensitivity) * layer.intensity;
            for (i, out) in rgb.iter_mut().enumerate() {
                let [a, b] = layer.palette.map(|c| srgb_to_linear(c[i] as f32 / 255.));
                let source = (a + (b - a) * unit(hue)) * opacity;
                *out = match layer.blend {
                    Blend::Add => unit(*out + source),
                    Blend::Screen => 1. - (1. - *out) * (1. - source),
                    Blend::Max => out.max(source),
                    Blend::Normal => *out * (1. - opacity) + source,
                }
            }
        }
        let o = &point.overrides;
        let l = &settings.lighting;
        let gains = o.rgb_gains.unwrap_or([1.; 3]);
        let peak = rgb.into_iter().fold(0., f32::max);
        let mut lab = oklab(std::array::from_fn(|i| {
            unit(rgb[i] * gains[i] as f32 / peak.max(0.001))
        }));
        let sat = o.saturation.unwrap_or(l.saturation) as f32;
        lab[1] *= sat;
        lab[2] *= sat;
        let gain = l.brightness as f32 * o.gain.unwrap_or(1.) as f32;
        (lab, unit(peak * gain))
    }

    fn sample(&self, l: &Layer, c: &Coordinates, settings: &Settings, flashes: bool) -> (f32, f32) {
        use Effect::*;
        let m = &self.meter;
        let t = self.time * l.speed;
        let u = c.u;
        let v = c.v;
        let r = (u - 0.5).hypot(v - 0.5) * 2.;
        let angle = (v - 0.5).atan2(u - 0.5) / TAU + 0.5;
        let bin = band(u);
        let local = m.bands[bin];
        let high = m.bands[21..].iter().sum::<f32>() / 11.;
        let energy = m.energy;
        let wave = |delay: f32| {
            if !flashes {
                return 0.;
            }
            m.beats
                .iter()
                .find(|age| **age >= delay)
                .map_or(0., |age| (-(age - delay) / l.decay).exp())
        };
        let [x, y, z] = c.normal;
        let phase = t * 0.12 + x * 0.6 + z * 0.35;
        let trail = |d: f32| (-d.abs() / (0.025 + l.decay * 0.09)).exp();
        let bar = |height: f32| unit((height * l.sensitivity - v) * 12. + 0.5) / l.sensitivity;
        match l.effect {
            Background => (0.35 + 0.65 * energy, ramp(phase * 0.45)),
            Pulse => (wave(0.), energy),
            Shockwave => {
                let speakers = &settings.studio.speakers;
                let travel = |source: [f64; 3]| {
                    let [a, b, d] = std::array::from_fn(|i| c.world[i] - source[i] as f32);
                    wave(a.hypot(b).hypot(d) / (3. * l.speed))
                };
                let power = if speakers.is_empty() {
                    travel(settings.room.tv.center)
                } else {
                    speakers
                        .iter()
                        .map(|s| travel(s.position))
                        .fold(0., f32::max)
                };
                (power, power)
            }
            Orbit => {
                let azimuth = (z - 0.5).atan2(x - 0.5) / TAU;
                let cycle = self.orbit * l.speed;
                (
                    energy * ramp(azimuth - cycle).powf(1. / l.decay),
                    ramp(azimuth - cycle + 0.2),
                )
            }
            FrequencySpace => (m.bands[band(y)], y),
            MusicRain => {
                let seed = hash((x * 32.).floor() + 37. * (z * 32.).floor());
                let drop = (t * 0.7 + seed).fract();
                let floor = wave(x.hypot(z) / l.speed) * unit(1. - y * 6.);
                (high * trail(1. - y - drop) + floor, drop)
            }
            DirectionalSweep => {
                let (sin, cos) = l.direction.to_radians().sin_cos();
                let d = ((x - 0.5) * cos + (z - 0.5) * sin) * 0.7 + 0.5;
                (wave(d / l.speed), d)
            }
            BassRunner => (wave(u / l.speed), u),
            CenterPulse => (wave((u - 0.5).abs() / l.speed), local),
            Spectrum | FrequencyMap => (local, u),
            Particles => {
                let mut spark = 0f32;
                for i in 1..=8 {
                    let seed = hash(i as f32);
                    let p = (t * (seed + 0.25) + seed).fract();
                    spark = spark.max(trail(u - p) * m.bands[23 + i]);
                }
                (spark * 1.8, ramp(u + t * 0.2))
            }
            Liquid => {
                let t = self.flow * l.speed;
                let flow = ramp(u * 1.6 + t * 0.18 + self.bass + 0.24 * ramp(u + t * 0.4));
                (0.2 + flow * energy, flow)
            }
            DualVu => {
                let i = if u < 0.5 { 3 } else { 20 };
                let d = (u - 0.5).abs() * 2.;
                (
                    unit((m.bands[i] - d) * 18. + 0.5).max(trail(d - self.peaks[i]) * 0.8),
                    d,
                )
            }
            Equalizer => (
                bar(local).max(trail(v - self.peaks[bin] * l.sensitivity) * 0.6),
                v,
            ),
            Ripple => (wave(r * 0.55 / l.speed), ramp(r - t)),
            Plasma => {
                let f = ramp(u + t * 0.15 + energy)
                    + ramp(v * 1.3 - t * 0.22)
                    + ramp(r * 1.2 + self.bass);
                (f / 3., ramp(f * 0.5))
            }
            Galaxy => {
                let t = self.flow * l.speed;
                let arm = ramp(angle * 3. + r - t * 0.32 - energy).powi(5);
                (
                    arm * (0.2 + local)
                        + high * hash((r * 20.).floor() + (angle * 30. - t).floor()).powi(6),
                    r,
                )
            }
            Waterfall => {
                let row = ((1. - v) * (48. / l.speed).min(95.)).round() as usize;
                let value = self.history.get(row).map_or(0., |(_, bins)| bins[bin]);
                (value, value)
            }
            Fire => {
                let heat = unit(
                    self.bass * 1.3 + 0.28 * ramp(u * 3. - v + t * 1.7) + 0.15 * ramp(t + u) - v,
                );
                (heat, heat)
            }
            RadialSpectrum => (
                unit((m.bands[band(angle)] * l.sensitivity - r) * 10. + 0.5) / l.sensitivity,
                angle,
            ),
            Propagation => (wave(c.hops * 0.14 / l.speed), u),
            Lightning => (
                wave(c.hops * 0.055 / l.speed).powi(3)
                    * (0.4 + hash(u * 71. + v + (t * 8.).floor())),
                high,
            ),
            Bloom => (
                wave(c.hops * 0.23 / l.speed).sqrt(),
                ramp(c.hops * 0.1 + t * 0.2),
            ),
            Chase => {
                let cursor = (t * 0.35).fract();
                let power = if c.kind == Target::Panels && !l.route.is_empty() {
                    l.route
                        .iter()
                        .enumerate()
                        .filter(|(_, tile)| **tile == c.index)
                        .map(|(step, _)| trail(step as f32 / l.route.len() as f32 - cursor))
                        .fold(0., f32::max)
                } else {
                    trail(c.order - cursor)
                };
                (power * (0.25 + energy), c.order)
            }
        }
    }
}

// Keep tile order for addressing but sample in the physical plane of the assembly.
fn panel_surface(p: &crate::config::panels::Panels) -> Vec<(f32, Option<f32>)> {
    let bounds = |axis: fn(&crate::config::panels::Tile) -> f64| {
        p.tiles
            .iter()
            .map(axis)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                (lo.min(v), hi.max(v))
            })
    };
    let (left, right) = bounds(|t| t.x);
    let (bottom, top) = bounds(|t| t.y);
    p.tiles
        .iter()
        .map(|tile| {
            let x = ((tile.x - left + 0.5) / (right - left + 1.)) as f32;
            let y = ((tile.y - bottom + 0.5) / (top - bottom + 1.)) as f32;
            if right - left < 1e-6 {
                (y, None)
            } else if top - bottom < 1e-6 {
                (x, None)
            } else {
                (x, Some(y))
            }
        })
        .collect()
}

struct Coordinates {
    world: [f32; 3],
    normal: [f32; 3],
    u: f32,
    v: f32,
    index: usize,
    order: f32,
    hops: f32,
    kind: Target,
}
impl Coordinates {
    fn new(
        settings: &Settings,
        group: &PointLight,
        point: &PointLight,
        index: usize,
        hops: Option<&Vec<usize>>,
    ) -> Self {
        let room = &settings.room;
        let world = std::array::from_fn(|i| (point.position[i] + room.tv.center[i]) as f32);
        let normal = std::array::from_fn(|i| world[i] / room.size[i] as f32);
        let mut c = Self {
            world,
            normal,
            u: normal[0],
            v: normal[1],
            index,
            order: normal[0],
            hops: 0.,
            kind: Target::Points,
        };
        if let Some(strip) = &group.strip {
            c.order = index as f32 / strip.count.saturating_sub(1).max(1) as f32;
            let (x, y, _) = strip.local_position(index);
            if let Some(matrix) = strip.matrix {
                c.kind = Target::Matrices;
                c.u = 0.5 + x as f32 / matrix.columns as f32;
                c.v = 0.5 + y as f32 / matrix.rows as f32;
            } else if strip.panels.is_some() {
                c.kind = Target::Panels;
                c.hops = hops.map_or(0., |v| v[index] as f32);
                c.u = c.order;
                c.v = 0.5 + (y as f32).atan() * 0.3;
            } else {
                c.kind = Target::Strips;
                c.u = c.order;
            }
        }
        c
    }
    fn matches(&self, l: &Layer, id: &str) -> bool {
        l.target == Target::All
            || l.target == self.kind
            || (l.target == Target::Selection && l.ids.iter().any(|s| s == id))
    }
}

// A request-local fixture cannot publish to the output adapters or change power.
pub(crate) fn preview(settings: &Settings, time: f32) -> Output {
    let now = Instant::now();
    let bands = |t: f32| {
        std::array::from_fn(|i| {
            let x = i as f32 / 32.;
            unit(
                0.15 + 0.45 * ramp(2. * x + t * 0.42)
                    + 0.4 * (-t.rem_euclid(0.5) * 7.).exp()
                    + 0.12 * ramp(x * 12. - t * 3.),
            )
        })
    };
    let dt = Duration::from_millis(100);
    let mut player = Player {
        time: time - 0.1,
        orbit: (time - 0.1) * 0.25,
        flow: time - 0.1,
        ..Default::default()
    };
    player.meter.beats = (0..20)
        .map(|i| time.rem_euclid(0.5) + i as f32 * 0.5 - 0.1)
        .collect();
    for i in 1..96 {
        let age = i as f32 * 0.05;
        player
            .history
            .push_back((now - Duration::from_millis(i * 51), bands(time - age)));
    }
    let mut engine = Engine {
        player: Some(player),
        last_tick: Some(now - dt),
        audio: Some(Features {
            sampled: Some(now),
            bands: Some(bands(time)),
            ..Default::default()
        }),
        ..Default::default()
    };
    engine.player.as_mut().unwrap().last_peak = Some(now);
    engine.tick(now, settings, None, &CaptureStatus::new("waiting", 0), now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn scene() -> Settings {
        Settings::default().apply(json!({
            "input":{"effect":"studio"},
            "studio":{"speakers":[{"name":"Left","position":[1.25,1.3,0.15]}],
            "layers":[{"effect":"shockwave","enabled":true,"target":"all","ids":[],"blend":"screen",
             "palette":[[255,0,0],[0,255,255]],"intensity":1,"sensitivity":1,"speed":1,"decay":0.1,"direction":0}]}
        })).unwrap()
    }

    #[test]
    fn wave_travels_from_each_speaker_and_can_be_suppressed() {
        let mut settings = scene();
        settings.lighting.brightness = 1.;
        let mut player = Player::default();
        let level = |p: &Player, s: &Settings, i: usize| {
            let lamp = &s.room.lights[i];
            p.target(s, lamp, lamp, 0).1
        };
        player.meter.beats = vec![0.];
        assert!(level(&player, &settings, 0) > 0.99);
        assert_eq!(level(&player, &settings, 1), 0.);
        player.meter.beats[0] = 2.5 / 3.;
        assert!(level(&player, &settings, 0) < 0.001);
        assert!(level(&player, &settings, 1) > 0.99);
        settings.studio.speakers.push(Speaker {
            name: "Right".into(),
            position: [3.75, 1.3, 0.15],
        });
        player.meter.beats[0] = 0.;
        assert!(level(&player, &settings, 1) > 0.99);
        settings.lighting.flashes = false;
        assert_eq!(level(&player, &settings, 1), 0.);
    }

    #[test]
    fn bass_onset_estimates_tempo_and_expires() {
        let settings = scene();
        let mut player = Player::default();
        let start = Instant::now();
        for i in 0..40 {
            let at = start + Duration::from_millis(i * 50);
            let audio = Features {
                sampled: Some(at),
                bands: Some([if i % 10 == 0 { 1. } else { 0. }; 32]),
                ..Default::default()
            };
            player.advance(at, 0.05, audio, &settings);
        }
        assert_eq!(player.meter.bpm, Some(120));
        assert_eq!(player.meter.beats.len(), 4);
        player.advance(
            start + Duration::from_secs(16),
            14.,
            Features::default(),
            &settings,
        );
        assert!(player.meter.beats.is_empty());
        assert_eq!(player.meter.bpm, None);
    }

    #[test]
    fn studio_persists_and_rejects_invalid_positions_and_speeds() {
        let s = scene();
        assert!(
            s.apply(json!({"studio":{"speakers":[{"name":"Outside","position":[0,3,0]}]}}))
                .is_err()
        );
        let mut layers = json!(s.studio.layers);
        layers[0]["speed"] = json!(0);
        assert!(s.apply(json!({"studio":{"layers":layers}})).is_err());
        assert_eq!(s.studio.per_track, PerTrack::Off);
        let s = s.apply(json!({"studio":{"perTrack":"both"}})).unwrap();
        let saved = serde_json::to_string(&s).unwrap();
        let restored: Settings = serde_json::from_str(&saved).unwrap();
        assert_eq!(restored.studio.per_track, PerTrack::Both);
        assert_eq!(restored.studio.layers[0].effect, Effect::Shockwave);
        assert_eq!(restored.studio.speakers[0].name, "Left");
        let sample = preview(&restored, 1.);
        assert_eq!(sample.music.unwrap().bpm, Some(120));
        assert!(sample.lights[0].brightness > 0.);
    }

    #[test]
    fn panel_wave_uses_shortest_path_across_shared_edges() {
        use crate::config::panels::{Panels, Tile};
        let panels = Panels {
            tilt: 0.,
            tiles: [[0., 0.], [1., 0.], [1., 1.], [0., 1.], [-1., 1.]]
                .map(|[x, y]| Tile {
                    x,
                    y,
                    angle: 0.,
                    sides: 4,
                })
                .to_vec(),
        };
        assert!(panels.valid(5));
        assert_eq!(panels.hops(), [0, 1, 2, 1, 2]);
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;

    #[test]
    fn favorites_rotate_once_and_do_not_override_manual_settings() {
        let mut settings = Settings::default();
        settings.input.effect = MusicEffect::Halo;
        settings.lighting.music_per_track = PerTrack::Both;
        settings.lighting.favorite_styles = vec![MusicEffect::Aurora, MusicEffect::Flow];
        settings.lighting.favorite_palettes = vec!["Glacier".into(), "Ocean".into()];
        let now = Instant::now();
        let mut player = Player::default();
        let mut sample = |sequence, settings: &Settings| {
            player.advance(
                now,
                0.05,
                Features {
                    live: Some(crate::music::LiveChoice {
                        style: MusicEffect::Stage,
                        palette: "Ember",
                        reason: "Fixture",
                        sequence,
                    }),
                    ..Default::default()
                },
                settings,
            );
            (player.effect(), player.meter.palette)
        };
        let first = sample(0, &settings);
        assert!(settings.lighting.favorite_styles.contains(&first.0));
        assert!(
            settings
                .lighting
                .favorite_palettes
                .iter()
                .any(|name| name == first.1.unwrap())
        );
        assert_eq!(first, sample(0, &settings));
        let second = sample(1, &settings);
        assert_ne!(first.0, second.0);
        assert_ne!(first.1, second.1);
        settings.lighting.favorite_styles = vec![MusicEffect::Echo];
        settings.lighting.flashes = false;
        assert_eq!(sample(2, &settings).0, MusicEffect::Flow);
        settings.lighting.music_per_track = PerTrack::Off;
        assert_eq!(sample(2, &settings), (MusicEffect::Halo, None));
    }

    #[test]
    fn layouts_follow_tile_geometry_and_spectrum_history() {
        use crate::config::{
            SpectrumLayout::*,
            panels::{Panels, Tile},
        };
        let mut panels = Panels {
            tilt: 0.,
            tiles: [(1., 1.), (0., 0.), (1., 0.), (0., 1.)]
                .map(|(x, y)| Tile {
                    x,
                    y,
                    angle: 0.,
                    sides: 4,
                })
                .to_vec(),
        };
        let mut original = panel_surface(&panels);
        assert_eq!(original[0], (0.75, Some(0.75)));
        panels.tiles.reverse();
        original.reverse();
        assert_eq!(panel_surface(&panels), original);
        let mut player = Player::default();
        let now = Instant::now();
        let mut bands = [0.; 32];
        bands[..16].fill(0.85);
        for i in 0..50 {
            player.advance(
                now + Duration::from_millis(i * 50),
                0.05,
                Features {
                    bands: Some(bands),
                    ..Default::default()
                },
                &Settings::default(),
            );
        }
        let sample = |layout, u, v| player.spectrum(layout, u, Some(v));
        assert_ne!(sample(Bars, 0.25, 0.25), sample(Bars, 0.75, 0.25));
        assert_eq!(sample(Mirror, 0.25, 0.25), sample(Mirror, 0.75, 0.25));
        assert_ne!(sample(Radial, 0.5, 0.25), sample(Radial, 0.5, 0.75));
        assert!(sample(Waterfall, 0.25, 0.5).1 > 0.3);
        player.advance(
            now + Duration::from_millis(2500),
            0.05,
            Features::default(),
            &Settings::default(),
        );
        assert_eq!(player.spectrum(Waterfall, 0.25, Some(0.)).1, 0.);
        assert!(player.spectrum(Waterfall, 0.25, Some(0.5)).1 > 0.3);
        assert!(player.spectrum(Waterfall, 0.5, None).1 > 0.);
    }

    #[test]
    fn automatic_look_crossfades_and_preserves_manual_choices() {
        let mut settings = Settings::default();
        settings.input.effect = MusicEffect::Halo;
        settings.lighting.flashes = true;
        let now = Instant::now();
        let mut player = Player::default();
        let mut audio = Features {
            sampled: Some(now),
            level: Some(0.5),
            ..Default::default()
        };
        player.advance(now, 0.05, audio, &settings);
        let manual = player.look;
        audio.live = Some(crate::music::LiveChoice {
            sequence: 0,
            style: MusicEffect::Echo,
            palette: "Ember",
            reason: "Steady bass",
        });
        settings.lighting.music_per_track = PerTrack::Both;
        player.advance(now, 0.05, audio, &settings);
        assert!(player.outgoing == Some(manual));
        assert_eq!(player.fade, 0.);
        assert_eq!(player.look.effect, MusicEffect::Echo);
        assert_ne!(player.look.colors, manual.colors);
        for _ in 0..41 {
            player.advance(now, 0.05, audio, &settings);
        }
        assert!(player.outgoing.is_none());
        settings.lighting.music_per_track = PerTrack::Palette;
        player.advance(now, 0.05, audio, &settings);
        assert_eq!(player.look.effect, manual.effect);
        assert_ne!(player.look.colors, manual.colors);
        settings.lighting.music_per_track = PerTrack::Preset;
        settings.lighting.flashes = false;
        player.advance(now, 0.05, audio, &settings);
        assert_eq!(player.look.effect, MusicEffect::Flow);
        assert_eq!(player.look.colors, manual.colors);
        settings.lighting.music_per_track = PerTrack::Off;
        player.advance(now, 0.05, audio, &settings);
        assert!(player.look == manual && player.outgoing.is_none());
    }
}
