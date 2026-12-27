import type { Lighting, Settings } from "./model";

export function usesMusicLevels(mode: Settings["input"]["mode"], active?: boolean) {
  return mode === "music" || (mode === "auto" && !!active);
}

type Levels = Pick<Lighting, "brightness" | "dynamics">;

export function levelsFor(lighting: Lighting, music: boolean): Levels {
  const { brightness, dynamics } = lighting;
  return music && lighting.musicLevels ? lighting.musicLevels : { brightness, dynamics };
}

export function changeLevel(lighting: Lighting, music: boolean, key: keyof Levels, value: number): Lighting {
  const saved = levelsFor(lighting, true);
  return music
    ? { ...lighting, musicLevels: { ...saved, [key]: value } }
    : { ...lighting, musicLevels: saved, [key]: value };
}
