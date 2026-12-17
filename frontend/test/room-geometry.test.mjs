import assert from "node:assert/strict";
import test from "node:test";
import { add, moveLights, screenSize, withGeometry } from "../src/room-geometry.ts";

const room = {
  size: [5, 2.7, 4],
  tv: { center: [2.5, 1.3, 0.15], diagonalInches: 65 },
  lights: [
    { id: "one", position: [-0.9, 0.03, -0.1] },
    { id: "two", position: [1, 0.53, 2] },
  ],
};

test("TV coordinates maintain aspect and moving the TV preserves lamp world positions", () => {
  const [width, height] = screenSize(65);
  assert.ok(Math.abs(width / height - 16 / 9) < 1e-10);
  assert.ok(Math.abs(Math.hypot(width, height) - 65 * 0.0254) < 1e-10);
  const moved = withGeometry(room, room.size, { ...room.tv, center: [3, 1.5, 0.3] });
  for (const [i, light] of room.lights.entries()) {
    const world = add(light.position, room.tv.center);
    const after = add(moved.lights[i].position, moved.tv.center);
    assert.ok(after.every((value, axis) => Math.abs(value - world[axis]) < 1e-10));
  }
});

test("shared movement keeps the group inside the room and snaps only moving axes", () => {
  const moved = moveLights(room, ["one", "two"], "one", [4, 0.03, -0.1], 0.1);
  assert.ok(Math.abs(moved.lights[0].position[0] - 0.6) < 1e-10);
  assert.equal(moved.lights[1].position[0], 2.5);
  assert.ok(Math.abs(moved.lights[0].position[1] - 0.03) < 1e-10);
  assert.ok(Math.abs(moved.lights[0].position[2] + 0.1) < 1e-10);
  assert.deepEqual(room.lights[0].position, [-0.9, 0.03, -0.1]);

  const towardWall = moveLights(room, ["one"], "one", [-2.42, 0.03, -0.1], 0, true);
  assert.equal(towardWall.lights[0].position[0], -2.5);
  const grid = moveLights(room, ["one"], "one", [-0.73, 0.03, -0.1], 0.25);
  assert.ok(Math.abs(add(grid.lights[0].position, room.tv.center)[0] - 1.75) < 1e-10);
});

test("strip spacing, rotation and shared wall limits include both ends", async () => {
  const { ledOffset } = await import("../src/room-geometry.ts");
  const strip = { count: 51, spacingMm: 20, yaw: 0, pitch: 0 };
  assert.equal(ledOffset(strip, 0)[0], -0.5);
  assert.equal(ledOffset(strip, 50)[0], 0.5);
  assert.equal(ledOffset({ ...strip, yaw: 90 }, 50)[2], 0.5);
  assert.equal(ledOffset({ ...strip, pitch: -90 }, 50)[1], -0.5);
  const layout = { ...room, lights: [room.lights[0], { ...room.lights[1], strip }] };
  const moved = moveLights(layout, ["one", "two"], "one", [3, 0.03, -0.1], 0);
  assert.equal(moved.lights[1].position[0], 2);
  assert.ok(Math.abs(moved.lights[0].position[0] - 0.1) < 1e-10);
});

test("moving a strip keeps its pending size and rotation in the saved layout", async () => {
  const { previewStrip, atTvEdge } = await import("../src/room-geometry.ts");
  const strip = { count: 60, spacingMm: 20, yaw: 0, pitch: 0 };
  const light = { ...room.lights[0], strip };
  const layout = { ...room, lights: [light] };
  const edited = { ...light, strip: { ...strip, count: 40, spacingMm: 30, yaw: 90 } };
  const preview = previewStrip(layout, edited);
  assert.equal(preview.error, undefined);
  const moved = moveLights(preview.room, ["one"], "one", [0.2, 0, 0], 0);
  assert.deepEqual(moved.lights[0].strip, edited.strip);
  assert.ok(Math.abs(moved.lights[0].position[2] - 0.435) < 1e-8);
  assert.equal(light.strip.count, 60);
  for (const edge of ["Left", "Right", "Above", "Below"]) {
    const placed = atTvEdge(layout, edited, edge);
    assert.equal(placed.strip.count, 40);
    assert.equal(placed.strip.pitch, ["Left", "Right"].includes(edge) ? 90 : 0);
    assert.equal(previewStrip(layout, placed).error, undefined);
  }
  const tooLong = previewStrip(layout, { ...light, strip: { ...strip, count: 400 } });
  assert.match(tooLong.error, /fit/);
  assert.equal(tooLong.room, layout);
});

