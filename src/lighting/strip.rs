use super::{Lamp, LightOutput, PointLight, Rgb, color, srgb_to_linear};
use crate::config::StripMode;
use serde::Serialize;
use std::sync::Arc;

#[derive(Clone, Copy, Serialize)]
pub struct Pixel {
    pub rgb: Rgb,
    pub brightness: f32,
}

#[derive(Default)]
pub(super) struct Group {
    pub texture: Texture,
    pub lamps: Vec<Lamp>,
    // Reuse the aggregate heatmap until a pixel's sampling map changes.
    maps: Vec<Arc<[f32]>>,
    mean: Option<Arc<[f32]>>,
}

impl Group {
    pub fn render(
        &mut self,
        light: &PointLight,
        mut render: impl FnMut(&mut Lamp, &PointLight, usize) -> LightOutput,
    ) -> LightOutput {
        let count = light.strip.as_ref().map_or(1, |s| s.count);
        self.lamps.resize_with(count, Lamp::default);
        let Some(strip) = &light.strip else {
            self.maps.clear();
            self.mean = None;
            let mut out = render(&mut self.lamps[0], light, 0);
            out.id.clone_from(&light.id);
            return out;
        };
        let mut point = light.clone();
        point.strip = None;
        let mut out = LightOutput {
            id: light.id.clone(),
            ..Default::default()
        };
        if strip.mode == StripMode::Addressable {
            out.pixels.reserve_exact(count);
        }
        let mut rgb = [0.; 3];
        let mut sample = [0.; 3];
        let mut changed = self.maps.len() != count;
        self.maps.truncate(count);
        for (index, lamp) in self.lamps.iter_mut().enumerate() {
            point.position = strip.position(light.position, index);
            let led = render(lamp, &point, index);
            if let Some(weights) = led.weights {
                if let Some(old) = self.maps.get_mut(index) {
                    changed |= !Arc::ptr_eq(old, &weights);
                    *old = weights;
                } else {
                    self.maps.push(weights);
                }
            } else {
                self.maps.clear();
            }
            if strip.mode == StripMode::Addressable {
                out.pixels.push(Pixel {
                    rgb: led.rgb,
                    brightness: led.brightness,
                });
            }
            out.brightness += led.brightness;
            out.flash += led.flash;
            out.accent += led.accent;
            for i in 0..3 {
                rgb[i] += srgb_to_linear(led.rgb[i]) * led.brightness;
                if let Some(value) = led.sampled_rgb {
                    sample[i] += srgb_to_linear(value[i]);
                }
            }
        }
        let n = count as f32;
        out.rgb = match strip.mode {
            StripMode::Monochrome => strip.tint.map(|v| f32::from(v) / 255.),
            _ => rgb.map(|v| color::linear_to_srgb((v / out.brightness.max(f32::EPSILON)).min(1.))),
        };
        out.brightness /= n;
        out.flash /= n;
        out.accent /= n;
        if self.lamps[0].sampled_rgb.is_some() && !self.maps.is_empty() {
            out.sampled_rgb = Some(sample.map(|v| color::linear_to_srgb(v / n)));
        }
        if self.maps.is_empty() {
            self.mean = None;
        } else if changed {
            let mut mean = vec![0.; self.maps[0].len()];
            for map in &self.maps {
                for (sum, v) in mean.iter_mut().zip(map.iter()) {
                    *sum += v / n;
                }
            }
            self.mean = Some(mean.into());
        }
        out.weights.clone_from(&self.mean);
        out
    }
}

#[derive(Default, Clone, Copy)]
pub(super) struct Texture {
    phase: f64,
    activity: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Strengths {
    noise: f32,
    shimmer: f32,
    pub waves: f32,
}

impl Strengths {
    pub fn from_overrides(o: &crate::config::LightOverrides) -> Self {
        Self {
            noise: o.noise.unwrap_or(0.3) as f32,
            shimmer: o.shimmer.unwrap_or(0.3) as f32,
            waves: o.waves.unwrap_or(0.3) as f32,
        }
    }

    pub fn enabled(self) -> bool {
        self.noise > 0. || self.shimmer > 0. || self.waves > 0.
    }
}

impl Texture {
    pub fn advance(&mut self, dt: f32, activity: f32, dynamics: f32) {
        let tau = if activity > self.activity { 0.12 } else { 0.65 };
        self.activity += super::alpha(dt, tau) * (activity - self.activity);
        self.phase += f64::from(dt * dynamics * (1.2 + 5. * self.activity));
    }

    // Local coordinates keep waves continuous across reversed rows and tile attachment order.
    pub fn sample(
        self,
        strip: &crate::config::Strip,
        index: usize,
        dynamics: f32,
        levels: Strengths,
    ) -> (f32, f32) {
        let (x, y, _) = strip.local_position(index);
        let (x, y, t) = (x as f32, y as f32, self.phase as f32);
        // A gentle default with extra contrast near the top of each slider.
        let depth = dynamics.sqrt() * (0.52 + 0.48 * self.activity);
        let strength = |level: f32| level * (depth * 2.5 + 2.5 * level * level);
        let mut delta = 0.;
        let mut mix = 0.;
        if levels.waves > 0. {
            let wave = (0.46 * x + 0.32 * y - t + (0.27 * y + 0.6 * t).sin()).sin();
            let scale = strength(levels.waves);
            delta += scale * 0.38 * wave;
            mix = (scale * 0.35 * (1. + wave)).min(1.);
        }
        if levels.noise > 0. || levels.shimmer > 0. {
            let seed = ((x * 12.9898 + y * 78.233 + 1.37).sin() * 4375.85)
                .fract()
                .abs();
            if levels.noise > 0. {
                let cloud =
                    (0.91 * x - 0.73 * y + 0.67 * t).sin() * (0.57 * x + 1.13 * y - 1.21 * t).cos();
                let noise = |step: f32| ((seed * 119. + step * 37.).sin() * 419.).fract();
                let u = t.fract();
                let grain = noise(t.floor()) * (1. - u) + noise(t.floor() + 1.) * u;
                delta += strength(levels.noise) * (0.32 * cloud + 0.29 * grain);
            }
            if levels.shimmer > 0. {
                let glint = (t * (1.4 + seed) + seed * 31.).cos().max(0.).powi(8);
                delta += strength(levels.shimmer) * (0.85 * glint - 0.16);
            }
        }
        (delta.max(-1.), mix)
    }
}

#[test]
fn scene_activity_accelerates_texture_and_decays_after_motion() {
    let mut slow = Texture::default();
    let mut fast = Texture::default();
    for _ in 0..60 {
        slow.advance(1. / 60., 0., 0.5);
        fast.advance(1. / 60., 1., 0.5);
    }
    assert!(fast.phase > slow.phase * 3.);
    assert!(fast.activity > 0.9);
    fast.advance(1., 0., 0.5);
    assert!(fast.activity < 0.3);
}
