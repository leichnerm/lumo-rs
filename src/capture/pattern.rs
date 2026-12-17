use crate::config::Pattern;

use super::Pixels;

pub fn draw(pattern: Pattern, width: u32, height: u32, seed: u64, index: u64) -> Pixels {
    let tick = index.wrapping_add(seed);
    if matches!(
        pattern,
        Pattern::Confetti
            | Pattern::Comet
            | Pattern::DiagonalComet
            | Pattern::Explosion
            | Pattern::Firelight
    ) {
        return particles(pattern, width, height, tick);
    }
    let mut bgr = Vec::with_capacity(width as usize * height as usize * 3);
    let bars = [
        [255, 255, 255],
        [255, 255, 0],
        [0, 255, 255],
        [0, 255, 0],
        [255, 0, 255],
        [255, 0, 0],
        [0, 0, 255],
        [0, 0, 0],
    ];
    let hue = tick % 360;
    let secondary = ((60 - (hue as i64 % 120 - 60).unsigned_abs()) * 255 / 60) as u8;
    let cycle = match hue / 60 {
        0 => [255, secondary, 0],
        1 => [secondary, 255, 0],
        2 => [0, 255, secondary],
        3 => [0, secondary, 255],
        4 => [secondary, 0, 255],
        _ => [255, 0, secondary],
    };
    for y in 0..height {
        for x in 0..width {
            let [r, g, b] = match pattern {
                Pattern::Confetti
                | Pattern::Comet
                | Pattern::DiagonalComet
                | Pattern::Explosion
                | Pattern::Firelight => unreachable!(),
                Pattern::Panorama => {
                    let shifted = (x + width - (tick % 40) as u32 * width / 40) % width;
                    let tile = shifted * 32 / width + 37 * (y * 18 / height);
                    let shade = (tile.wrapping_mul(2654435761) >> 25) as u8;
                    if (shifted % (width / 4).max(1)).abs_diff(width / 8) < (width / 80).max(1)
                        && y.abs_diff(height / 2) < (height / 40).max(1)
                    {
                        [255, 213, 110]
                    } else {
                        [shade / 2 + 20, shade + 25, shade + 50]
                    }
                }
                Pattern::SolidColor => [230, 82, 44],
                Pattern::ColorBars => bars[(x * 8 / width) as usize],
                Pattern::Gradient => [
                    (x * 255 / (width - 1).max(1)) as u8,
                    (y * 255 / (height - 1).max(1)) as u8,
                    96,
                ],
                Pattern::MovingObject
                    if x.abs_diff((tick * 4 % u64::from(width)) as u32) < width / 10
                        && y.abs_diff(height / 2) < height / 8 =>
                {
                    [255, 175, 50]
                }
                Pattern::MovingObject => [12, 21, 40],
                Pattern::ColorCycle => cycle,
                Pattern::Lightning
                    if tick % 180 == 120
                        || (tick % 180 == 60 && x < width / 3 && y < height / 2) =>
                {
                    [255; 3]
                }
                Pattern::Lightning => [21, 28, 48],
                Pattern::SceneCuts if (tick / 90).is_multiple_of(2) => [18, 30, 60],
                Pattern::SceneCuts => [245, 220, 155],
                Pattern::Letterbox if tick % 240 >= 120 && tick % 240 < 150 => [0; 3],
                Pattern::Letterbox
                    if tick % 240 < 180 && (y < height / 8 || y >= height - height / 8) =>
                {
                    [0; 3]
                }
                Pattern::Letterbox => bars[(x * 8 / width) as usize],
            };
            bgr.extend_from_slice(&[b, g, r]);
        }
    }
    Pixels { width, height, bgr }
}

