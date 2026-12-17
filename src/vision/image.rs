use crate::{
    capture::{Pixels, native},
    config::{Calibration, Correction},
};

pub(crate) use crate::color::{Rgb, luminance, oklab, srgb_to_linear};

pub fn matrix(calibration: &Calibration, input: [u32; 2], output: [u32; 2]) -> Option<[f64; 9]> {
    let mut result = native::transform(calibration.corners)?;
    let inset = calibration.inset;
    let extent = 1. - 2. * inset;
    let axis = |size| {
        if size == 1 {
            (0., 0.5)
        } else {
            (extent / f64::from(size - 1), inset)
        }
    };
    let (sx, tx) = axis(output[0]);
    let (sy, ty) = axis(output[1]);
    for (row, input_scale) in result.as_chunks_mut::<3>().0.iter_mut().zip([
        f64::from(input[0] - 1),
        f64::from(input[1] - 1),
        1.,
    ]) {
        row[2] = (row[0] * tx + row[1] * ty + row[2]) * input_scale;
        row[0] *= sx * input_scale;
        row[1] *= sy * input_scale;
    }
    Some(result)
}

pub(crate) fn correct_channel(value: f32, rgb: usize, correction: &Correction) -> f32 {
    let value = if let Some(profile) = &correction.profile {
        let knots = &profile.knots;
        let i = knots
            .partition_point(|k| k[rgb] < value)
            .clamp(1, knots.len() - 1);
        let (a, b) = (knots[i - 1], knots[i]);
        (a[3] + (value - a[rgb]) * (b[3] - a[3]) / (b[rgb] - a[rgb])).clamp(0., 1.)
    } else {
        value
    };
    let value = (value - correction.black_level).max(0.)
        * correction.gains[rgb]
        * correction.white_balance[rgb];
    ((value - 0.5) * correction.contrast + 0.5)
        .clamp(0., 1.)
        .powf(1. / correction.gamma)
}

// Tetrahedral interpolation. Equal channels follow the cube diagonal, whose
// offsets are zero so the LUT cannot tint an already neutral gray.
pub(crate) fn apply_lut(pixel: &mut [u8; 3], lut: &crate::config::ColorLut) {
    let [b, g, r] = *pixel;
    let [x, y, z] = [r, g, b].map(usize::from);
    let base = x / 64 + 5 * (y / 64) + 25 * (z / 64);
    let fraction = |v: usize| {
        if v >= 192 {
            (v - 192) as f32 / 63.
        } else {
            (v % 64) as f32 / 64.
        }
    };
    let mut axes = [(fraction(x), 1), (fraction(y), 5), (fraction(z), 25)];
    for (a, b) in [(0, 1), (1, 2), (0, 1)] {
        if axes[a].0 < axes[b].0 {
            axes.swap(a, b);
        }
    }
    let [(a, i), (b, j), (c, _)] = axes;
    let nodes = &lut.offsets;
    for (ch, byte) in pixel.iter_mut().rev().enumerate() {
        let delta = (1. - a) * nodes[base][ch] as f32
            + (a - b) * nodes[base + i][ch] as f32
            + (b - c) * nodes[base + i + j][ch] as f32
            + c * nodes[base + 31][ch] as f32;
        *byte = (*byte as f32 + delta).round().clamp(0., 255.) as u8;
    }
}

pub fn correct(mut pixels: Pixels, correction: &Correction) -> Pixels {
    correct_base(&mut pixels, correction);
    if let Some(lut) = &correction.lut
        && lut.enabled
    {
        for pixel in pixels.bgr.as_chunks_mut::<3>().0 {
            apply_lut(pixel, lut);
        }
    }
    pixels
}

fn correct_base(pixels: &mut Pixels, correction: &Correction) {
    if *correction == Correction::default() {
        return;
    }
    let table: [[f32; 256]; 3] = std::array::from_fn(|bgr| {
        let rgb = 2 - bgr;
        std::array::from_fn(|value| correct_channel(value as f32 / 255., rgb, correction))
    });
    let triples = pixels.bgr.as_chunks_mut::<3>().0;
    if let Some(profile) = &correction.profile {
        for pixel in triples {
            let [b, g, r] = std::array::from_fn(|i| table[i][pixel[i] as usize]);
            // Suppress small chroma differences near black, preserving vivid dark colors.
            let spread = r.max(g).max(b) - r.min(g).min(b);
            let weight = ((spread * 255. - 3.) / 7. + r.max(g).max(b) * 3.).clamp(0., 1.);
            let mixed = std::array::from_fn(|i| {
                let [x, y] = profile.mix[i];
                [r, g, b][i] + x * (r - g) + y * (b - g)
            });
            let gray = luminance(mixed);
            for (byte, v) in pixel.iter_mut().rev().zip(mixed) {
                *byte = ((gray + (v - gray) * weight * correction.saturation).clamp(0., 1.) * 255.)
                    .round() as u8;
            }
        }
        return;
    }
    apply_channels(triples, &table, correction.saturation);
}

pub fn adjust(pixels: &mut Pixels, brightness: f32, saturation: f32) {
    let channel = std::array::from_fn(|value| value as f32 / 255. * brightness);
    apply_channels(pixels.bgr.as_chunks_mut::<3>().0, &[channel; 3], saturation);
}

