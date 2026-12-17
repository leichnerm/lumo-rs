use std::time::Instant;

use super::image::{Rect, Rgb, srgb_to_linear};
use crate::{
    capture::Pixels,
    performance::{Observation, Tracking},
};

#[cfg(feature = "flow")]
#[path = "flow.rs"]
mod flow;

const MAX_REGIONS: usize = 48;
const SPARSE_LIMIT: usize = 12;

fn dense_min_area(rect: Rect) -> u32 {
    (rect.width * rect.height / 16_000).max(10)
}

#[derive(Clone, serde::Serialize)]
pub(crate) struct Highlight {
    // Coordinates and speed use the active picture as the unit.
    pub position: [f32; 2],
    pub rgb: Rgb,
    pub velocity: f32,
    #[serde(rename = "velocityY")]
    pub velocity_y: f32,
    pub exited: bool,
    #[serde(skip)]
    pub onset: Option<Instant>,
    #[serde(skip)]
    pub observed: Instant,
    #[serde(skip)]
    count: u32,
    #[serde(skip)]
    pending_spark: bool,
    #[serde(skip)]
    speed: [f32; 2],
    #[serde(skip)]
    small: bool,
    #[serde(skip)]
    streak: u8,
}

#[derive(Default)]
pub(crate) struct Tracker {
    pub(super) measurement: Tracking,
    #[cfg(feature = "flow")]
    pub(super) disable_flow: bool,
    #[cfg(feature = "flow")]
    flow: flow::Flow,
    pan: super::pan::Pan,
    previous: Vec<Highlight>,
    mask: Vec<bool>,
    stack: Vec<usize>,
    initialized: bool,
}

// Estimate the upper background level on a bounded grid in the active picture.
// Use the same channel maximum as the mask so saturated colors remain visible.
fn highlight_threshold(pixels: &Pixels, rect: Rect) -> u8 {
    let mut histogram = [0_u32; 256];
    let mut samples = 0;
    for y in (0..rect.height).step_by(rect.height.div_ceil(36).max(1) as usize) {
        for x in (0..rect.width).step_by(rect.width.div_ceil(64).max(1) as usize) {
            let i = ((rect.y + y) * pixels.width + rect.x + x) as usize * 3;
            let bgr = &pixels.bgr[i..i + 3];
            histogram[bgr[0].max(bgr[1]).max(bgr[2]) as usize] += 1;
            samples += 1;
        }
    }
    // Ignore isolated hot samples when estimating the bright core.
    let mut top = 0;
    let peak = histogram
        .iter()
        .rposition(|count| {
            top += count;
            top * 1000 >= samples
        })
        .unwrap_or(0);
    let mut total = 0;
    for (level, count) in histogram.into_iter().enumerate() {
        total += count;
        if total * 10 >= samples * 9 {
            // Scale both the contrast margin and the headroom with exposure.
            let threshold = (level + peak * 60 / 255).clamp(peak * 225 / 255, peak * 245 / 255);
            return threshold.max(level + 8).clamp(80, 255) as u8;
        }
    }
    225
}

fn observation(spots: &[Highlight], now: Instant, start: Instant) -> Observation {
    let ms = start.elapsed().as_secs_f64() * 1000.;
    let mut observation = Observation {
        ms,
        ..Default::default()
    };
    for spot in spots {
        if spot.velocity != 0. || spot.velocity_y != 0. {
            observation.motion |= spot.observed == now && !spot.exited;
            observation.active = true;
        } else if spot
            .onset
            .is_some_and(|t| now.saturating_duration_since(t).as_millis() < 180)
        {
            observation.active = true;
        }
    }
    observation
}

