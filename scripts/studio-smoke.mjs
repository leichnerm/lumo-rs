// Run against a local test instance. No settings or hardware changes.
import assert from "node:assert/strict";
import { demoRoom, recipes, preset, speaker } from "../frontend/src/studio.ts";

const base = "http://127.0.0.1:" + Number(process.argv[2] ?? 8080);
const room = demoRoom();
const speakers = [0, 1].map((i) => speaker(room.size, i));
const status = async () => (await fetch(base + "/api/status")).json();
const before = await status();
for (const name of Object.keys(recipes)) {
  const frames = [];
  for (const time of [1.12, 1.42]) {
    const response = await fetch(base + "/api/studio/preview", {
      method: "POST",
      headers: { "Content-Type": "application/json", Origin: base },
      body: JSON.stringify({ room, studio: { speakers, layers: preset(name) }, time }),
    });
    const data = await response.json();
    assert.equal(response.status, 200, data.error);
    assert.equal(data.music.bpm, 120);
    assert.equal(data.lights.length, 6);
    const pixels = data.lights.flatMap((l) => l.pixels ?? []);
    assert.equal(pixels.length, 441);
    assert.ok(pixels.every((p) => [p.brightness, ...p.rgb].every((v) => Number.isFinite(v) && v >= 0 && v <= 1)));
    assert.ok(new Set(pixels.map((p) => p.brightness)).size > 5, name);
    frames.push(pixels);
  }
  assert.notDeepEqual(frames[0], frames[1], name);
  console.log(name, "OK");
}
const after = await status();
console.log(
  "Power",
  before.powerState,
  after.powerState,
  "Sendspin",
  after.musicConnection,
  "Music active",
  after.musicActive,
);