fn apply_channels(triples: &mut [[u8; 3]], table: &[[f32; 256]; 3], saturation: f32) {
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    let triples = neon::correct(triples, table, saturation);
    correct_scalar(triples, table, saturation);
}

fn correct_scalar(triples: &mut [[u8; 3]], table: &[[f32; 256]; 3], saturation: f32) {
    for pixel in triples {
        let [b, g, r] = std::array::from_fn(|channel| table[channel][pixel[channel] as usize]);
        let gray = luminance([r, g, b]);
        for (byte, value) in pixel.iter_mut().zip([b, g, r]) {
            *byte = ((gray + (value - gray) * saturation).clamp(0., 1.) * 255.).round() as u8;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn full(pixels: &Pixels) -> Self {
        Self {
            x: 0,
            y: 0,
            width: pixels.width,
            height: pixels.height,
        }
    }
}

/// A dark interior supplies no evidence. Require opposing bands so a dark
/// edge of a gradient or a single black color bar does not crop the picture.
pub fn bar_candidate(pixels: &Pixels, grid: [u32; 2]) -> Option<Rect> {
    let mut rect = Rect::full(pixels);
    for horizontal in [true, false] {
        let (long, short, min_active) = if horizontal {
            (pixels.width, pixels.height, grid[1])
        } else {
            (pixels.height, pixels.width, grid[0])
        };
        let dark_range = |line: u32| {
            (0..long).all(|offset| {
                let (x, y) = if horizontal {
                    (offset, line)
                } else {
                    (line, offset)
                };
                let idx = ((y * pixels.width + x) * 3) as usize;
                pixels.bgr[idx..idx + 3].iter().all(|&value| value <= 20)
            })
        };
        let limit = (short / 3).min((short - min_active) / 2);
        let start = (0..limit).take_while(|&line| dark_range(line)).count() as u32;
        let end = (0..limit)
            .take_while(|&line| dark_range(short - 1 - line))
            .count() as u32;
        if start > 0
            && end > 0
            && start.abs_diff(end) <= (short / 40).max(2)
            && !dark_range(start)
            && !dark_range(short - 1 - end)
        {
            if horizontal {
                rect.y = start;
                rect.height -= start + end;
            } else {
                rect.x = start;
                rect.width -= start + end;
            }
        }
    }
    let bright = pixels
        .bgr
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|pixel| luminance([pixel[2] as f32, pixel[1] as f32, pixel[0] as f32]) >= 40.)
        .take((pixels.width * pixels.height / 50).max(1) as usize)
        .count();
    (bright >= (pixels.width * pixels.height / 50).max(1) as usize).then_some(rect)
}

#[derive(serde::Serialize)]
pub struct Cell {
    pub rgb: Rgb,
    pub luminance: f32,
}

pub fn spatial(
    pixels: &Pixels,
    rect: Rect,
    [cols, rows]: [u32; 2],
) -> (Vec<Cell>, Vec<f32>, f32, f32) {
    static TRANSFER: std::sync::LazyLock<[f32; 256]> =
        std::sync::LazyLock::new(|| std::array::from_fn(|n| srgb_to_linear(n as f32 / 255.)));
    let transfer = &*TRANSFER;
    let mut cells = Vec::with_capacity((cols * rows) as usize);
    let mut weights = Vec::with_capacity(cells.capacity());
    let mut brightness = 0.;
    let mut saturation = 0.;
    let area = (rect.width * rect.height) as f32;
    for row in 0..rows {
        let y0 = rect.y + row * rect.height / rows;
        let y1 = rect.y + (row + 1) * rect.height / rows;
        for col in 0..cols {
            let x0 = rect.x + col * rect.width / cols;
            let x1 = rect.x + (col + 1) * rect.width / cols;
            let mut rgb = [0.; 3];
            let mut chroma = 0.;
            for y in y0..y1 {
                let start = ((y * pixels.width + x0) * 3) as usize;
                let end = start + ((x1 - x0) * 3) as usize;
                let triples = pixels.bgr[start..end].as_chunks::<3>().0;
                #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
                let triples = neon::accumulate(triples, transfer, &mut rgb, &mut chroma);
                accumulate_scalar(triples, transfer, &mut rgb, &mut chroma);
            }
            let count = ((x1 - x0) * (y1 - y0)) as f32;
            let weight = count / area;
            let rgb = rgb.map(|channel| channel / count);
            let luminance = luminance(rgb);
            cells.push(Cell { rgb, luminance });
            weights.push(weight);
            brightness += weight * luminance;
            saturation += chroma / area;
        }
    }
    (
        cells,
        weights,
        brightness.clamp(0., 1.),
        saturation.clamp(0., 1.),
    )
}

#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
mod neon;

#[inline]
fn accumulate_scalar(
    triples: &[[u8; 3]],
    transfer: &[f32; 256],
    rgb: &mut [f32; 3],
    chroma: &mut f32,
) {
    for bgr in triples {
        let r = transfer[bgr[2] as usize];
        let g = transfer[bgr[1] as usize];
        let b = transfer[bgr[0] as usize];
        rgb[0] += r;
        rgb[1] += g;
        rgb[2] += b;
        let max = r.max(g).max(b);
        *chroma += (max - r.min(g).min(b)) / max.max(1e-6);
    }
}
