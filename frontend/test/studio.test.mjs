import test from "node:test";
import assert from "node:assert/strict";
import {
  palettes,
  recolor,
  presetName,
  paletteName,
  recipes,
  preset,
  effects,
  demoRoom,
  speaker,
  clampPosition,
} from "../src/studio.ts";

test("the preset library covers every effect and edits stay local", () => {
  const all = Object.keys(recipes).flatMap(preset);
  assert.deepEqual(new Set(all.map((l) => l.effect)), new Set(effects));
  assert.equal(Object.keys(recipes).length, 10);
  assert.ok(all.every((l) => l.intensity > 0 && l.speed > 0));
  const first = preset("Electronic");
  first[0].palette[0][0] = 0;
  assert.equal(preset("Electronic")[0].palette[0][0], 98);
});
test("speaker placement respects room bounds and demo contains each fixture type", () => {
  const room = demoRoom();
  assert.deepEqual(clampPosition([-1, 1.12345, 10], room.size), [0, 1.123, 4]);
  for (let i = 0; i < 8; i++) {
    const p = speaker(room.size, i).position;
    assert.ok(p.every((n, j) => n >= 0 && n <= room.size[j]));
  }
  assert.equal(
    room.lights.reduce((n, l) => n + (l.strip?.count ?? 0), 0),
    441,
  );
  assert.equal(room.lights.filter((l) => !l.strip).length, 2);
});

test("every preset and color scheme can be selected independently", () => {
  for (const key of Object.keys(recipes)) {
    const original = preset(key);
    for (const [scheme, colors] of Object.entries(palettes)) {
      const result = recolor(original, colors);
      assert.equal(presetName(result), key);
      assert.equal(paletteName(result), scheme);
      result[0].intensity = 0;
      assert.equal(presetName(result), undefined);
      assert.ok(original[0].intensity > 0);
    }
  }
});
