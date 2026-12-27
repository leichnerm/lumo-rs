import scenes from "./scenes.json" with { type: "json" };
import type { PointLight, Room, Rgb, Strip, Vec3 } from "./model";

export const effects = [
  "background",
  "pulse",
  "shockwave",
  "orbit",
  "frequencySpace",
  "musicRain",
  "directionalSweep",
  "bassRunner",
  "spectrum",
  "centerPulse",
  "particles",
  "liquid",
  "dualVu",
  "equalizer",
  "ripple",
  "plasma",
  "galaxy",
  "waterfall",
  "fire",
  "radialSpectrum",
  "propagation",
  "lightning",
  "bloom",
  "frequencyMap",
  "chase",
] as const;
export type Effect = (typeof effects)[number];
export type Speaker = { name: string; position: Vec3 };
export type Layer = {
  enabled: boolean;
  effect: Effect;
  target: "all" | "points" | "strips" | "matrices" | "panels" | "selection";
  ids: string[];
  route: number[];
  blend: "add" | "screen" | "max" | "normal";
  palette: [Rgb, Rgb];
  intensity: number;
  speed: number;
  sensitivity: number;
  decay: number;
  direction: number;
};
export type Studio = { perTrack: "off" | "preset" | "palette" | "both"; speakers: Speaker[]; layers: Layer[] };

export function layer(
  effect: Effect,
  target: Layer["target"] = "all",
  palette: Layer["palette"] = [
    [56, 88, 247],
    [82, 255, 202],
  ],
): Layer {
  return {
    enabled: true,
    effect,
    target,
    ids: [],
    route: [],
    blend: "screen",
    palette: structuredClone(palette),
    intensity: effect === "background" ? 0.3 : 0.9,
    speed: 1,
    sensitivity: 1,
    decay: 0.22,
    direction: 0,
  };
}

type Recipe = {
  name: string;
  scheme: string;
  colors: Layer["palette"];
  decay: number;
  layers: [Effect, Layer["target"], number][];
};
const catalog = scenes as Recipe[];
export const recipes = Object.fromEntries(catalog.map((r) => [r.name, r]));
export const palettes = Object.fromEntries(catalog.map((r) => [r.scheme, r.colors]));

export function preset(name: string): Layer[] {
  const { colors, layers, decay } = recipes[name];
  return [
    layer("background", "all", colors),
    ...layers.map(([effect, target, speed]) => ({ ...layer(effect, target, colors), speed, decay })),
  ];
}

export function recolor(layers: Layer[], palette: Layer["palette"]) {
  return layers.map((l) => ({ ...l, palette: structuredClone(palette) }));
}

export function paletteName(layers: Layer[]) {
  return layers.length
    ? Object.keys(palettes).find((key) => layers.every((l) => String(l.palette) === String(palettes[key])))
    : undefined;
}

export function presetName(layers: Layer[]) {
  return Object.keys(recipes).find((key) => {
    const expected = preset(key);
    return (
      expected.length === layers.length &&
      expected.every((item, i) =>
        (Object.keys(item) as (keyof Layer)[]).every(
          (k) => k === "palette" || JSON.stringify(item[k]) === JSON.stringify(layers[i][k]),
        ),
      )
    );
  });
}

export function speaker(size: Vec3, i: number): Speaker {
  return {
    name: ["Left", "Right"][i] ?? "Speaker " + (i + 1),
    position: [size[0] * (i % 2 ? 0.76 : 0.24), size[1] * 0.37, size[2] * (0.12 + Math.floor(i / 2) * 0.25)],
  };
}
export function clampPosition(position: Vec3, size: Vec3): Vec3 {
  return position.map((n, i) => Math.min(size[i], Math.max(0, Math.round(n * 1000) / 1000))) as Vec3;
}

export function demoRoom(): Room {
  const strip = (count: number, spacingMm: number): Strip => ({
    mode: "addressable",
    count,
    spacingMm,
    yaw: 0,
    pitch: 0,
    tint: [255, 255, 255],
  });
  const point = (id: string, position: Vec3, strip?: Strip): PointLight => ({
    id,
    name: id,
    position,
    strip,
    mapping: { kind: "spatial" },
    overrides: {},
  });
  const tiles = Array.from({ length: 9 }, (_, i) => ({ x: i % 3, y: Math.floor(i / 3), angle: 0, sides: 4 }));
  return {
    size: [5, 2.7, 4],
    tv: { center: [2.5, 1.3, 0.15], diagonalInches: 65 },
    lights: [
      point("Left", [-2, 0.1, 2.9]),
      point("Right", [2, 0.1, 2.9]),
      point("Front", [0, 1.05, 0], strip(120, 38)),
      point("Rear", [0, -1.15, 3.55], strip(120, 38)),
      point("Matrix", [1.55, 0.12, 0], {
        ...strip(192, 67),
        matrix: { columns: 16, rows: 12, serpentine: true, tilt: 0 },
      }),
      point("Panels", [-1.85, -0.17, 0], { ...strip(9, 285), panels: { tiles, tilt: 0 } }),
    ],
  };
}
