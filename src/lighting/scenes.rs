use crate::{config::studio::*, music::Choice};
pub(super) fn colors(name: &str) -> Option<[[u8; 3]; 2]> {
    CATALOG.iter().find(|r| r.scheme == name).map(|r| r.colors)
}

pub(super) fn resolve(studio: &Studio, choice: Choice) -> Vec<Layer> {
    let palette = matches!(studio.per_track, PerTrack::Palette | PerTrack::Both)
        .then(|| colors(choice.palette))
        .flatten();
    if matches!(studio.per_track, PerTrack::Preset | PerTrack::Both)
        && let Some(recipe) = CATALOG.iter().find(|r| r.name == choice.preset)
    {
        let base = studio.layers.first().map_or(recipe.colors, |l| l.palette);
        return std::iter::once((Effect::Background, Target::All, 1.))
            .chain(recipe.layers.iter().copied())
            .map(|(effect, target, speed)| Layer {
                enabled: true,
                effect,
                target,
                speed,
                ids: vec![],
                route: vec![],
                blend: Blend::Screen,
                palette: palette.unwrap_or(base),
                sensitivity: 1.,
                direction: 0.,
                intensity: if effect == Effect::Background {
                    0.3
                } else {
                    0.9
                },
                decay: if effect == Effect::Background {
                    0.22
                } else {
                    recipe.decay
                },
            })
            .collect();
    }
    let mut layers = studio.layers.clone();
    if let Some(colors) = palette {
        for layer in &mut layers {
            layer.palette = colors;
        }
    }
    layers
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_choices_preserve_manual_scene() {
        let choice = Choice {
            preset: "Electronic",
            palette: "Ember",
        };
        let mut studio = Studio {
            per_track: PerTrack::Both,
            ..Default::default()
        };
        studio.layers = resolve(&studio, choice);
        assert_eq!(studio.layers[1].effect, Effect::Shockwave);
        assert_eq!(studio.layers[0].palette[0], [252, 46, 4]);
        let next = Choice {
            preset: "Minimal",
            palette: "Frost",
        };
        studio.per_track = PerTrack::Preset;
        let preset = resolve(&studio, next);
        assert_eq!(preset[1].effect, Effect::Liquid);
        assert_eq!(preset[1].palette, studio.layers[0].palette);
        studio.per_track = PerTrack::Palette;
        let palette = resolve(&studio, next);
        assert_eq!(palette[1].effect, Effect::Shockwave);
        assert_eq!(palette[1].palette[0], [62, 103, 198]);
        studio.per_track = PerTrack::Off;
        assert_eq!(resolve(&studio, next)[1].palette[0], [252, 46, 4]);
    }
}
