use crate::{
    config::{Mapping, PointLight},
    vision::{Rect, SceneState},
};

#[derive(PartialEq)]
pub struct MapKey {
    grid: [u32; 2],
    size: [u32; 2],
    active: Rect,
    diagonal: f64,
    position: [f64; 3],
    mapping: Mapping,
    ambient: Option<f64>,
    radius: Option<f64>,
}

impl MapKey {
    pub fn new(scene: &SceneState, diagonal: f64, light: &PointLight) -> Self {
        Self {
            grid: scene.grid,
            size: scene.rectified_size,
            active: scene.active,
            diagonal,
            position: light.position,
            mapping: light.mapping.clone(),
            ambient: light.overrides.ambient,
            radius: light.overrides.radius,
        }
    }

    pub fn weights(&self) -> Vec<f32> {
        if matches!(self.mapping, Mapping::Fixed { .. }) {
            return Vec::new();
        }
        let [cols, rows] = self.grid;
        let [x, y, z] = self.position;
        let aspect = 16. / 9_f64;
        let height = 0.0254 * self.diagonal / (1. + aspect * aspect).sqrt();
        let width = height * aspect;
        let (mut u, mut v) = (
            (0.5 + x / width).clamp(0., 1.),
            (0.5 - y / height).clamp(0., 1.),
        );
        let mut radius = self.radius.unwrap_or(0.18) + 0.23 * z.abs();
        if self.mapping == Mapping::Edge {
            let distances = [u, 1. - u, v, 1. - v];
            let edge = (0..4)
                .min_by(|&a, &b| distances[a].total_cmp(&distances[b]))
                .unwrap();
            match edge {
                0 => u = 0.,
                1 => u = 1.,
                2 => v = 0.,
                _ => v = 1.,
            }
            radius = self.radius.unwrap_or(0.09) + 0.06 * z.abs();
        }
        let mut local = Vec::with_capacity((cols * rows) as usize);
        let mut ambient = Vec::with_capacity(local.capacity());
        let mut nearest = (0, f64::INFINITY);
        let rect = self.active;
        let horizontal = |i| f64::from(rect.x + i * rect.width / cols) / f64::from(self.size[0]);
        let vertical = |i| f64::from(rect.y + i * rect.height / rows) / f64::from(self.size[1]);
        for row in 0..rows {
            let (top, bottom) = (vertical(row), vertical(row + 1));
            for col in 0..cols {
                let (left, right) = (horizontal(col), horizontal(col + 1));
                let area = (right - left) * (bottom - top);
                let distance = ((0.5 * (left + right) - u) * width).powi(2)
                    + ((0.5 * (top + bottom) - v) * height).powi(2);
                if distance < nearest.1 {
                    nearest = (local.len(), distance);
                }
                let weight = match self.mapping {
                    Mapping::Custom {
                        rect: [x0, y0, x1, y1],
                    } => {
                        (right.min(x1) - left.max(x0)).max(0.)
                            * (bottom.min(y1) - top.max(y0)).max(0.)
                    }
                    Mapping::Ambient => area,
                    _ => area * (-distance / (2. * radius * radius)).exp(),
                };
                local.push(weight);
                ambient.push(area);
            }
        }
        let mut sum = local.iter().sum::<f64>();
        if sum <= f64::MIN_POSITIVE {
            // A custom region entirely within a cropped bar falls back to ambient.
            if matches!(self.mapping, Mapping::Custom { .. }) {
                local.clone_from(&ambient);
                sum = local.iter().sum();
            } else {
                local[nearest.0] = 1.;
                sum = 1.;
            }
        }
        let ambient_sum = ambient.iter().sum::<f64>();
        let mix = self.ambient.unwrap_or(match self.mapping {
            Mapping::Spatial | Mapping::Edge => 0.06 + 0.44 * (z.abs() / (1.5 + z.abs())),
            _ => 0.,
        });
        local
            .into_iter()
            .zip(ambient)
            .map(|(local, ambient)| ((1. - mix) * local / sum + mix * ambient / ambient_sum) as f32)
            .collect()
    }
}
