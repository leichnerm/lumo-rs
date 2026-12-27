//! Sample a shared pattern in TV-relative meters, independent of fixture wiring.
use super::*;

pub(super) fn flow(position: [f64; 3], phase: f32) -> f32 {
    let [x, y, z] = position.map(|v| v as f32);
    0.5 + 0.5 * (1.25 * x + 0.7 * z - phase + 0.8 * (1.4 * y + phase).sin()).sin()
}

// A single spatial field continues across fixture boundaries.
pub(super) fn curtain(position: [f64; 3], t: f32, bend: f32, detail: f32) -> f32 {
    let [x, y, z] = position.map(|v| v as f32);
    let angle = 1.6 * x + 0.85 * z + t + (0.7 + bend) * (y - t).sin();
    0.5 + 0.5 * (angle + 0.3 * detail * (3. * angle + t).sin()).cos()
}

fn wave(settings: &Settings, point: &PointLight, beats: &[f32]) -> f32 {
    let tv = settings.room.tv.center;
    let from = |origin: [f64; 3]| {
        let [x, y, z] = std::array::from_fn(|i| (point.position[i] + tv[i] - origin[i]) as f32);
        let delay = x.hypot(y).hypot(z) / 3.;
        beats
            .iter()
            .copied()
            .filter(|age| *age >= delay && *age < delay + 2.5)
            .map(|age| {
                let t = age - delay;
                // Smooth front, longer tail. Crossings share one peak.
                let u = (t / 0.09).min(1.);
                u * u * (3. - 2. * u) * (-(t - 0.09).max(0.) / 0.32).exp()
            })
            .fold(0., f32::max)
    };
    if settings.studio.speakers.is_empty() {
        from(tv)
    } else {
        settings
            .studio
            .speakers
            .iter()
            .map(|s| from(s.position))
            .fold(0., f32::max)
    }
}

#[derive(Default)]
pub(super) struct Motion {
    phase: f32,
    energy: f32,
    phrase: f32,
    curtain: f32,
    bass: f32,
    highs: f32,
    bands: [f32; 32],
    stage: f32,
}

impl Motion {
    pub(super) fn advance(
        &mut self,
        dt: f32,
        energy: f32,
        bands: &[f32; 32],
        bpm: Option<u16>,
        dynamics: f32,
    ) {
        use std::f32::consts::TAU;
        self.energy += alpha(dt, 0.35) * (energy - self.energy);
        // Contrast with a slower envelope opens up movement during a buildup.
        self.phrase += alpha(dt, 7.) * (self.energy - self.phrase);
        let step = dt.min(0.1);
        self.phase = (self.phase + step * (0.25 + self.energy) * dynamics * 2.).rem_euclid(TAU);
        let rise = alpha(dt, 0.09);
        let fall = alpha(dt, 0.32);
        for (out, &v) in self.bands.iter_mut().zip(bands) {
            *out += (v - *out) * if v > *out { rise } else { fall };
        }
        self.bass = self.bands[..8].iter().sum::<f32>() / 8.;
        self.highs = self.bands[24..].iter().sum::<f32>() / 8.;
        let mids = self.bands[8..24].iter().sum::<f32>() / 16.;
        self.curtain = (self.curtain + step * dynamics * (0.4 + mids)).rem_euclid(TAU);
        // Keep phase continuous through tempo changes and missing beats.
        self.stage = (self.stage + step * bpm.unwrap_or(72) as f32 / 60.).rem_euclid(48.);
    }

    pub(super) fn relief(&self, u: f32, v: Option<f32>, peaks: &[f32; 32]) -> (f32, f32) {
        let bin = u.clamp(0., 1.) * 31.;
        let i = bin as usize;
        let sample =
            |values: &[f32; 32]| values[i] + (values[(i + 1).min(31)] - values[i]) * bin.fract();
        let height = sample(&self.bands);
        let peak = sample(peaks);
        if let Some(y) = v {
            let fill = (0.5 + (height - y) * 6.).clamp(0., 1.) * (height * 8.).min(1.);
            let tip = (1. - (peak - y).abs() * 10.).max(0.) * (peak * 8.).min(1.);
            (y + 0.3 * tip, 0.42 * fill.max(tip))
        } else {
            (0.55 * u + 0.45 * height, 0.32 * height + 0.1 * peak)
        }
    }

    fn sweep(&self, x: f32, z: f32) -> f32 {
        let t = self.stage * std::f32::consts::TAU / 8.;
        let section = (self.stage / 16.) as usize;
        let pattern = |n| match n {
            0 => (2. * x - 1.) * t.sin(),
            1 => (t - 4. * (x - 0.5).abs()).sin(),
            _ => (t - 3. * z).sin(),
        };
        let mix = ((self.stage % 16. - 12.) / 4.).max(0.);
        0.5 + 0.5 * (pattern(section) * (1. - mix) + pattern((section + 1) % 3) * mix)
    }
}

