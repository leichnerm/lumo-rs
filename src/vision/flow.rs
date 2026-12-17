use super::{Highlight, Instant, MAX_REGIONS, Pixels, Rect, srgb_to_linear};

unsafe extern "C" {
    fn lumo_flow(
        old: *const u8,
        now: *const u8,
        width: i32,
        height: i32,
        stride: i32,
        predicted_x: f32,
        predicted_y: f32,
        result: *mut f32,
    ) -> i32;
}

#[derive(Default)]
pub(super) struct Flow {
    previous: Vec<u8>,
    geometry: Option<(Rect, u32, Instant)>,
    track: Option<Highlight>,
    challenger: Option<Highlight>,
}

fn predict(h: &Highlight, now: Instant) -> [f32; 2] {
    let age = now.saturating_duration_since(h.observed).as_secs_f32();
    std::array::from_fn(|i| h.position[i] + h.speed[i] * age)
}

// Leave the observation timestamp intact for the lighting envelope and metrics.
fn hold(h: &Highlight, now: Instant, current: &mut Vec<Highlight>) -> bool {
    if h.streak < 3 || now.saturating_duration_since(h.observed).as_millis() >= 100 {
        return false;
    }
    current.truncate(MAX_REGIONS - 1);
    current.push(h.clone());
    true
}

