use crate::{config::Profile, lighting::stability};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

unsafe extern "C" {
    fn lumo_process_usage(rss: *mut f64) -> f64;
}

#[derive(Default)]
pub struct Metrics {
    window: Mutex<Window>,
    preview_ms: AtomicU64,
}

#[derive(Default)]
struct Window {
    samples: VecDeque<(Instant, Sample)>,
    usage: Option<(Instant, f64)>,
    cpu: Option<f64>,
    profile: Profile,
}

#[derive(Clone)]
enum Sample {
    Capture(f64, Option<f64>),
    Analysis(f64, MotionFrame),
    Lighting(f64, Option<f64>, Option<Arc<stability::Tick>>),
}

fn distribution(mut data: Vec<f64>) -> Value {
    if data.is_empty() {
        return Value::Null;
    }
    data.sort_unstable_by(f64::total_cmp);
    let n = data.len();
    json!({"count":n,"median":data[(n-1)/2],"p95":data[(95*n).div_ceil(100)-1],"max":data[n-1]})
}

impl Window {
    fn prune(&mut self, now: Instant) {
        while self
            .samples
            .front()
            .is_some_and(|(t, _)| now.duration_since(*t) >= Duration::from_secs(15))
        {
            self.samples.pop_front();
        }
    }
}

impl Metrics {
    fn record(&self, sample: Sample) {
        let mut window = self.window.lock().unwrap();
        let now = Instant::now();
        window.prune(now);
        window.samples.push_back((now, sample));
    }

    pub fn capture(&self, read: Duration, copy: Option<Duration>) {
        self.record(Sample::Capture(
            read.as_secs_f64() * 1000.,
            copy.map(|d| d.as_secs_f64() * 1000.),
        ));
    }

    pub fn analysis(&self, ms: f64, frame: MotionFrame) {
        self.record(Sample::Analysis(ms, frame));
    }

    pub fn lighting(&self, ms: f64, first: Option<Duration>, sample: Option<Arc<stability::Tick>>) {
        self.record(Sample::Lighting(
            ms,
            first.map(|d| d.as_secs_f64() * 1000.),
            sample,
        ));
    }

    pub fn configure(&self, profile: Profile) {
        let mut window = self.window.lock().unwrap();
        window.samples.clear();
        window.profile = profile;
        self.preview_ms.store(
            match profile {
                Profile::Eco => 200,
                Profile::Balanced => 100,
                _ => 80,
            },
            Ordering::Relaxed,
        );
    }

    pub fn preview_period(&self) -> Duration {
        Duration::from_millis(self.preview_ms.load(Ordering::Relaxed).max(80))
    }

