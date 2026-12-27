//! Spread a slow frame's exponential response over the expected lighting ticks.
use super::{SceneState, alpha};

#[derive(Default)]
pub(super) struct Cadence {
    interval: f32,
    elapsed: f32,
    ramp: bool,
}

impl Cadence {
    pub fn observe(&mut self, previous: Option<&SceneState>, next: &SceneState) {
        let Some(last) = previous.filter(|s| {
            s.generation == next.generation
                && s.settings_revision == next.settings_revision
                && s.rectified_size == next.rectified_size
                && s.active == next.active
        }) else {
            *self = Self::default();
            return;
        };
        let gap = next
            .received
            .saturating_duration_since(last.received)
            .as_secs_f32();
        if gap == 0. || last.sequence == next.sequence {
            return;
        }
        self.elapsed = 0.;
        if gap > 0.25 {
            *self = Self::default();
            return;
        }
        self.interval = if self.interval == 0. {
            gap
        } else {
            self.interval + 0.25 * (gap - self.interval)
        };
        self.ramp = self.interval >= 0.08 && !next.events.cut;
    }

    pub fn advance(&mut self, dt: f32) {
        self.elapsed += dt;
    }

    pub fn blend(&self, dt: f32, tau: f32) -> f32 {
        if !self.ramp || self.elapsed >= self.interval {
            return alpha(dt, tau);
        }
        // Spend the same fraction of the original distance on every tick.
        // The lamp stores its remaining distance, so divide by what is left.
        let rate = alpha(self.interval, tau) / self.interval;
        let inside = dt.min(self.interval - self.elapsed);
        let step = (rate * inside / (1. - rate * self.elapsed)).min(1.);
        if inside == dt {
            step
        } else {
            step + (1. - step) * alpha(dt - inside, tau)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_frames_move_evenly_and_reach_the_same_endpoint() {
        for fps in [5., 6., 7., 10.] {
            let period = 1. / fps;
            for tau in [0.12, 0.3, 0.8] {
                let mut c = Cadence {
                    interval: period,
                    elapsed: 0.,
                    ramp: true,
                };
                let mut value = 0.;
                let dt = 1. / 60.;
                for i in 1..=16 {
                    let step = c.blend(dt, tau) * (1. - value);
                    value += step;
                    c.advance(dt);
                    let t = i as f32 * dt;
                    if t <= period {
                        assert!((step - alpha(period, tau) * dt / period).abs() < 1e-6);
                    } else {
                        assert!((value - alpha(t, tau)).abs() < 1e-6);
                    }
                }
            }
        }
    }
}
