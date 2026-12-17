use super::image::{Cell, Rgb, oklab};

pub(crate) const LIMIT: usize = 5;

// Each cell belongs to exactly one palette entry. Share the five possible weight vectors.
pub(crate) struct Affinity(u8);

impl Affinity {
    pub(crate) fn weights(&self) -> &'static [f32; LIMIT] {
        const WEIGHTS: [[f32; LIMIT]; LIMIT] = {
            let mut rows = [[0.; LIMIT]; LIMIT];
            let mut i = 0;
            while i < LIMIT {
                rows[i][i] = 1.;
                i += 1;
            }
            rows
        };
        &WEIGHTS[self.index()]
    }

    pub(crate) fn index(&self) -> usize {
        usize::from(self.0)
    }
}

impl serde::Serialize for Affinity {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.weights().serialize(serializer)
    }
}

const MERGE_DISTANCE_SQUARED: f32 = 0.0025;

#[derive(Clone, Copy, Default, serde::Serialize)]
pub struct Color {
    pub rgb: Rgb,
    pub weight: f32,
    #[serde(skip)]
    pub lab: Rgb,
}

fn distance(a: Rgb, b: Rgb) -> f32 {
    a.into_iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum()
}

fn closest(point: Rgb, centers: &[Rgb]) -> (usize, f32) {
    centers
        .iter()
        .enumerate()
        .map(|(i, &color)| (i, distance(point, color)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap()
}

fn centroids(points: impl Iterator<Item = (Rgb, usize, f32)>, count: usize) -> Vec<Color> {
    let mut colors = vec![Color::default(); count];
    for (point, index, weight) in points {
        let center = &mut colors[index];
        center.weight += weight;
        for (sum, component) in center.rgb.iter_mut().zip(point) {
            *sum += component * weight;
        }
    }
    for color in &mut colors {
        if color.weight > 0. {
            color.rgb = color.rgb.map(|component| component / color.weight);
        }
    }
    colors
}

pub fn cluster(
    cells: &[Cell],
    lab: &[Rgb],
    weights: &[f32],
    previous: &[Color],
) -> (Vec<Color>, Vec<Affinity>) {
    let first = centroids(
        lab.iter()
            .zip(weights)
            .map(|(&point, &weight)| (point, 0, weight)),
        1,
    );
    let mut centers = Vec::with_capacity(LIMIT);
    centers.push(first[0].rgb);
    // Adding a center can only decrease each cell's nearest distance.
    let mut nearest = vec![f32::INFINITY; lab.len()];
    while centers.len() < LIMIT {
        let newest = *centers.last().unwrap();
        let (point, error) = lab
            .iter()
            .zip(&mut nearest)
            .map(|(&point, error)| {
                *error = error.min(distance(point, newest));
                (point, *error)
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        if error < MERGE_DISTANCE_SQUARED {
            break;
        }
        centers.push(point);
    }
    for _ in 0..5 {
        let next: Vec<_> = centroids(
            lab.iter()
                .zip(weights)
                .map(|(&point, &weight)| (point, closest(point, &centers).0, weight)),
            centers.len(),
        )
        .into_iter()
        .filter(|center| center.weight > 0.)
        .map(|center| center.rgb)
        .collect();
        if next == centers {
            break;
        }
        centers = next;
    }
    let mut merged = Vec::new();
    for center in centers {
        if merged
            .iter()
            .all(|&other| distance(center, other) >= MERGE_DISTANCE_SQUARED)
        {
            merged.push(center);
        }
    }
    let mut colors = centroids(
        cells
            .iter()
            .zip(lab)
            .zip(weights)
            .map(|((cell, &point), &weight)| (cell.rgb, closest(point, &merged).0, weight)),
        merged.len(),
    );
    colors.retain(|color| color.weight > 0.);
    for color in &mut colors {
        color.lab = oklab(color.rgb);
    }
    colors.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    let mut ordered = Vec::with_capacity(colors.len());
    for color in previous {
        if colors.is_empty() {
            break;
        }
        let (index, error) = colors
            .iter()
            .enumerate()
            .map(|(i, next)| (i, distance(color.lab, next.lab)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        if error <= 0.04 {
            ordered.push(colors.remove(index));
        }
    }
    ordered.extend(colors);
    let centers: Vec<_> = ordered.iter().map(|color| color.lab).collect();
    let affinity = lab
        .iter()
        .map(|&point| Affinity(closest(point, &centers).0 as u8))
        .collect();
    (ordered, affinity)
}