    pub fn report(&self) -> Value {
        let mut rss = 0.;
        let mut window = self.window.lock().unwrap();
        let now = Instant::now();
        // getrusage accounts for all threads in this process.
        let seconds = unsafe { lumo_process_usage(&mut rss) };
        if seconds >= 0. {
            match window.usage {
                None => window.usage = Some((now, seconds)),
                Some((time, previous))
                    if now.duration_since(time) >= Duration::from_millis(500) =>
                {
                    window.cpu =
                        Some((seconds - previous) * 100. / now.duration_since(time).as_secs_f64());
                    window.usage = Some((now, seconds));
                }
                _ => {}
            }
        }
        window.prune(now);
        let samples = window.samples.clone();
        let cpu = window.cpu;
        let profile = window.profile;
        drop(window);
        let (mut reads, mut copies, mut vision, mut ticks, mut first) =
            (vec![], vec![], vec![], vec![], vec![]);
        let mut motion = Vec::new();
        let mut output = Vec::new();
        for (_, sample) in samples {
            match sample {
                Sample::Capture(read, copy) => {
                    reads.push(read);
                    copies.extend(copy);
                }
                Sample::Analysis(ms, frame) => {
                    vision.push(ms);
                    if motion
                        .last()
                        .is_some_and(|last: &MotionFrame| last.generation != frame.generation)
                    {
                        motion.clear();
                    }
                    motion.push(frame);
                }
                Sample::Lighting(ms, age, sample) => {
                    if let Some(tick) = sample {
                        if output
                            .last()
                            .is_some_and(|last: &Arc<stability::Tick>| !last.same_session(&tick))
                        {
                            output.clear();
                        }
                        output.push(tick);
                    } else {
                        output.clear();
                    }
                    ticks.push(ms);
                    first.extend(age);
                }
            }
        }
        json!({"stability":stability::report(&output),"motion":motion_report(&motion),"profile":profile,"cpuPercent":cpu,"rssMiB":(rss>0.).then_some(rss/1048576.),
            "readMs":distribution(reads),"copyMs":distribution(copies),"visionMs":distribution(vision),
            "tickMs":distribution(ticks),"firstOutputMs":distribution(first)})
    }
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Observation {
    pub ms: f64,
    pub motion: bool,
    pub active: bool,
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Tracking {
    pub disabled: bool,
    pub regional: Observation,
    pub flow: Option<Observation>,
    pub used_flow: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct MotionFrame {
    pub received: Instant,
    pub generation: u64,
    pub cut: bool,
    pub brightness: f32,
    pub pan: bool,
    pub tracking: Tracking,
}

fn motion_report(frames: &[MotionFrame]) -> Value {
    if frames.last().is_some_and(|f| f.tracking.disabled) {
        return Value::Null;
    }
    // Ignore intervals truncated by a cut, missing frames or a window boundary.
    let summarize = |select: fn(Tracking) -> Observation| {
        let mut times = Vec::new();
        let (mut fresh, mut dim, mut bright, mut pan) = (0, 0, 0, 0);
        let (mut bursts, mut gaps) = (0, 0);
        let mut previous: Option<(Instant, Observation)> = None;
        let mut onset = None;
        let mut missing = None;
        for frame in frames {
            let now = frame.received;
            let sample = select(frame.tracking);
            times.push(sample.ms);
            fresh += usize::from(sample.motion);
            dim += usize::from(frame.brightness < 0.05 && sample.motion);
            bright += usize::from(frame.brightness >= 0.4 && sample.active);
            pan += usize::from(frame.pan && sample.active);
            if let Some((then, last)) = previous
                && !frame.cut
                && now > then
                && now.duration_since(then) <= Duration::from_millis(120)
            {
                if sample.active && !last.active {
                    onset = Some(now);
                }
                if !sample.active
                    && last.active
                    && let Some(start) = onset.take()
                {
                    bursts += usize::from(now.duration_since(start) < Duration::from_millis(150));
                }
                if !sample.motion && last.motion {
                    missing = Some(now);
                }
                if sample.motion
                    && !last.motion
                    && let Some(start) = missing.take()
                {
                    gaps += usize::from(now.duration_since(start) < Duration::from_millis(150));
                }
            } else {
                onset = None;
                missing = None;
            }
            previous = Some((now, sample));
        }
        json!({"fresh":fresh, "dim":dim, "bright":bright, "pan":pan, "bursts":bursts,
            "gaps":gaps, "timeMs":distribution(times)})
    };
    json!({
        "count":frames.len(),
        "dim":frames.iter().filter(|f| f.brightness < 0.05).count(),
        "bright":frames.iter().filter(|f| f.brightness >= 0.4).count(),
        "pan":frames.iter().filter(|f| f.pan).count(),
        "usedFlow":frames.iter().filter(|f| f.tracking.used_flow).count(),
        "regional":summarize(|t| t.regional),
        "flow":(cfg!(feature="flow") && frames.last().is_some_and(|f| f.tracking.flow.is_some())).then(|| summarize(|t| t.flow.unwrap_or(t.regional)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tracking_counts_complete_bursts_and_gaps_and_excludes_fades_from_motion() {
        let start = Instant::now();
        let metrics = Metrics::default();
        for i in 0..8 {
            let frame = MotionFrame {
                received: start + Duration::from_millis(i * 33),
                generation: 1,
                cut: i == 6,
                pan: i == 4,
                brightness: if i < 4 { 0.01 } else { 0.5 },
                tracking: Tracking {
                    regional: Observation {
                        active: matches!(i, 1..=4 | 6),
                        motion: matches!(i, 1 | 3 | 6),
                        ms: 1.,
                    },
                    flow: Some(Observation {
                        ms: 2.,
                        ..Default::default()
                    }),
                    disabled: false,
                    used_flow: i > 0,
                },
            };
            metrics.analysis(3., frame);
        }
        let report = metrics.report();
        let data = &report["motion"];
        assert_eq!(data["count"], 8);
        assert_eq!(data["dim"], 4);
        assert_eq!(data["bright"], 4);
        assert_eq!(data["regional"]["dim"], 2);
        assert_eq!(data["regional"]["bright"], 2);
        assert_eq!(data["regional"]["pan"], 1);
        assert_eq!(data["regional"]["bursts"], 1);
        assert_eq!(data["regional"]["gaps"], 1);
        if cfg!(feature = "flow") {
            assert_eq!(data["flow"]["fresh"], 0);
            assert_eq!(data["flow"]["timeMs"]["p95"], 2.);
            assert_eq!(data["usedFlow"], 7);
        } else {
            assert!(data["flow"].is_null());
        }
        metrics.configure(Profile::Quality);
        assert_eq!(metrics.report()["motion"]["count"], 0);
    }

    #[test]
    fn metrics_count_unique_outputs_and_reset_on_profile_change() {
        let metrics = Metrics::default();
        for i in 1..=100 {
            metrics.lighting(
                i as f64,
                (i % 2 == 0).then_some(Duration::from_millis(i)),
                None,
            );
        }
        let report = metrics.report();
        assert_eq!(report["tickMs"]["p95"], 95.);
        assert_eq!(report["firstOutputMs"]["count"], 50);
        metrics.configure(Profile::Eco);
        assert!(metrics.report()["tickMs"].is_null());
        assert_eq!(metrics.preview_period(), Duration::from_millis(200));
    }
}