impl Tracker {
    pub fn update(
        &mut self,
        pixels: &Pixels,
        rect: Rect,
        now: Instant,
        cut: bool,
    ) -> (Vec<Highlight>, [f32; 2]) {
        let start = Instant::now();
        let result = self.regional_update(pixels, rect, now, cut);
        self.measurement.regional = observation(&result.0, now, start);
        #[cfg(feature = "flow")]
        if self.disable_flow {
            return result;
        }
        #[cfg(feature = "flow")]
        let result = {
            let (mut current, pan) = result;
            self.measurement.used_flow = self.flow.apply(pixels, rect, now, cut, &mut current);
            self.measurement.flow = Some(observation(&current, now, start));
            (current, pan)
        };
        result
    }

    fn regional_update(
        &mut self,
        pixels: &Pixels,
        rect: Rect,
        now: Instant,
        cut: bool,
    ) -> (Vec<Highlight>, [f32; 2]) {
        if cut {
            self.pan = Default::default();
            self.previous.clear();
            self.initialized = false;
        }
        let pan = self.pan.displacement(pixels, rect);
        let mut current = self.regions(pixels, rect, now);
        let crowded = current.len() > SPARSE_LIMIT;
        // Allow four 30 Hz frame intervals plus jitter for isolated objects.
        // Keep the tighter limit when multiple regions could match.
        let max_gap = if current.len() == 1 && self.previous.len() == 1 {
            0.15
        } else {
            0.12
        };
        let required_streak = if crowded { 5 } else { 3 };
        // In dense texture, tiny fragments frequently match unrelated neighbours.
        if crowded {
            current.retain(|spot| spot.count >= dense_min_area(rect));
        }
        for spot in &mut current {
            if crowded {
                spot.pending_spark = false;
            }
            let nearest = self
                .previous
                .iter()
                .enumerate()
                .filter_map(|(i, old)| {
                    let dt = now.saturating_duration_since(old.observed).as_secs_f32();
                    if old.exited
                        || dt <= 0.
                        || dt > max_gap
                        || spot.count.max(old.count) > 3 * spot.count.min(old.count)
                    {
                        return None;
                    }
                    let dx = spot.position[0] - old.position[0];
                    let dy = spot.position[1] - old.position[1];
                    let distance = (dx - old.speed[0] * dt).hypot(dy - old.speed[1] * dt);
                    let color = spot
                        .rgb
                        .iter()
                        .zip(old.rgb)
                        .map(|(a, b)| (a - b).abs())
                        .sum::<f32>();
                    (distance < 0.025 + 1.8 * dt.min(0.12) && color < 0.65).then_some((
                        i,
                        distance,
                        [dx / dt, dy / dt],
                        dt,
                    ))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((i, _, speed, dt)) = nearest {
                let old = self.previous.swap_remove(i);
                spot.onset = old.onset;
                spot.pending_spark = old.pending_spark && spot.pending_spark && pan == [0., 0.];
                let magnitude = speed[0].hypot(speed[1]);
                let relative = (speed[0] - pan[0] / dt).hypot(speed[1] - pan[1] / dt);
                if (0.15..3.).contains(&magnitude) && relative > 0.15 {
                    spot.speed = speed;
                    spot.streak = 1;
                    let dot = speed[0] * old.speed[0] + speed[1] * old.speed[1];
                    if dot > 0.8 * magnitude * old.speed[0].hypot(old.speed[1]) {
                        spot.speed = std::array::from_fn(|i| 0.65 * old.speed[i] + 0.35 * speed[i]);
                        spot.streak = old.streak.saturating_add(1);
                    }
                    if spot.pending_spark && spot.streak == 2 {
                        spot.onset = Some(now);
                        spot.pending_spark = false;
                    }
                    // Let short-lived particles finish their sparkle before promoting them.
                    if spot.streak >= required_streak
                        && (!spot.small
                            || spot
                                .onset
                                .is_none_or(|t| now.duration_since(t).as_secs_f32() >= 0.18))
                    {
                        [spot.velocity, spot.velocity_y] = spot.speed;
                    }
                }
            } else if pan != [0., 0.] {
                spot.pending_spark = false;
            }
        }
        for mut old in self.previous.drain(..) {
            let [x, y] = old.position;
            let outward = (x > 0.94 && old.velocity > 0.)
                || (x < 0.06 && old.velocity < 0.)
                || (y > 0.94 && old.velocity_y > 0.)
                || (y < 0.06 && old.velocity_y < 0.);
            if outward
                && now.saturating_duration_since(old.observed).as_secs_f32() < 0.65
                && current.len() < MAX_REGIONS
            {
                old.exited = true;
                current.push(old);
            }
        }
        self.initialized = true;
        self.previous.clone_from(&current);
        (current, pan)
    }

    fn regions(&mut self, pixels: &Pixels, rect: Rect, now: Instant) -> Vec<Highlight> {
        let threshold = highlight_threshold(pixels, rect);
        // A dark one-pixel border keeps the four-neighbour flood fill inside the crop.
        let stride = rect.width as usize + 2;
        self.mask.clear();
        self.mask.resize(stride * (rect.height as usize + 2), false);
        let mut bright = 0;
        for row in 0..rect.height {
            let start = ((rect.y + row) * pixels.width + rect.x) as usize * 3;
            let line = &pixels.bgr[start..start + rect.width as usize * 3];
            for (col, bgr) in line.as_chunks::<3>().0.iter().enumerate() {
                if bgr[0].max(bgr[1]).max(bgr[2]) >= threshold {
                    self.mask[(row as usize + 1) * stride + col + 1] = true;
                    bright += 1;
                }
            }
        }
        let area = rect.width * rect.height;
        let mut regions = Vec::new();
        // Broad changes belong to the existing flash and scene-cut detectors.
        if bright > area / 8 {
            return regions;
        }
        for start in 0..self.mask.len() {
            if !self.mask[start] {
                continue;
            }
            self.mask[start] = false;
            self.stack.push(start);
            let mut count = 0;
            let mut center = [0.; 2];
            let mut rgb = [0.; 3];
            while let Some(i) = self.stack.pop() {
                let x = (i % stride - 1) as u32;
                let y = (i / stride - 1) as u32;
                let offset = ((rect.y + y) * pixels.width + rect.x + x) as usize * 3;
                for (channel, sum) in rgb.iter_mut().enumerate() {
                    *sum += f32::from(pixels.bgr[offset + 2 - channel]);
                }
                count += 1;
                center[0] += x as f32 + 0.5;
                center[1] += y as f32 + 0.5;
                for next in [i - 1, i + 1, i - stride, i + stride] {
                    if self.mask[next] {
                        self.mask[next] = false;
                        self.stack.push(next);
                    }
                }
            }
            if count < 3 || count > area / 50 {
                continue;
            }
            // Keep the first crowded batch as evidence for suppressing sparkles,
            // but reserve the remaining slots for larger objects lower in the picture.
            if regions.len() > SPARSE_LIMIT && count < dense_min_area(rect) {
                continue;
            }
            regions.push(self.region(rect, now, count, center, rgb));
            if regions.len() == MAX_REGIONS {
                break;
            }
        }
        regions
    }

    fn region(
        &self,
        rect: Rect,
        now: Instant,
        count: u32,
        center: [f32; 2],
        rgb: Rgb,
    ) -> Highlight {
        let area = rect.width * rect.height;
        let u = center[0] / count as f32 / rect.width as f32;
        // A large moving object can first appear as a tiny sliver at the edge.
        let v = center[1] / count as f32 / rect.height as f32;
        let small = count <= area / 1000;
        let spark = self.initialized && small && [u, v].iter().all(|c| (0.02..0.98).contains(c));
        Highlight {
            position: [u, v],
            small,
            rgb: rgb.map(|sum| srgb_to_linear(sum / count as f32 / 255.)),
            count,
            pending_spark: spark && rgb.iter().copied().fold(0., f32::max) >= 225. * count as f32,
            onset: None,
            observed: now,
            velocity: 0.,
            velocity_y: 0.,
            speed: [0.; 2],
            streak: 0,
            exited: false,
        }
    }
}
