use super::{Output, Rgb, Settings, oklab, srgb_to_linear};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(crate) struct Tick {
    time: Instant,
    generation: u64,
    settings: Arc<Settings>,
    still: Option<Instant>,
    lights: Vec<Reading>,
}

struct Reading {
    brightness: f32,
    rgb: Rgb,
    accent: f32,
    flash: f32,
}

impl Tick {
    pub(super) fn sample(
        time: Instant,
        output: &Output,
        settings: Arc<Settings>,
        still: Option<Instant>,
    ) -> Option<Arc<Self>> {
        Some(Arc::new(Self {
            time,
            generation: output.generation?,
            settings,
            still,
            lights: output
                .lights
                .iter()
                .map(|l| Reading {
                    brightness: l.brightness,
                    rgb: l.rgb,
                    accent: l.accent,
                    flash: l.flash,
                })
                .collect(),
        }))
    }
}

#[derive(Default)]
struct Stats {
    seconds: f64,
    reversals: usize,
    jumps: usize,
    max_step: f32,
    colors: Vec<f32>,
    peak_accent: f32,
    peak_flash: f32,
    turn: Option<(f32, Instant, i8)>,
}

impl Stats {
    fn add(&mut self, then: Instant, a: &Reading, now: Instant, b: &Reading) {
        self.seconds += now.duration_since(then).as_secs_f64();
        let step = (b.brightness - a.brightness).abs();
        self.max_step = self.max_step.max(step);
        self.jumps += usize::from(step >= 0.05);
        self.peak_accent = self.peak_accent.max(a.accent).max(b.accent);
        self.peak_flash = self.peak_flash.max(a.flash).max(b.flash);
        if a.brightness.min(b.brightness) > 0. {
            let lab = |rgb: Rgb| oklab(rgb.map(srgb_to_linear));
            let d = lab(a.rgb)
                .into_iter()
                .zip(lab(b.rgb))
                .map(|(x, y)| (x - y).powi(2))
                .sum::<f32>();
            self.colors.push(100. * d.sqrt());
        }
        // Accumulate small steps up to a turning point. Flat ticks do not refresh its age.
        let (extreme, at, direction) = self.turn.get_or_insert((a.brightness, then, 0));
        let delta = b.brightness - *extreme;
        let sign = delta.signum() as i8;
        if delta.abs() >= 0.01 || (delta != 0. && sign == *direction) {
            if sign == -*direction && now.duration_since(*at) <= Duration::from_millis(250) {
                self.reversals += 1;
            }
            *direction = sign;
            *at = now;
            *extreme = b.brightness;
        }
    }

    fn finish(mut self) -> Value {
        if self.seconds == 0. {
            return Value::Null;
        }
        self.colors.sort_unstable_by(f32::total_cmp);
        let n = self.colors.len();
        json!({"seconds":self.seconds,"reversals":self.reversals,"jumps":self.jumps,
            "maxStep":self.max_step,"peakAccent":self.peak_accent,"peakFlash":self.peak_flash,
            "colorP95":(n>0).then(||self.colors[(95*n).div_ceil(100)-1]),
            "colorMax":self.colors.last()})
    }
}

pub(crate) fn report(ticks: &[Arc<Tick>]) -> Value {
    let Some(last) = ticks.last() else {
        return Value::Null;
    };
    let lights: Vec<_> = last
        .settings
        .room
        .lights
        .iter()
        .enumerate()
        .map(|(i, light)| {
            let mut all = Stats::default();
            let mut still = Stats::default();
            for pair in ticks.windows(2) {
                let (a, b) = (&pair[0], &pair[1]);
                if a.time >= b.time || b.time.duration_since(a.time) > Duration::from_millis(100) {
                    all.turn = None;
                    still.turn = None;
                    continue;
                }
                all.add(a.time, &a.lights[i], b.time, &b.lights[i]);
                if a.still.is_some() && a.still == b.still {
                    still.add(a.time, &a.lights[i], b.time, &b.lights[i]);
                } else {
                    still.turn = None;
                }
            }
            json!({"id":light.id,"all":all.finish(),"still":still.finish()})
        })
        .collect();
    json!({"still":last.still.is_some(),"lights":lights})
}

impl Tick {
    pub(crate) fn same_session(&self, other: &Self) -> bool {
        self.generation == other.generation && self.settings.revision == other.settings.revision
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separates_quiet_intervals_and_ignores_missing_ticks() {
        let start = Instant::now();
        let settings = Arc::new(Settings::default());
        let mut ticks = Vec::new();
        for (ms, level, still) in [
            (0, 0.2, false),
            (20, 0.4, true),
            (40, 0.41, true),
            (60, 0.42, true),
            (80, 0.36, true),
            (100, 0.39, true),
            (300, 0.9, true),
        ] {
            let time = start + Duration::from_millis(ms);
            let lights = settings
                .room
                .lights
                .iter()
                .enumerate()
                .map(|(i, _)| Reading {
                    brightness: if i == 0 { level } else { 0. },
                    rgb: if ms == 20 { [1., 0., 0.] } else { [0., 1., 0.] },
                    accent: if ms == 80 { 0.12 } else { 0. },
                    flash: 0.,
                })
                .collect();
            ticks.push(Arc::new(Tick {
                time,
                generation: 1,
                settings: settings.clone(),
                still: still.then_some(start),
                lights,
            }));
        }
        let data = report(&ticks);
        let light = &data["lights"][0];
        assert_eq!(light["all"]["jumps"], 2);
        let still = &light["still"];
        assert_eq!(still["jumps"], 1);
        assert_eq!(still["reversals"], 2);
        assert_eq!(still["seconds"], 0.08);
        assert!(still["colorP95"].as_f64().unwrap() > 10.);
        assert!(still["peakAccent"].as_f64().unwrap() > 0.1);
        assert!(data["lights"][1]["all"]["colorMax"].is_null());
        assert_eq!(data["lights"][1]["all"]["reversals"], 0);
        assert!(report(&ticks[..1])["lights"][0]["still"].is_null());
    }
}