test("3D rotation keeps the LED order and preserves yaw at vertical", async () => {
  const { stripAngles, ledOffset } = await import("../src/room-geometry.ts");
  for (const [yaw, pitch] of [[0, 0], [90, 0], [-123.4, 17], [42, -90], [-90, 90]]) {
    const end = ledOffset({ yaw, pitch, count: 11, spacingMm: 20 }, 10);
    assert.deepEqual(stripAngles(end, yaw), { yaw, pitch });
  }
});

test("matrix wiring, tilt, wall limits and TV placement use both dimensions", async () => {
  const { ledCell, ledOffset, previewStrip, atTvEdge } = await import("../src/room-geometry.ts");
  const matrix = { columns: 3, rows: 2, serpentine: true, tilt: 0 };
  const strip = { matrix, count: 6, spacingMm: 100, yaw: 0, pitch: 0 };
  assert.deepEqual(Array.from({ length: 6 }, (_, i) => ledCell(strip, i)),
    [[0, 0], [1, 0], [2, 0], [2, 1], [1, 1], [0, 1]]);
  assert.deepEqual(ledOffset(strip, 0), [-0.1, 0.05, 0]);
  assert.equal(ledOffset({ ...strip, matrix: { ...matrix, tilt: 90 } }, 5)[2], -0.05);
  const edit = { id: "one", position: [2.5, 0, 0], strip: { ...strip, pitch: 45 } };
  const preview = previewStrip(room, edit);
  assert.equal(preview.shifted, true);
  const limit = 2.5 - 0.15 / Math.sqrt(2);
  assert.ok(Math.abs(preview.room.lights[0].position[0] - limit) < 1e-9);
  const moved = moveLights(preview.room, ["one"], "one", [-5, 0, 0], 0);
  assert.ok(Math.abs(moved.lights[0].position[0] + limit) < 1e-9);
  const placed = atTvEdge(room, edit, "Left");
  assert.ok(Math.abs(placed.position[0] + screenSize(65)[0] / 2 + 0.16) < 1e-9);
  assert.ok(previewStrip(room, { ...edit, strip: { ...strip, count: 7 } }).error);
});

test("mixed panels share full edges and cannot cover an occupied tile", async () => {
  const { attach, vertices } = await import("../src/room-geometry.ts");
  for (const sides of [3, 4, 5, 6]) {
    const root = { sides, x: 0, y: 0, angle: 0 };
    for (const n of [3, 4, 5, 6]) {
      const tile = attach([root], root, 1, n);
      const shared = vertices(tile).filter(([x, y]) =>
        vertices(root).some(([u, v]) => Math.hypot(u - x, v - y) < 1e-8));
      assert.equal(shared.length, 2);
      assert.equal(attach([root, tile], tile, 0, sides), undefined);
    }
  }
});

test("asymmetric panel assemblies stop at outer vertices after rotation", async () => {
  const { attach, ledOffset, previewStrip } = await import("../src/room-geometry.ts");
  const root = { sides: 4, x: 0, y: 0, angle: 0 };
  const strip = { count: 2, spacingMm: 100, yaw: 0, pitch: 90,
    panels: { tiles: [root, attach([root], root, 0, 4)], tilt: 0 } };
  assert.ok(Math.abs(ledOffset(strip, 1)[1] - 0.1) < 1e-8);
  const edit = { id: "one", position: [0, 5, 0], strip };
  const result = previewStrip(room, edit);
  assert.ok(Math.abs(result.room.lights[0].position[1] - 1.25) < 1e-8);
  const moved = moveLights(result.room, ["one"], "one", [0, -5, 0], 0);
  assert.ok(Math.abs(moved.lights[0].position[1] + 1.25) < 1e-8);
});
