use std::time::{Duration, Instant};

use super::{
    image::{Cell, Rgb},
    temporal::Events,
};

#[derive(Clone, serde::Serialize)]
pub(crate) struct Source {
    pub position: [f32; 2],
    pub rgb: Rgb,
    pub strength: f32,
    pub wave: bool,
    #[serde(skip)]
    pub observed: Instant,
}

#[derive(Default)]
struct Flicker {
    last: f32,
    direction: i8,
    reversals: f32,
}

#[derive(Default)]
pub(super) struct Detector {
    pub(super) stabilize: bool,
    flicker: Vec<Flicker>,
    pending: Option<Source>,
    waves: Vec<Source>,
}

#[derive(Default)]
struct Region {
    position: [f32; 2],
    rgb: Rgb,
    mass: f32,
    moment: f32,
}

impl Region {
    fn add(&mut self, position: [f32; 2], rgb: Rgb, weight: f32) {
        self.mass += weight;
        for (sum, p) in self.position.iter_mut().zip(position) {
            *sum += weight * p;
            self.moment += weight * p * p;
        }
        for (sum, c) in self.rgb.iter_mut().zip(rgb) {
            *sum += weight * c;
        }
    }

    fn source(self, now: Instant, wave: bool, area: f32) -> Option<Source> {
        if self.mass < 0.001 * area {
            return None;
        }
        let position = self.position.map(|p| p / self.mass);
        let variance = self.moment / self.mass - position.iter().map(|p| p * p).sum::<f32>();
        if wave && variance > 0.035 {
            return None;
        }
        let scale = if wave { 40. } else { 22. };
        Some(Source {
            position,
            rgb: self.rgb.map(|c| c / self.mass),
            strength: (scale * self.mass / area).min(if wave { 1. } else { 0.5 }),
            observed: now,
            wave,
        })
    }
}

impl Detector {
    pub fn update(
        &mut self,
        cells: &[Cell],
        grid: [u32; 2],
        events: &Events,
        now: Instant,
        elapsed: Duration,
        panning: bool,
    ) -> Vec<Source> {
        if events.cut || events.global_event_id.is_some() {
            *self = Self::default();
            return Vec::new();
        }
        self.waves
            .retain(|w| now.duration_since(w.observed).as_secs_f32() < 1.);
        if panning || (self.stabilize && events.still_since.is_some()) {
            self.pending = None;
            self.flicker.clear();
            return self.waves.clone();
        }
        let area = cells.len() as f32;
        self.flicker.resize_with(cells.len(), Flicker::default);
        let mut burst = Region::default();
        let mut zones: [Region; 4] = Default::default();
        let decay = (-elapsed.as_secs_f32() / 0.45).exp();
        for (i, (cell, state)) in cells.iter().zip(&mut self.flicker).enumerate() {
            let [r, g, b] = cell.rgb;
            let delta = cell.luminance - state.last;
            state.last = cell.luminance;
            state.reversals *= decay;
            if r < 0.15 || g < 0.018 || g > r * 0.9 || b > g * 0.65 {
                state.direction = 0;
                continue;
            }
            let x = (i as u32 % grid[0]) as f32 + 0.5;
            let y = (i as u32 / grid[0]) as f32 + 0.5;
            let pos = [x / grid[0] as f32, y / grid[1] as f32];
            if events.changes[i] >= 0.18 {
                burst.add(pos, cell.rgb, events.changes[i]);
            }
            // Require repeated reversals. A single rise or a steady warm patch stays quiet.
            if delta.abs() > 0.008 {
                let direction = if delta > 0. { 1 } else { -1 };
                if state.direction == -direction {
                    state.reversals += 1.;
                }
                state.direction = direction;
            }
            let activity = (state.reversals - 1.).clamp(0., 1.);
            if activity > 0. {
                let zone = (pos[0] * 4.) as usize;
                zones[zone].add(pos, cell.rgb, activity * cell.luminance);
            }
        }
        // Keep the color from the rise until the temporal detector confirms a local pulse.
        if events.local_event_id.is_some() {
            if let Some(mut peak) = self.pending.take() {
                peak.observed = now;
                self.waves.push(peak);
            }
        } else if !events.pulse_active {
            self.pending = None;
        } else if let Some(peak) = burst.source(now, true, area)
            && peak.strength >= 0.35
            && self
                .pending
                .as_ref()
                .is_none_or(|old| old.strength < peak.strength)
        {
            self.pending = Some(peak);
        }
        let mut sources = self.waves.clone();
        sources.extend(zones.into_iter().filter_map(|z| z.source(now, false, area)));
        sources
    }
}
