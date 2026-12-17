use std::arch::aarch64::*;

#[inline]
fn gather(pixels: &[[u8; 3]; 4], channel: usize, table: &[f32; 256]) -> float32x4_t {
    let values = pixels.map(|p| table[p[channel] as usize]);
    // SAFETY: values contains exactly four contiguous floats.
    unsafe { vld1q_f32(values.as_ptr()) }
}

pub(super) fn correct<'a>(
    pixels: &'a mut [[u8; 3]],
    table: &[[f32; 256]; 3],
    saturation: f32,
) -> &'a mut [[u8; 3]] {
    let (blocks, tail) = pixels.as_chunks_mut::<8>();
    for block in blocks {
        let halves = block.as_chunks::<4>().0;
        let (lo, hi) = (&halves[0], &halves[1]);
        // SAFETY: this module only builds with NEON enabled.
        let process = |p| unsafe {
            let b = gather(p, 0, &table[0]);
            let g = gather(p, 1, &table[1]);
            let r = gather(p, 2, &table[2]);
            let gray = vaddq_f32(
                vaddq_f32(vmulq_n_f32(r, 0.2126), vmulq_n_f32(g, 0.7152)),
                vmulq_n_f32(b, 0.0722),
            );
            [b, g, r].map(|v| {
                let adjusted = vaddq_f32(gray, vmulq_n_f32(vsubq_f32(v, gray), saturation));
                // Unsigned conversion saturates negative values to zero.
                vmovn_u32(vcvtaq_u32_f32(vmulq_n_f32(
                    vminq_f32(adjusted, vdupq_n_f32(1.)),
                    255.,
                )))
            })
        };
        let first = process(lo);
        let second = process(hi);
        // SAFETY: NEON is enabled and each value is in 0..=255.
        let bytes = |i: usize| unsafe { vmovn_u16(vcombine_u16(first[i], second[i])) };
        // SAFETY: block is eight writable packed BGR triples.
        unsafe {
            vst3_u8(
                block.as_mut_ptr().cast(),
                uint8x8x3_t(bytes(0), bytes(1), bytes(2)),
            )
        };
    }
    tail
}

#[inline]
pub(super) fn accumulate<'a>(
    pixels: &'a [[u8; 3]],
    transfer: &[f32; 256],
    rgb: &mut [f32; 3],
    chroma: &mut f32,
) -> &'a [[u8; 3]] {
    let (blocks, tail) = pixels.as_chunks::<4>();
    for p in blocks {
        let r = gather(p, 2, transfer);
        let g = gather(p, 1, transfer);
        let b = gather(p, 0, transfer);
        // SAFETY: this module only builds with NEON enabled.
        let c = unsafe {
            let max = vmaxq_f32(r, vmaxq_f32(g, b));
            let min = vminq_f32(r, vminq_f32(g, b));
            vdivq_f32(vsubq_f32(max, min), vmaxq_f32(max, vdupq_n_f32(1e-6)))
        };
        let lanes = [r, g, b, c].map(|v| {
            let mut values = [0.; 4];
            // SAFETY: the destination holds all four lanes.
            unsafe { vst1q_f32(values.as_mut_ptr(), v) };
            values
        });
        // Preserve the scalar summation order, including across rows.
        for (sum, values) in rgb.iter_mut().chain([&mut *chroma]).zip(lanes) {
            for value in values {
                *sum += value;
            }
        }
    }
    tail
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vision::image::{accumulate_scalar, correct_scalar, srgb_to_linear};

    #[test]
    fn matches_scalar_for_every_tail_and_clipped_colors() {
        let transfer = std::array::from_fn(|i| srgb_to_linear(i as f32 / 255.));
        let table = [
            transfer,
            std::array::from_fn(|i| i as f32 / 255.),
            std::array::from_fn(|i| (i as f32 / 255.).sqrt()),
        ];
        let mut state = 42u32;
        let mut pixels: Vec<[u8; 3]> = (0..4096)
            .map(|_| {
                std::array::from_fn(|_| {
                    state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                    (state >> 24) as u8
                })
            })
            .collect();
        pixels[..4].copy_from_slice(&[[0; 3], [255; 3], [255, 0, 0], [0, 255, 0]]);
        for len in (0..16).chain(4089..=4096) {
            let input = &pixels[..len];
            for saturation in [0., 0.85, 1., 2.] {
                let mut expected = input.to_vec();
                correct_scalar(&mut expected, &table, saturation);
                let mut actual = input.to_vec();
                let tail = correct(&mut actual, &table, saturation);
                correct_scalar(tail, &table, saturation);
                assert_eq!(actual, expected);
            }
            let mut rgb = [0.125, 0.25, 0.5];
            let mut chroma = 0.75;
            let (mut reference, mut sum) = (rgb, chroma);
            accumulate_scalar(input, &transfer, &mut reference, &mut sum);
            let tail = accumulate(input, &transfer, &mut rgb, &mut chroma);
            accumulate_scalar(tail, &transfer, &mut rgb, &mut chroma);
            assert_eq!(rgb.map(f32::to_bits), reference.map(f32::to_bits));
            assert_eq!(chroma.to_bits(), sum.to_bits());
        }
    }
}
