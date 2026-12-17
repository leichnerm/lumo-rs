pub type Rgb = [f32; 3];

pub fn luminance([r, g, b]: Rgb) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub fn srgb_to_linear(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

pub fn oklab([r, g, b]: Rgb) -> Rgb {
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

pub fn display(lab: Rgb) -> Rgb {
    fn linear([l, a, b]: Rgb) -> Rgb {
        let lms = [
            l + 0.39633778 * a + 0.21580376 * b,
            l - 0.105561346 * a - 0.06385417 * b,
            l - 0.08948418 * a - 1.2914855 * b,
        ]
        .map(|v| v.powi(3));
        let [l, m, s] = lms;
        [
            4.0767417 * l - 3.3077116 * m + 0.23096994 * s,
            -1.268438 * l + 2.6097574 * m - 0.34131938 * s,
            -0.0041960863 * l - 0.7034186 * m + 1.7076147 * s,
        ]
    }
    let [l, a, b] = lab;
    let fits = |rgb: Rgb| rgb.iter().all(|v| (-0.00001..=1.00001).contains(v));
    let mut rgb = linear(lab);
    if !fits(rgb) {
        let mut low = 0.;
        let mut high = 1.;
        for _ in 0..12 {
            let mid = (low + high) / 2.;
            if fits(linear([l, a * mid, b * mid])) {
                low = mid;
            } else {
                high = mid;
            }
        }
        rgb = linear([l, a * low, b * low]);
    }
    rgb.map(linear_to_srgb)
}

pub fn linear_to_srgb(v: f32) -> f32 {
    let v = v.clamp(0., 1.);
    if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * v.powf(1. / 2.4) - 0.055
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_reference_colors_round_trip() {
        for rgb in [
            [1., 0., 0.],
            [0., 1., 0.],
            [0., 0., 1.],
            [0.2, 0.4, 0.6],
            [1.; 3],
            [0.; 3],
        ] {
            let result = display(oklab(rgb.map(srgb_to_linear)));
            for (got, expected) in result.into_iter().zip(rgb) {
                assert!((got - expected).abs() < 0.0001, "{result:?} != {rgb:?}");
            }
        }
        assert!(
            display([0.6, 1., -1.])
                .iter()
                .all(|v| (0. ..=1.).contains(v))
        );
    }
}