fn particles(pattern: Pattern, width: u32, height: u32, tick: u64) -> Pixels {
    let mut bgr = [36, 17, 10].repeat((width * height) as usize);
    let mut disc = |u: f32, v: f32, radius: f32, rgb: [u8; 3]| {
        let cx = (u * width as f32) as i32;
        let cy = (v * height as f32) as i32;
        let r = (radius * height as f32).round().max(1.) as i32;
        for y in (cy - r).max(0)..=(cy + r).min(height as i32 - 1) {
            for x in (cx - r).max(0)..=(cx + r).min(width as i32 - 1) {
                if (x - cx).pow(2) + (y - cy).pow(2) <= r * r {
                    let i = (y as usize * width as usize + x as usize) * 3;
                    bgr[i..i + 3].copy_from_slice(&[rgb[2], rgb[1], rgb[0]]);
                }
            }
        }
    };
    if pattern == Pattern::Explosion {
        let x = if tick % 150 < 75 { 0.26 } else { 0.74 };
        let age = tick % 75;
        if (12..=16).contains(&age) {
            let r = [0.09, 0.15, 0.21, 0.22, 0.16][age as usize - 12];
            disc(x, 0.5, r, [255, 158, 36]);
            disc(x, 0.5, r * 0.65, [255, 233, 125]);
        } else if (17..32).contains(&age) {
            disc(x, 0.5, 0.18, [150 - (age as u8 - 17) * 9, 44, 13]);
        }
    } else if pattern == Pattern::Firelight {
        for (x, phase) in [(0.23, 0.), (0.77, 2.4)] {
            let t = (tick % 300) as f32 * std::f32::consts::TAU / 300.;
            let heat = 0.5 + 0.32 * (t * 26. + phase).sin() + 0.18 * (t * 43. - phase).sin();
            let color = [(142. + heat * 108.) as u8, (48. + heat * 100.) as u8, 24];
            disc(x, 0.68, 0.15, [112, 42, 17]);
            for i in -1..=1 {
                let offset = i as f32;
                disc(
                    x + offset * 0.04,
                    0.68 + offset.abs() * 0.04 - heat * 0.09,
                    0.085,
                    color,
                );
            }
            disc(x, 0.72, 0.055, [246, 164, 52]);
        }
    } else if pattern != Pattern::Confetti {
        let t = (tick % 72) as f32 / 36. - 0.1;
        let (x, y, dx, dy) = match pattern {
            Pattern::DiagonalComet if tick % 144 < 72 => (0.25 + 0.5 * t, 1. - t, 0.5, -1.),
            Pattern::DiagonalComet => (0.75 - 0.5 * t, t, -0.5, 1.),
            _ => (t, 0.48, 1., 0.),
        };
        for i in (1..=14).rev() {
            let fade = 15 - i;
            disc(
                x - dx * i as f32 * 0.012,
                y - dy * i as f32 * 0.012,
                fade as f32 * 0.002,
                [fade * 3, fade * 9, fade * 14],
            );
        }
        disc(x, y, 0.038, [94, 225, 255]);
    } else {
        let colors = [
            [255, 76, 105],
            [45, 245, 255],
            [255, 210, 45],
            [185, 90, 255],
            [75, 255, 123],
        ];
        for age in 0..6 {
            let id = (tick % 300 + 300 - age) % 300;
            let x = (id * 137 % 293) as f32 / 293.;
            let y = (id * 73 % 181) as f32 / 220. + age as f32 * 0.018;
            disc(x, y, 0.014, colors[id as usize % colors.len()]);
        }
    }
    Pixels { width, height, bgr }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(pattern: Pattern, frame: u64, x: usize, y: usize) -> [u8; 3] {
        let pixels = draw(pattern, 80, 48, 0, frame);
        let offset = (y * 80 + x) * 3;
        pixels.bgr[offset..offset + 3].try_into().unwrap()
    }

    #[test]
    fn fixtures_have_expected_spatial_and_temporal_reference_points() {
        use Pattern::*;
        assert_eq!(pixel(SolidColor, 0, 0, 0), pixel(SolidColor, 30, 79, 47));
        assert_eq!(pixel(ColorBars, 0, 51, 0), [0, 0, 255]);
        assert_eq!(pixel(Gradient, 0, 79, 47), [96, 255, 255]);
        assert_ne!(pixel(MovingObject, 0, 0, 24), pixel(MovingObject, 5, 0, 24));
        assert_eq!(pixel(ColorCycle, 0, 0, 0), pixel(ColorCycle, 360, 0, 0));
        assert_ne!(pixel(ColorCycle, 0, 0, 0), pixel(ColorCycle, 60, 0, 0));
        assert_eq!(pixel(Lightning, 60, 0, 0), [255; 3]);
        assert_ne!(pixel(Lightning, 60, 79, 47), [255; 3]);
        assert_eq!(pixel(Lightning, 120, 79, 47), [255; 3]);
        assert_ne!(pixel(SceneCuts, 89, 0, 0), pixel(SceneCuts, 90, 0, 0));
        assert_eq!(pixel(SceneCuts, 90, 0, 0), pixel(SceneCuts, 179, 0, 0));
        assert_eq!(pixel(Letterbox, 0, 0, 0), [0; 3]);
        assert_eq!(pixel(Letterbox, 130, 0, 24), [0; 3]);
        assert_eq!(pixel(Letterbox, 190, 0, 0), [255; 3]);
        assert_eq!(draw(Gradient, 80, 48, 99, 12).bgr.len(), 80 * 48 * 3);
    }
}