impl Flow {
    pub(super) fn apply(
        &mut self,
        pixels: &Pixels,
        rect: Rect,
        now: Instant,
        cut: bool,
        current: &mut Vec<Highlight>,
    ) -> bool {
        let last = self.geometry.replace((rect, pixels.width, now));
        let old_track = self.track.take();
        let challenger = self.challenger.take();
        let prediction = old_track
            .as_ref()
            .filter(|h| h.streak >= 3)
            .map_or([-1.; 2], |h| predict(h, now));
        let stride = pixels.width as usize * 3;
        let offset = rect.y as usize * stride + rect.x as usize * 3;
        let mut data = [0_f32; 7];
        let dt = last.map_or(0., |(_, _, t)| {
            now.saturating_duration_since(t).as_secs_f32()
        });
        let status = if !cut
            && dt > 0.
            && dt <= 0.12
            && last.is_some_and(|(r, w, _)| r == rect && w == pixels.width)
            && self.previous.len() == pixels.bgr.len()
            && rect.width > 0
            && rect.height > 0
            && rect.x + rect.width <= pixels.width
            && (rect.y + rect.height) as usize * stride <= pixels.bgr.len()
        {
            // SAFETY: identical packed BGR layouts, crop checked above. The synchronous
            // adapter reads both buffers and fills at most seven floats.
            unsafe {
                lumo_flow(
                    self.previous[offset..].as_ptr(),
                    pixels.bgr[offset..].as_ptr(),
                    rect.width as i32,
                    rect.height as i32,
                    stride as i32,
                    prediction[0],
                    prediction[1],
                    data.as_mut_ptr(),
                )
            }
        } else {
            0
        };
        self.previous.clone_from(&pixels.bgr);
        if status == 0 {
            return false;
        }
        // Keep the regional tracker warm for sparse scenes, but avoid duplicate accents.
        for h in current.iter_mut() {
            h.velocity = 0.;
            h.velocity_y = 0.;
            h.onset = None;
        }
        let [px, py, x, y, dx, dy, minimum] = data;
        let speed = [dx / dt, dy / dt];
        let magnitude = speed[0].hypot(speed[1]);
        if status != 2
            || !(minimum..3.).contains(&magnitude)
            || (dx - px).hypot(dy - py) < minimum * dt
        {
            self.track = old_track.filter(|h| hold(h, now, current));
            return true;
        }
        let mut position = [x, y];
        let col = (x * rect.width as f32) as usize;
        let row = (y * rect.height as f32) as usize;
        let mut sum = [0_u32; 3];
        let mut count = 0;
        for v in row.saturating_sub(2)..(row + 3).min(rect.height as usize) {
            for u in col.saturating_sub(2)..(col + 3).min(rect.width as usize) {
                let i = offset + v * stride + u * 3;
                for (c, channel) in sum.iter_mut().enumerate() {
                    *channel += u32::from(pixels.bgr[i + 2 - c]);
                }
                count += 1;
            }
        }
        let mut rgb = sum.map(|v| srgb_to_linear(v as f32 / (255. * count as f32)));
        let mut speed = speed;
        let mut streak = 1;
        for old in old_track.iter().chain(challenger.iter()) {
            let predicted = predict(old, now);
            let distance = (x - predicted[0]).hypot(y - predicted[1]);
            let dot = speed[0] * old.speed[0] + speed[1] * old.speed[1];
            if distance < 0.09 && dot > 0.75 * magnitude * old.speed[0].hypot(old.speed[1]) {
                streak = old.streak.saturating_add(1);
                position =
                    std::array::from_fn(|i| 0.5 * (position[i] + predicted[i].clamp(0., 1.)));
                speed = std::array::from_fn(|i| 0.6 * old.speed[i] + 0.4 * speed[i]);
                rgb = std::array::from_fn(|i| 0.6 * old.rgb[i] + 0.4 * rgb[i]);
                break;
            }
        }
        let spot = Highlight {
            position,
            rgb,
            velocity: speed[0],
            velocity_y: speed[1],
            speed,
            streak,
            observed: now,
            count: 0,
            pending_spark: false,
            small: false,
            onset: None,
            exited: false,
        };
        if streak < 3
            && let Some(old) = old_track
            && hold(&old, now, current)
        {
            self.track = Some(old);
            self.challenger = Some(spot);
            return true;
        }
        if streak >= 3 {
            current.truncate(MAX_REGIONS - 1);
            current.push(spot.clone());
        }
        self.track = Some(spot);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vision::highlights::Tracker;
    use std::{io::Read, time::Duration};

    fn active(h: &Highlight) -> bool {
        h.velocity != 0. || h.velocity_y != 0. || h.onset.is_some()
    }

    #[test]
    fn pan_and_glints_stay_quiet_while_dim_texture_moves() {
        for moving in [false, true] {
            let mut tracker = Tracker::default();
            let start = Instant::now();
            let mut hits = 0;
            for step in 0..24 {
                let mut pixels = Pixels {
                    width: 320,
                    height: 180,
                    bgr: vec![0; 320 * 180 * 3],
                };
                let left = 60 + step * 5;
                for y in 0..180 {
                    for x in 0..320 {
                        let u = (x + 320 - step * 2) % 320;
                        let v =
                            if moving && (left..left + 40).contains(&x) && (65..105).contains(&y) {
                                34 + 28 * (((x - left) / 6 + y / 6) % 2)
                            } else {
                                9 + ((u / 5 * 37 + y / 4 * 13 + u / 5 * y / 4) % 16)
                            };
                        let i = (y * 320 + x) * 3;
                        pixels.bgr[i..i + 3].fill(v as u8);
                    }
                }
                if !moving {
                    for j in 0..50 {
                        let i = ((j * 8719 + step * 1373) % 57598) * 3;
                        pixels.bgr[i..i + 6].fill(255);
                    }
                }
                let now = start + Duration::from_millis(step as u64 * 33);
                let (spots, _) = tracker.update(&pixels, Rect::full(&pixels), now, step == 12);
                for h in spots.iter().filter(|h| active(h)) {
                    assert!(moving && step % 12 >= 3);
                    assert!(h.velocity > 0.25 && h.velocity_y.abs() < 0.1);
                    assert!((left as f32..(left + 40) as f32).contains(&(320. * h.position[0])));
                    hits += 1;
                }
            }
            if moving {
                assert!(hits >= 14, "hits {hits}");
            }
        }
    }

    #[test]
    fn slow_dim_track_survives_a_brief_competing_group() {
        let start = Instant::now();
        let mut tracker = Tracker::default();
        for step in 0..18 {
            let mut pixels = Pixels {
                width: 320,
                height: 180,
                bgr: vec![0; 320 * 180 * 3],
            };
            // Move a distant, larger patch only during the interruption.
            let shift = step.clamp(7, 9) * 4;
            for y in 0..180 {
                for x in 0..320 {
                    let v = if (40 + step..80 + step).contains(&x) && (62..102).contains(&y) {
                        32 + 22 * (((x - step) / 5 + y / 5) % 2)
                    } else if (155 + shift..235 + shift).contains(&x) && (50..130).contains(&y) {
                        32 + 30 * (((x - shift) / 6 + y / 6) % 2)
                    } else {
                        9 + ((x / 5 * 37 + y / 4 * 13 + x / 5 * y / 4) % 16)
                    };
                    let i = (y * 320 + x) * 3;
                    pixels.bgr[i..i + 3].fill(v as u8);
                }
            }
            let now = start + Duration::from_millis(step as u64 * 33);
            let (spots, _) = tracker.update(&pixels, Rect::full(&pixels), now, step == 14);
            let spot = spots.iter().find(|h| active(h));
            if step < 3 || (14..17).contains(&step) {
                assert!(spot.is_none());
            } else {
                let h = spot.unwrap_or_else(|| panic!("missing step {step}"));
                assert!(h.position[0] < 0.35);
                if (8..=9).contains(&step) {
                    assert!(h.observed < now);
                } else {
                    assert_eq!(h.observed, now);
                }
            }
        }
    }

    #[test]
    #[ignore = "Reads 120 corrected BGR frames from stdin for a local comparison"]
    fn paired_flow() {
        let mut input = std::io::stdin().lock();
        let frames: Vec<_> = (0..120)
            .map(|_| {
                let mut bgr = vec![0; 640 * 360 * 3];
                input.read_exact(&mut bgr).unwrap();
                bgr
            })
            .collect();
        let start = Instant::now();
        for mode in ["live", "pan", "bright", "dim", "slow_dim", "dim_pan"] {
            let mut trackers = [Tracker::default(), Tracker::default()];
            let mut times = [Vec::new(), Vec::new()];
            let mut selections = [0; 2];
            let mut hits = [0; 2];
            let mut held = [0; 2];
            let mut starts = [0; 2];
            let mut was_active = [false; 2];
            for (i, source) in frames.iter().enumerate() {
                let j = i % 20;
                let live = mode == "live";
                let mut bgr = if live {
                    source.clone()
                } else {
                    frames[i - j].clone()
                };
                let slow = mode == "slow_dim";
                let left = 120 + if slow { 2 } else { 10 } * j;
                if !live {
                    for line in bgr.as_chunks_mut::<1920>().0 {
                        if !slow {
                            line.rotate_right(12 * j);
                        }
                    }
                    if !mode.ends_with("pan") {
                        for y in 0..80 {
                            let dest = ((140 + y) * 640 + left) * 3;
                            let src = ((128 + y) * 640 + 432) * 3;
                            bgr[dest..dest + 240].copy_from_slice(&frames[i - j][src..src + 240]);
                        }
                    }
                    if mode.contains("dim") {
                        for b in &mut bgr {
                            *b = (*b as u16 * 27 / 100) as u8;
                        }
                    } else {
                        for b in &mut bgr {
                            *b = b.saturating_mul(2).saturating_add(60);
                        }
                        for n in 0..55 {
                            let pos = ((n * 7919 + j * 1733 + n * j * 67) % 226000) * 3;
                            for k in 0..5 {
                                bgr[pos + 1920 * k..pos + 1920 * k + 15].fill(255);
                            }
                        }
                    }
                }
                let pixels = Pixels {
                    width: 640,
                    height: 360,
                    bgr,
                };
                let rect = Rect::full(&pixels);
                let now = start + Duration::from_millis(i as u64 * if live { 82 } else { 33 });
                let cut = !live && j == 0;
                for index in [i % 2, 1 - i % 2] {
                    let before = Instant::now();
                    let (spots, _) = if index == 0 {
                        trackers[index].regional_update(&pixels, rect, now, cut)
                    } else {
                        trackers[index].update(&pixels, rect, now, cut)
                    };
                    times[index].push(before.elapsed().as_secs_f64() * 1000.);
                    let on = spots.iter().any(active);
                    held[index] +=
                        usize::from(spots.iter().any(|h| active(h) && h.observed != now));
                    selections[index] += usize::from(on);
                    starts[index] += usize::from(on && !was_active[index]);
                    was_active[index] = on;
                    if matches!(mode, "bright" | "dim" | "slow_dim")
                        && spots.iter().any(|h| {
                            active(h)
                                && h.observed == now
                                && (left as f32..(left + 80) as f32)
                                    .contains(&(h.position[0] * 640.))
                                && (140.0..220.).contains(&(h.position[1] * 360.))
                        })
                    {
                        hits[index] += 1;
                    }
                }
            }
            let ms = times.map(|mut t| {
                t.sort_by(f64::total_cmp);
                [t[59], t[113], t[118]]
            });
            println!(
                "{mode} selections {selections:?} starts {starts:?} held {held:?} hits {hits:?} ms {ms:.3?}"
            );
        }
    }
}
