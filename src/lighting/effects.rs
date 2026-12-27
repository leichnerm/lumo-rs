use std::time::Instant;

use crate::{
    color::Rgb,
    config::{Mapping, PointLight, Settings},
    vision::SceneState,
};

// Keep the strongest local event so simultaneous particles retain their own hue.
pub(super) fn accent(
    scene: &SceneState,
    settings: &Settings,
    light: &PointLight,
    now: Instant,
) -> Option<(f32, Rgb)> {
    let room = &settings.room;
    let [x, y, z] = light.position.map(|n| n as f32);
    let [width, height, depth] = room.size.map(|n| n as f32);
    let [tx, ty, tz] = room.tv.center.map(|n| n as f32);
    let [w, h] = scene.rectified_size.map(|n| n as f32);
    let rect = scene.active;
    let mut best = None;
    // Do not dim a continuously observed highlight between video frames.
    let hold = (scene.frame_interval.as_secs_f32() * 1.25).min(0.25);
    let allowed = |[u, v]: [f32; 2]| {
        let sx = (rect.x as f32 + u * rect.width as f32) / w;
        let sy = (rect.y as f32 + v * rect.height as f32) / h;
        if let Mapping::Custom {
            rect: [left, top, right, bottom],
        } = light.mapping
            && (!(left..=right).contains(&f64::from(sx))
                || !(top..=bottom).contains(&f64::from(sy)))
        {
            return None;
        }
        Some([sx, sy])
    };
    for source in &scene.sources {
        let [u, v] = source.position;
        if allowed(source.position).is_none() {
            continue;
        }
        let age = now.saturating_duration_since(source.observed).as_secs_f32();
        let dx = x + tx - u * width;
        let dy = y + ty - (1. - v) * height;
        let distance = dx.hypot(dy).hypot(z);
        let envelope = if source.wave {
            // A thin advancing shell with a longer tail behind the front.
            let lag = age - distance / 8.;
            if lag < 0. {
                0.
            } else {
                (lag / 0.04).min(1.) * (-(lag - 0.04).max(0.) / 0.13).exp() / (1. + 0.16 * distance)
            }
        } else {
            (1. - age / 0.15).max(0.) * (-0.5 * (dx * dx + 0.35 * dy * dy + 0.12 * z * z)).exp()
        };
        let strength = source.strength * envelope;
        if strength > 0.001 && best.is_none_or(|(peak, _)| strength > peak) {
            best = Some((strength, source.rgb));
        }
    }
    for spot in &scene.highlights {
        let age = now.saturating_duration_since(spot.observed).as_secs_f32();
        let [u, v] = spot.position;
        let Some([sx, sy]) = allowed(spot.position) else {
            continue;
        };
        let strength = if spot.velocity != 0. || spot.velocity_y != 0. {
            // Extend the front wall onto the sides, ceiling or floor at the first edge crossed.
            let dt = if spot.exited { age } else { 0. };
            let px = u + dt * spot.velocity;
            let py = v + dt * spot.velocity_y;
            let source_x = px.clamp(0., 1.) * width - tx;
            let source_y = (1. - py.clamp(0., 1.)) * height - ty;
            let overflow_x = (px - px.clamp(0., 1.)) * width;
            let overflow_y = (py - py.clamp(0., 1.)) * height;
            let source_z = 3. * overflow_x.hypot(overflow_y);
            let distance = (x - source_x).hypot(z - source_z);
            let vertical = y - source_y;
            let fade = if spot.exited {
                (1. - age / 0.65).max(0.)
            } else {
                (1. - (age - hold).max(0.) / 0.12).max(0.)
            };
            fade * (-0.5 * ((distance / 0.78).powi(2) + vertical.powi(2))).exp()
        } else {
            let Some(onset) = spot.onset else {
                continue;
            };
            let elapsed = now.saturating_duration_since(onset).as_secs_f32();
            if elapsed >= 0.18 {
                continue;
            }
            // Project the upper part of the picture deeper into the room.
            let dx = ((x + tx) / width - sx) / 0.22;
            let dz = ((z + tz) / depth - (1. - sy)) / 0.36;
            let dy = ((y + ty) / height - (1. - sy)) / 0.65;
            (1. - elapsed / 0.18) * (-0.5 * (dx * dx + dz * dz + dy * dy)).exp()
        };
        if strength > 0.001 && best.is_none_or(|(peak, _)| strength > peak) {
            best = Some((strength, spot.rgb));
        }
    }
    best
}