pub(super) fn music(
    settings: &Settings,
    point: &PointLight,
    effect: MusicEffect,
    colors: [Rgb; 2],
    motion: &Motion,
    beats: &[f32],
    relief: Option<(f32, f32)>,
) -> (Rgb, f32) {
    let energy = motion.energy;
    let phase = motion.phase;
    let l = &settings.lighting;
    let o = &point.overrides;
    let expression = (0.8 + 0.4 * motion.phrase + 0.55 * (energy - motion.phrase)).clamp(0.6, 1.15);
    let amount = (o.dynamics.unwrap_or(l.dynamics) as f32 * expression).min(1.);
    let x = ((point.position[0] + settings.room.tv.center[0]) / settings.room.size[0]) as f32;
    let (hue, detail) = match effect {
        MusicEffect::Relief => relief.map_or((x, 0.), |(h, d)| (x + (h - x) * amount, d)),
        MusicEffect::Aurora => {
            let ribbon = curtain(point.position, motion.curtain, motion.bass, motion.highs);
            (x + (ribbon - x) * amount, 0.42 * ribbon * ribbon * energy)
        }
        MusicEffect::Stage => {
            let z =
                ((point.position[2] + settings.room.tv.center[2]) / settings.room.size[2]) as f32;
            let sweep = motion.sweep(x, z);
            (x + (sweep - x) * amount, 0.44 * sweep * energy)
        }
        MusicEffect::Flow => {
            let f = flow(point.position, phase);
            (x + (f - x) * amount, 0.3 * f * energy)
        }
        MusicEffect::Echo if l.flashes && o.flashes.unwrap_or(true) => {
            let w = wave(settings, point, beats) * expression.min(1.);
            (0.35 * x + 0.65 * w, 0.55 * w)
        }
        _ => (0.15 + 0.65 * x + 0.2 * energy, 0.),
    };
    let mut lab =
        std::array::from_fn(|i| colors[0][i] + (colors[1][i] - colors[0][i]) * hue.clamp(0., 1.));
    if let Some(gains) = o.rgb_gains {
        let rgb = color::display(lab);
        lab = oklab(std::array::from_fn(|i| {
            (srgb_to_linear(rgb[i]) * gains[i] as f32).min(1.)
        }));
    }
    let sat = o.saturation.unwrap_or(l.saturation) as f32;
    lab[1] *= sat;
    lab[2] *= sat;
    let level = (0.12 + 0.44 * energy + amount * detail).max(o.floor.unwrap_or(l.floor) as f32);
    (
        lab,
        (level * l.brightness as f32 * o.gain.unwrap_or(1.) as f32).min(1.),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn spectrum_follows_fixture_geometry() {
        use crate::config::{
            LedMatrix, Strip, StripMode,
            panels::{Panels, Tile},
        };
        let mut settings = Settings::default();
        settings.input.effect = MusicEffect::Relief;
        settings.lighting.dynamics = 1.;
        let mut player = studio::Player::default();
        let mut bands = [0.; 32];
        bands[..16].fill(0.5);
        for _ in 0..30 {
            player.advance(
                Instant::now(),
                0.05,
                crate::music::Features {
                    bands: Some(bands),
                    ..Default::default()
                },
                &settings,
            );
        }
        let mut group = settings.room.lights[0].clone();
        let level = |g: &PointLight, i| player.room_target(&settings, g, g, i).1;
        let background = level(&group, 0);
        let mut strip = Strip {
            count: 4,
            matrix: Some(LedMatrix {
                columns: 2,
                rows: 2,
                serpentine: true,
                tilt: 0.,
            }),
            panels: None,
            spacing_mm: 20.,
            yaw: 0.,
            pitch: 0.,
            mode: StripMode::Addressable,
            tint: [255; 3],
        };
        group.strip = Some(strip.clone());
        // Bottom left is the last LED on a serpentine matrix.
        assert!(level(&group, 3) > level(&group, 0));
        assert_eq!(level(&group, 2), background);
        strip.matrix = None;
        group.strip = Some(strip.clone());
        assert!(level(&group, 0) > level(&group, 3));
        strip.panels = Some(Panels {
            tilt: 0.,
            tiles: (0..4)
                .map(|i| Tile {
                    x: i as f64,
                    y: 0.,
                    angle: 0.,
                    sides: 4,
                })
                .collect(),
        });
        group.strip = Some(strip);
        assert!(level(&group, 0) > level(&group, 3));
    }

    #[test]
    fn stage_crossfades_and_aurora_moves_without_beats() {
        let mut m = Motion::default();
        let mut last = m.sweep(0.2, 0.8);
        for _ in 0..2500 {
            m.advance(0.02, 0.6, &[0.6; 32], None, 0.8);
            let next = m.sweep(0.2, 0.8);
            assert!((next - last).abs() < 0.02);
            last = next;
        }
        assert!(m.curtain > 0.);
        let mut settings = Settings::default();
        settings.input.effect = MusicEffect::Aurora;
        let point = &settings.room.lights[0];
        let sample = |m: &Motion| {
            music(
                &settings,
                point,
                settings.input.effect,
                [[0.; 3], [1.; 3]],
                m,
                &[],
                None,
            )
        };
        let previous = sample(&m);
        m.advance(0.02, 0.6, &[0.6; 32], Some(120), 0.8);
        assert_ne!(sample(&m), previous);
    }

    #[test]
    fn profiles_survive_switching_and_echo_crosses_the_room() {
        let settings = Settings::default()
            .apply(json!({
                "lighting":{"movieStyle":"halo","musicColors":[[25,80,240],[255,120,0]]},
                "input":{"mode":"auto","server":"192.168.1.10","effect":"echo"},
                "studio":{"speakers":[{"name":"Left","position":[1.25,1.3,0.15]}]}
            }))
            .unwrap();
        let left = &settings.room.lights[0];
        let right = &settings.room.lights[1];
        assert!(wave(&settings, left, &[0.09]) > 0.99);
        assert_eq!(wave(&settings, right, &[0.09]), 0.);
        assert!(wave(&settings, right, &[0.09 + 2.5 / 3.]) > 0.99);
        assert!(wave(&settings, left, &[0., 0.3]) > 0.4);
        let flow = settings.apply(json!({"input":{"effect":"flow"}})).unwrap();
        assert_eq!(flow.lighting.movie_style, MovieStyle::Halo);
        assert_eq!(flow.lighting.music_colors, settings.lighting.music_colors);
        assert_eq!(flow.studio.speakers.len(), 1);
    }
}
