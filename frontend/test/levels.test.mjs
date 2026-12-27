import test from "node:test";
import assert from "node:assert/strict";
import { changeLevel, levelsFor } from "../src/levels.ts";

for (const music of [true, false]) {
  test("first edit preserves inherited levels for " + (music ? "movies" : "music"), () => {
    const initial = { brightness: 0.6, dynamics: 0.35 };
    const first = changeLevel(initial, music, "brightness", 0);
    const next = changeLevel(first, !music, "dynamics", 0.8);
    assert.deepEqual(levelsFor(first, !music), initial);
    assert.deepEqual(levelsFor(next, music), { brightness: 0, dynamics: 0.35 });
    assert.deepEqual(levelsFor(next, !music), { brightness: 0.6, dynamics: 0.8 });
    assert.equal(initial.musicLevels, undefined);
  });
}
