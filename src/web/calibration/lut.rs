use super::*;

const CHECKS: [[u8; 3]; 19] = [
    [18; 3],
    [48; 3],
    [112; 3],
    [208; 3],
    [32, 96, 224],
    [224, 96, 32],
    [96, 224, 32],
    [224, 32, 96],
    [32, 224, 96],
    [96, 32, 224],
    [160, 96, 224],
    [224, 160, 96],
    [96, 224, 160],
    [160, 224, 96],
    [96, 160, 224],
    [224, 96, 160],
    [24, 24, 80],
    [80, 24, 24],
    [24, 80, 24],
];

fn target(i: usize) -> [u8; 3] {
    if i >= 125 {
        return CHECKS[i - 125];
    }
    [i % 5, i / 5 % 5, i / 25].map(|j| GRAY[j][0])
}

// Permute the 16 x 9 chart so each region spans different intensities.
pub(super) fn cell(index: usize) -> usize {
    index * 53 % 144
}
pub(super) fn draw(index: usize) -> [u8; 3] {
    target(cell(index))
}

type Grid = [[f32; 3]; 144];

fn sample(pixels: &Pixels) -> Grid {
    let mut grid = [[0.; 3]; 144];
    for index in 0..144 {
        let x = index % 16 * 20 + 5;
        let y = index / 16 * 20 + 5;
        let rgb = &mut grid[cell(index)];
        for row in y..y + 10 {
            for col in x..x + 10 {
                for (c, sum) in rgb.iter_mut().enumerate() {
                    *sum += pixels.bgr[(row * 320 + col) * 3 + 2 - c] as f32;
                }
            }
        }
        *rgb = rgb.map(|v| v / 25500.);
    }
    grid
}

fn rows(grid: &Grid, correction: &Correction) -> Vec<Patch> {
    let patches: Vec<_> = grid
        .iter()
        .enumerate()
        .map(|(i, &rgb)| (rgb, target(i)))
        .collect();
    report(correction, &patches)
}

fn fit_grid(grid: &Grid, correction: &mut Correction) -> (f32, f32) {
    let before = rows(grid, correction);
    let offsets = before[..125]
        .iter()
        .enumerate()
        .map(|(i, [target, _, actual])| {
            if i % 31 == 0 {
                return [0; 3];
            }
            std::array::from_fn(|c| (target[c] as i16 - actual[c] as i16).clamp(-48, 48) as i8)
        })
        .collect();
    correction.lut = Some(config::ColorLut {
        enabled: true,
        offsets,
    });
    let after = rows(grid, correction);
    let baseline = error(&before[125..]);
    let candidate = error(&after[125..]);
    if let Some(lut) = &mut correction.lut {
        lut.enabled = candidate < baseline && error(&after[..125]) <= error(&before[..125]);
    }
    (baseline * 255., candidate * 255.)
}

pub(super) async fn calibrate(
    app: &App,
    revision: u64,
    trial: &mut Trial,
) -> Result<(f32, f32), ApiError> {
    let geometry = trial.calibration.clone();
    let mut total = [[0.; 3]; 144];
    let mut count = 0;
    let (_, grid) = observe(
        app,
        revision,
        Stage::Lut,
        Some(trial.generation),
        "3D LUT chart missing or inaccurate. Reload the TV player and check alignment.",
        move |frame| {
            let grid = sample(&rectified(frame, &geometry)?);
            if error(&rows(&grid, &geometry.correction)) > 0.16 {
                count = 0;
                total = [[0.; 3]; 144];
                return None;
            }
            for (sum, value) in total.as_flattened_mut().iter_mut().zip(grid.as_flattened()) {
                *sum += value / 5.;
            }
            count += 1;
            (count == 5).then_some(total)
        },
    )
    .await?;
    let correction = &mut trial.calibration.correction;
    let scores = fit_grid(&grid, correction);
    let patches: Vec<_> = trial
        .patches
        .iter()
        .map(|[target, raw, _]| (raw.map(|v| v as f32 / 255.), *target))
        .collect();
    trial.patches = report(correction, &patches);
    Ok(scores)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grid_matches_target_and_identity_stays_disabled() {
        let geometry = config::Settings::default().calibration;
        let matrix = image::matrix(&geometry, [640, 360], [320, 180]).unwrap();
        let grid =
            sample(&native::warp(&super::super::draw(LUT_FRAME), [320, 180], &matrix).unwrap());
        for (i, pixel) in grid.iter().enumerate() {
            assert_eq!(pixel.map(|v| (v * 255.).round() as u8), target(i));
        }
        let mut correction = Correction::default();
        assert_eq!(fit_grid(&grid, &mut correction), (0., 0.));
        assert!(!correction.lut.unwrap().enabled);
    }

    #[test]
    fn nonlinear_cast_improves_on_check_colors_and_preserves_gray() {
        let grid = std::array::from_fn(|i| {
            let [r, g, b] = target(i).map(|v| v as f32 / 255.);
            [r + 0.12 * (1. - r) * g * (1. - b), g, b]
        });
        let mut settings = config::Settings::default();
        let correction = &mut settings.calibration.correction;
        let (before, after) = fit_grid(&grid, correction);
        assert!(after < before, "{before} -> {after}");
        assert!(correction.lut.as_ref().unwrap().enabled);
        let saved = serde_json::to_string(&settings).unwrap();
        let mut restored: config::Settings = serde_json::from_str(&saved).unwrap();
        restored.validate().unwrap();
        let lut = restored.calibration.correction.lut.as_mut().unwrap();
        for v in 0..=255 {
            let mut pixel = [v; 3];
            image::apply_lut(&mut pixel, lut);
            assert_eq!(pixel, [v; 3]);
        }
        lut.enabled = false;
        assert_eq!(
            error(&rows(&grid, &restored.calibration.correction)[125..]) * 255.,
            before
        );
        restored
            .calibration
            .correction
            .lut
            .as_mut()
            .unwrap()
            .offsets
            .pop();
        assert!(restored.validate().is_err());
    }
}
