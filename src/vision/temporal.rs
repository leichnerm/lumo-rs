use std::time::{Duration, Instant};

use super::image::{Cell, Rgb};

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Events {
    #[serde(skip)]
    pub activity: f32,
    pub changes: Vec<f32>,
    pub local_flash: Vec<f32>,
    pub global_flash: f32,
    pub local_event_id: Option<u64>,
    pub global_event_id: Option<u64>,
    pub cut: bool,
    #[serde(skip)]
    pub pulse_active: bool,
    #[serde(skip)]
    pub still_since: Option<Instant>,
}

struct Pulse {
    start: Instant,
    peak: Vec<f32>,
}

#[derive(Default)]
pub struct Temporal {
    baseline: Vec<f32>,
    previous_colors: Vec<Rgb>,
    anchor: Option<(Instant, Vec<Rgb>)>,
    pulse: Option<Pulse>,
}

pub(super) struct Grid<'a> {
    pub cells: &'a [Cell],
    pub weights: &'a [f32],
    pub colors: Vec<Rgb>,
}

impl Temporal {
    pub fn update(
        &mut self,
        now: Instant,
        elapsed: Duration,
        Grid {
            cells,
            weights,
            colors,
        }: Grid<'_>,
        event_id: &mut u64,
        detect_flashes: bool,
    ) -> Events {
        let mut events = Events {
            activity: 0.,
            changes: vec![0.; cells.len()],
            local_flash: vec![0.; cells.len()],
            global_flash: 0.,
            local_event_id: None,
            global_event_id: None,
            cut: false,
            pulse_active: false,
            still_since: None,
        };
        // Processor resets history on discontinuities. Ordinary 5 Hz frames
        // must keep the same reference even when separated by 200 ms.
        // A fixed reference catches gradual drift that adjacent frames can hide.
        // Bound both the mean noise and the largest local change.
        let stable = self.anchor.as_ref().is_some_and(|(_, reference)| {
            if reference.len() != colors.len() {
                return false;
            }
            let mut total = 0.;
            for (a, b) in reference.iter().zip(&colors) {
                let delta = (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2);
                if delta > 0.06 * 0.06 {
                    return false;
                }
                total += delta;
            }
            total < colors.len() as f32 * 0.016 * 0.016
        });
        if !stable {
            let (since, reference) = self.anchor.get_or_insert_with(|| (now, Vec::new()));
            *since = now;
            reference.clone_from(&colors);
        } else if let Some((since, _)) = &self.anchor
            && now.saturating_duration_since(*since) >= Duration::from_millis(500)
        {
            events.still_since = Some(*since);
        }
        if self.baseline.is_empty() {
            self.baseline = cells.iter().map(|cell| cell.luminance).collect();
            self.previous_colors = colors;
            return events;
        }
        let mut bright_area = 0.;
        let mut changed_area = 0.;
        for (i, ((cell, color), weight)) in cells.iter().zip(&colors).zip(weights).enumerate() {
            if detect_flashes {
                let change = cell.luminance - self.baseline[i];
                events.changes[i] = change;
                if change >= 0.18 {
                    bright_area += weight;
                }
            }
            let color_delta: f32 = color
                .iter()
                .zip(self.previous_colors[i])
                .map(|(a, b)| (a - b).powi(2))
                .sum();
            events.activity += weight * (color_delta - 0.00025).max(0.);
            if color_delta >= 0.045 {
                changed_area += weight;
            }
        }
        events.activity = (events.activity.sqrt() / (elapsed.as_secs_f32().max(0.01) * 4.)).min(1.);
        self.previous_colors = colors;

        if !detect_flashes {
            events.cut = changed_area >= 0.65;
            return events;
        }
        if let Some(pulse) = &mut self.pulse {
            let age = now.saturating_duration_since(pulse.start);
            let remaining: f32 = pulse
                .peak
                .iter()
                .zip(&events.changes)
                .zip(weights)
                .filter(|((peak, change), _)| **peak >= 0.18 && **change > **peak * 0.35)
                .map(|(_, weight)| weight)
                .sum();
            let peak_area: f32 = pulse
                .peak
                .iter()
                .zip(weights)
                .filter(|(peak, _)| **peak >= 0.18)
                .map(|(_, weight)| weight)
                .sum();
            if age <= Duration::from_millis(180) && remaining < peak_area * 0.25 {
                let peak = std::mem::take(&mut pulse.peak);
                self.pulse = None;
                *event_id += 1;
                events.local_flash = peak
                    .into_iter()
                    .map(|p| if p >= 0.18 { p } else { 0. })
                    .collect();
                if peak_area >= 0.55 {
                    events.global_flash = events
                        .local_flash
                        .iter()
                        .zip(weights)
                        .map(|(score, weight)| score * weight)
                        .sum::<f32>()
                        .clamp(0., 1.);
                    events.global_event_id = Some(*event_id);
                } else {
                    events.local_event_id = Some(*event_id);
                }
            } else if age >= Duration::from_millis(180) {
                events.cut = peak_area >= 0.55;
                self.pulse = None;
                for (value, cell) in self.baseline.iter_mut().zip(cells) {
                    *value = cell.luminance;
                }
            } else {
                for (peak, &change) in pulse.peak.iter_mut().zip(&events.changes) {
                    *peak = peak.max(change);
                }
            }
        } else if bright_area >= 0.025 {
            self.pulse = Some(Pulse {
                start: now,
                peak: events.changes.clone(),
            });
        } else {
            events.cut = changed_area >= 0.65;
            let alpha = if events.cut {
                1.
            } else {
                1. - (-elapsed.as_secs_f32() / 0.16).exp()
            };
            for (value, cell) in self.baseline.iter_mut().zip(cells) {
                *value += alpha * (cell.luminance - *value);
            }
        }
        events.pulse_active = self.pulse.is_some();
        events
    }
}
