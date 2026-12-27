use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, TAU};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Panels {
    pub tilt: f64,
    pub tiles: Vec<Tile>,
}

// Coordinates in side lengths, angle of the first outward normal in radians.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Tile {
    pub x: f64,
    pub y: f64,
    pub angle: f64,
    pub sides: usize,
}

impl Tile {
    pub fn vertices(&self) -> impl Iterator<Item = [f64; 2]> + '_ {
        let radius = 0.5 / (PI / self.sides as f64).sin();
        (0..self.sides).map(move |i| {
            let angle = self.angle + TAU * (i as f64 - 0.5) / self.sides as f64;
            [self.x + radius * angle.cos(), self.y + radius * angle.sin()]
        })
    }
}

const EPS: f64 = 1e-7;
fn near(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() < EPS && (a[1] - b[1]).abs() < EPS
}

fn edges(p: &[[f64; 2]]) -> impl Iterator<Item = ([f64; 2], [f64; 2])> + '_ {
    p.iter().copied().zip(p.iter().copied().cycle().skip(1))
}

// Convex polygons are disjoint if one edge separates them. Touching is allowed.
fn separates(a: &[[f64; 2]], b: &[[f64; 2]]) -> bool {
    edges(a).any(|(u, v)| {
        b.iter()
            .all(|w| (v[0] - u[0]) * (w[1] - u[1]) - (v[1] - u[1]) * (w[0] - u[0]) <= EPS)
    })
}

impl Panels {
    pub fn valid(&self, count: usize) -> bool {
        if self.tiles.len() != count || count > 64 || self.tilt.abs() > 90. {
            return false;
        }
        let mut previous: Vec<Vec<[f64; 2]>> = Vec::new();
        for tile in &self.tiles {
            if !(3..=6).contains(&tile.sides)
                || tile.angle.abs() > TAU
                || tile.x.abs() > 128.
                || tile.y.abs() > 128.
            {
                return false;
            }
            let polygon: Vec<_> = tile.vertices().collect();
            let mut attached = previous.is_empty() && near([tile.x, tile.y], [0., 0.]);
            for other in &previous {
                if !separates(other, &polygon) && !separates(&polygon, other) {
                    return false;
                }
                attached |= edges(other)
                    .any(|(a, b)| edges(&polygon).any(|(c, d)| near(a, d) && near(b, c)));
            }
            if !attached {
                return false;
            }
            previous.push(polygon);
        }
        true
    }
}

impl Panels {
    // All tiles share a side length. Walk only shared edges, including cycles.
    pub fn hops(&self) -> Vec<usize> {
        let polygons: Vec<Vec<_>> = self.tiles.iter().map(|t| t.vertices().collect()).collect();
        let mut hops = vec![usize::MAX; polygons.len()];
        let mut queue = std::collections::VecDeque::from([0]);
        hops[0] = 0;
        while let Some(i) = queue.pop_front() {
            for (j, p) in polygons.iter().enumerate() {
                if hops[j] == usize::MAX
                    && edges(&polygons[i])
                        .any(|(a, b)| edges(p).any(|(c, d)| near(a, d) && near(b, c)))
                {
                    hops[j] = hops[i] + 1;
                    queue.push_back(j);
                }
            }
        }
        hops
    }
}
