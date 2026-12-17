use super::image::Rect;
use crate::capture::Pixels;

#[derive(Default)]
pub(super) struct Pan {
    samples: Vec<(i32, i32, u8)>,
}

impl Pan {
    // Match a sparse background grid against the current crop. Capping the
    // residual limits the influence of a bright object crossing a sample.
    pub fn displacement(&mut self, pixels: &Pixels, rect: Rect) -> [f32; 2] {
        let w = rect.width as i32;
        let h = rect.height as i32;
        let luma = |x: i32, y: i32| {
            let i = ((rect.y + y as u32) * pixels.width + rect.x + x as u32) as usize * 3;
            let bgr = &pixels.bgr[i..i + 3];
            ((u16::from(bgr[0]) + 2 * u16::from(bgr[1]) + u16::from(bgr[2])) / 4) as u8
        };
        let rx = (w / 20).min(16);
        let ry = (h / 20).min(10);
        let error = |dx, dy| {
            self.samples
                .iter()
                .map(|&(x, y, old)| u32::from(luma(x + dx, y + dy).abs_diff(old).min(40)))
                .sum::<u32>()
        };
        let baseline = error(0, 0);
        let mut best = (baseline, 0, 0, 0);
        if baseline > self.samples.len() as u32 * 5 {
            for dy in -ry..=ry {
                for dx in -rx..=rx {
                    best = best.min((error(dx, dy), dx * dx + dy * dy, dx, dy));
                }
            }
        }
        self.samples.clear();
        for row in 0..10 {
            for col in 0..16 {
                let x = rx + (2 * col + 1) * (w - 2 * rx) / 32;
                let y = ry + (2 * row + 1) * (h - 2 * ry) / 20;
                self.samples.push((x, y, luma(x, y)));
            }
        }
        if best.0 * 2 < baseline {
            [best.2 as f32 / w as f32, best.3 as f32 / h as f32]
        } else {
            [0.; 2]
        }
    }
}
