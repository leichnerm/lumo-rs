import assert from "node:assert/strict";
import { once } from "node:events";
import { spawn } from "node:child_process";
import { mkdtemp, readFile, writeFile, rm } from "node:fs/promises";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";

const binary = resolve(process.argv[2] ?? "target/debug/lumo");
const workspace = await mkdtemp(join(tmpdir(), "lumo-foundation-"));
const config = join(workspace, "config.json");
const server = createServer();
await new Promise((resolve, reject) => {
  server.once("error", reject);
  server.listen(0, "127.0.0.1", resolve);
});
const { port } = server.address();
await new Promise((resolve) => server.close(resolve));
const origin = `http://127.0.0.1:${port}`;
const children = new Set();

function launch(configFile = config) {
  const child = spawn(binary, ["--port", String(port), "--config", configFile], {
    cwd: workspace,
    env: { PATH: "" },
    stdio: ["ignore", "ignore", "pipe"],
  });
  children.add(child);
  let stderr = "";
  child.stderr.setEncoding("utf8").on("data", (chunk) => { stderr += chunk; });
  const exit = once(child, "exit").finally(() => children.delete(child));
  return { child, exit, stderr: () => stderr };
}

async function start() {
  const service = launch();
  for (let attempt = 0; attempt < 100; attempt++) {
    if (service.child.exitCode !== null) throw new Error(service.stderr());
    const response = await fetch(`${origin}/api/status`).catch(() => undefined);
    if (response?.ok && service.stderr().includes("Lumo is listening")) return service;
    await delay(50);
  }
  throw new Error(`Startup timed out. ${service.stderr()}`);
}

async function stop(service) {
  service.child.kill("SIGTERM");
  const [code] = await Promise.race([
    service.exit,
    delay(5000, undefined, { ref: false }).then(() => { throw new Error("Shutdown timed out"); }),
  ]);
  assert.equal(code, 0, service.stderr());
}

async function send(path, method, data, headers = {}) {
  return fetch(`${origin}/api/${path}`, {
    method,
    headers: { "Content-Type": "application/json", ...headers },
    body: JSON.stringify(data),
  });
}

function nextSnapshot(socket, matches = () => true) {
  return new Promise((resolve, reject) => {
    const timeout = setTimeout(() => {
      socket.removeEventListener("message", receive);
      reject(new Error("Missing WebSocket snapshot"));
    }, 3000);
    function receive(event) {
      const snapshot = JSON.parse(event.data);
      if (!matches(snapshot)) return;
      clearTimeout(timeout);
      socket.removeEventListener("message", receive);
      resolve(snapshot);
    }
    socket.addEventListener("message", receive);
  });
}

async function waitForStatus(matches) {
  let latest;
  for (let attempt = 0; attempt < 120; attempt++) {
    latest = await (await fetch(`${origin}/api/status`)).json();
    if (matches(latest)) return latest;
    await delay(50);
  }
  throw new Error(`Unexpected capture status: ${JSON.stringify(latest)}`);
}

async function changeSource(source) {
  const { revision } = await (await fetch(`${origin}/api/config`)).json();
  const response = await send("config", "PATCH", { expectedRevision: revision, changes: { source } });
  assert.equal(response.status, 200, await response.text());
}

async function checkPreview(stage) {
  const controller = new AbortController();
  const preview = await fetch(`${origin}/api/preview/${stage}`, { signal: controller.signal });
  try {
    assert.match(preview.headers.get("content-type"), /multipart\/x-mixed-replace; boundary=lumo/);
    const reader = preview.body.getReader();
    const { value } = await reader.read();
    const bytes = Buffer.from(value);
    assert.match(bytes.toString("latin1"), /^--lumo\r\nContent-Type: image\/jpeg/);
    assert.match(bytes.toString("latin1"), /X-Lumo-Generation: \d+\r\nX-Lumo-Sequence: \d+/);
    if (stage !== "raw") assert.match(bytes.toString("latin1"), /X-Lumo-Settings-Revision: \d+/);
    assert.ok(bytes.includes(Buffer.from([0xff, 0xd8, 0xff])));
  } finally {
    controller.abort();
  }
}

async function waitForScene(matches) {
  for (let attempt = 0; attempt < 120; attempt++) {
    const response = await fetch(`${origin}/api/scene`);
    if (response.status === 200) {
      const scene = await response.json();
      if (matches(scene)) return scene;
    } else {
      assert.equal(response.status, 204);
    }
    await delay(50);
  }
  throw new Error("No matching analyzed scene");
}

async function checkVision() {
  await changeSource({ kind: "synthetic", pattern: "colorBars" });
  const { revision } = await (await fetch(`${origin}/api/config`)).json();
  const scene = await waitForScene((scene) => scene.settingsRevision === revision && scene.sequence > 0);
  assert.deepEqual(scene.grid, [32, 18]);
  assert.equal(scene.cells.length, 32 * 18);
  assert.ok(scene.cells[21].rgb[0] > 0.99);
  assert.ok(scene.cells[25].rgb[2] > 0.99);
  assert.ok(scene.timingsMs.total >= scene.timingsMs.warp);
  await Promise.all([checkPreview("rectified"), checkPreview("corrected")]);
  const jpeg = await fetch(`${origin}/api/preview/corrected.jpg`);
  assert.equal(jpeg.status, 200);
  assert.match(jpeg.headers.get("content-type"), /^image\/jpeg$/);
  const bytes = Buffer.from(await jpeg.arrayBuffer());
  assert.deepEqual(bytes.subarray(0, 3), Buffer.from([0xff, 0xd8, 0xff]));
  assert.deepEqual(bytes.subarray(-2), Buffer.from([0xff, 0xd9]));

  const invalid = await send("config", "PATCH", {
    expectedRevision: revision, changes: { calibration: { corners: [[0, 0], [1, 1], [1, 0], [0, 1]] } },
  });
  assert.equal(invalid.status, 422);
  const edited = await send("config", "PATCH", {
    expectedRevision: revision,
    changes: { calibration: { inset: 0.1, correction: { saturation: 0 } } },
  });
  assert.equal(edited.status, 200);
  const { calibration } = await edited.json();
  assert.deepEqual(calibration.reference.size, [640, 360]);
  const monochrome = await waitForScene((frame) => frame.settingsRevision === revision + 1);
  assert.equal(monochrome.saturation, 0);
  assert.equal(monochrome.calibrationNeedsReview, false);
  assert.equal((await send("running", "PUT", { running: false })).status, 200);
  assert.equal((await fetch(`${origin}/api/scene`)).status, 204);
  assert.equal((await fetch(`${origin}/api/preview/corrected.jpg`)).status, 204);

  const reset = await send("config", "PATCH", {
    expectedRevision: revision + 1, changes: { calibration: { inset: 0, correction: { saturation: 1 } } },
  });
  assert.equal(reset.status, 200);
  await changeSource({ kind: "synthetic", pattern: "movingObject" });
  assert.equal((await send("running", "PUT", { running: true })).status, 200);
  console.log("Vision smoke passed");
}

async function waitForLights(matches) {
  for (let attempt = 0; attempt < 120; attempt++) {
    const response = await fetch(`${origin}/api/lights`);
    if (response.status === 200) {
      const output = await response.json();
      if (matches(output)) return output;
    } else {
      assert.equal(response.status, 204);
    }
    await delay(50);
  }
  throw new Error("No matching virtual light output");
}

async function checkLighting() {
  const previous = await (await fetch(`${origin}/api/config`)).json();
  const lights = previous.room.lights.map((light, i) => ({
    ...light,
    mapping: i === 0 ? { kind: "fixed", rgb: [0, 255, 0] } :
      { kind: "custom", rect: [0.8, 0, 0.86, 1] },
  }));
  const saved = await send("config", "PATCH", {
    expectedRevision: previous.revision,
    changes: {
      room: { lights },
      lighting: { dynamics: 1, mode: "natural" },
      source: { kind: "synthetic", pattern: "colorBars" },
    },
  });
  assert.equal(saved.status, 200);
  const { revision } = await saved.json();
  const output = await waitForLights((output) => output.revision === revision && output.sequence > 0);
  assert.equal(output.lights.length, 4);
  assert.ok(output.lights[0].rgb[1] > 0.99);
  assert.ok(output.lights[1].rgb[2] > 0.99);
  assert.ok(output.lights[0].brightness > output.lights[1].brightness);
  assert.equal((await fetch(`${origin}/api/lights/${lights[0].id}/weights`)).status, 204);
  const weights = await (await fetch(`${origin}/api/lights/${lights[1].id}/weights`)).json();
  assert.deepEqual(weights.grid, [32, 18]);
  assert.equal(weights.weights.length, 32 * 18);
  assert.ok(Math.abs(weights.weights.reduce((sum, weight) => sum + weight, 0) - 1) < 0.00001);
  assert.deepEqual(weights.rectifiedSize, [320, 180]);
  const draft = await send(`lights/${lights[1].id}/weights`, "POST", {
    expectedRevision: revision, position: [-1.25, 0.1, 0],
  });
  assert.equal(draft.status, 200);
  const draftSample = await draft.json();
  assert.ok(draftSample.rgb[2] > 0.99);
  assert.equal(draftSample.active.width, 320);
  const afterDraft = await (await fetch(`${origin}/api/config`)).json();
  assert.equal(afterDraft.revision, revision);
  assert.deepEqual(afterDraft.room.lights[1].position, lights[1].position);
  const invalidDraft = await send(`lights/${lights[1].id}/weights`, "POST", {
    expectedRevision: revision, position: [999, 0, 0],
  });
  assert.equal(invalidDraft.status, 422);
  const diskBeforePreview = await readFile(config, "utf8");
  const owner = [1, 2, 3, 4];
  const preview = { owner, expectedRevision: revision, lighting: { ...afterDraft.lighting, brightness: 0 } };
  assert.equal((await send("lighting/preview", "PUT", { ...preview, expectedRevision: revision - 1 })).status, 409);
  assert.equal((await send("lighting/preview", "PUT", { ...preview, lighting: { ...preview.lighting, brightness: 2 } })).status, 422);
  assert.equal((await send("lighting/preview", "PUT", preview, { Origin: "http://other.example" })).status, 403);
  assert.equal((await send("lighting/preview", "PUT", preview)).status, 204);
  const dark = (output) => output.lights.every((light) => light.brightness === 0);
  const dimmed = await waitForLights((previewOutput) => previewOutput.generation === output.generation && dark(previewOutput));
  assert.equal(dimmed.revision, revision);
  assert.equal(dimmed.sceneRevision, revision);
  assert.deepEqual(await (await fetch(`${origin}/api/config`)).json(), afterDraft);
  assert.equal(await readFile(config, "utf8"), diskBeforePreview);
  const otherOwner = [4, 3, 2, 1];
  assert.equal((await send("lighting/preview", "PUT", { ...preview, owner: otherOwner })).status, 409);
  assert.equal((await send("lighting/preview", "DELETE", { owner: otherOwner })).status, 204);
  await delay(100);
  assert.ok(dark(await (await fetch(`${origin}/api/lights`)).json()));
  assert.equal((await send("lighting/preview", "DELETE", { owner })).status, 204);
  await waitForLights((output) => !dark(output));
  assert.equal((await send("lighting/preview", "PUT", preview)).status, 204);
  await waitForLights(dark);
  await waitForLights((output) => !dark(output)); // An abandoned gesture expires without a client.
  assert.equal(await readFile(config, "utf8"), diskBeforePreview);
  assert.equal((await send("running", "PUT", { running: false })).status, 200);
  await waitForLights((output) => output.generation === null && output.lights.every((light) => light.brightness === 0));
  const reset = await send("config", "PATCH", {
    expectedRevision: revision, changes: { lighting: previous.lighting, room: previous.room, source: previous.source },
  });
  assert.equal(reset.status, 200);
  assert.equal((await send("running", "PUT", { running: true })).status, 200);
  console.log("Lighting smoke passed");
}

async function checkCapture(videoPath) {
  const live = await waitForStatus((status) => status.state === "streaming" && status.fps !== null);
  assert.equal(live.capture.width, 640);
  await checkPreview("raw");
  await changeSource({ kind: "file", path: videoPath, looping: false });
  const playback = await waitForStatus((status) => status.state === "streaming" && status.capture.generation > live.capture.generation);
  assert.equal(playback.capture.width, 320);
  assert.equal(playback.capture.height, 180);
  await waitForScene((scene) => scene.generation === playback.capture.generation);
  await waitForStatus((status) => status.state === "ended");
  await changeSource({ kind: "file", path: videoPath, looping: true });
  await waitForStatus((status) => status.state === "streaming" && status.capture.generation > playback.capture.generation + 1);
  await changeSource({ kind: "file", path: join(workspace, "missing.mp4"), looping: false });
  const failed = await waitForStatus((status) => status.state === "error");
  assert.match(failed.capture.error, /os error|open/i);

  const devices = await (await fetch(`${origin}/api/camera/devices`)).json();
  assert.ok(Array.isArray(devices));
  if (!devices.length) {
    await changeSource({ kind: "camera", index: 0, width: 1280, height: 720, fps: 30 });
    await waitForStatus((status) => status.state === "reconnecting");
  }
  await changeSource({ kind: "synthetic", pattern: "lightning" });
  const restored = await waitForStatus((status) => status.state === "streaming" && status.capture.width === 640);
  await delay(2200);
  const current = await waitForStatus((status) => status.state === "streaming");
  assert.equal(current.capture.generation, restored.capture.generation);
  assert.equal(current.source.pattern, "lightning");
  assert.equal((await send("running", "PUT", { running: false })).status, 200);
  await waitForStatus((status) => status.state === "off" && status.capture.width === null);
  console.log("Capture smoke passed");
}

try {
  const first = await start();
  const index = await (await fetch(origin)).text();
  assert.match(index, /<title>Lumo<\/title>/);
  const asset = index.match(/src="(\/assets\/[^"]+\.js)"/)?.[1];
  assert.ok(asset);
  assert.equal((await fetch(new URL(asset, origin))).status, 200);
  assert.match(first.stderr(), /127\.0\.0\.1:/);

  const conflict = launch(join(workspace, "other.json"));
  assert.equal((await conflict.exit)[0], 1);
  assert.match(conflict.stderr(), /could not bind/);

  const videoUrl = origin + "/calibration.mp4";
  const video = await fetch(videoUrl, { headers: { Range: "bytes=0-7" } });
  assert.equal(video.status, 206);
  assert.equal(video.headers.get("content-type"), "video/mp4");
  assert.match(video.headers.get("content-range"), /^bytes 0-7\/\d+$/);
  assert.equal(Buffer.from(await video.arrayBuffer()).toString("ascii", 4), "ftyp");
  const stage = await fetch(origin + "/api/calibration/stage");
  const stages = stage.body.getReader();
  assert.match(Buffer.from((await stages.read()).value).toString(), /data: 0/);
  await stages.cancel();
  const target = await fetch(`${origin}/api/calibration/target.mjpeg`);
  assert.match(target.headers.get("content-type"), /multipart\/x-mixed-replace; boundary=lumo/);
  const targetReader = target.body.getReader();
  const part = await targetReader.read();
  assert.ok(Buffer.from(part.value).includes(Buffer.from([0xff, 0xd8, 0xff])));
  const noCamera = await send("calibration/run", "POST", { expectedRevision: 0 });
  assert.equal(noCamera.status, 422);
  await targetReader.cancel();

  const current = await (await fetch(`${origin}/api/config`)).json();
  assert.equal(current.room.lights.length, 4);
  assert.equal(current.revision, 0);
  assert.equal(current.server.port, 8080);
  const websocket = new WebSocket(`ws://127.0.0.1:${port}/api/events`);
  const initial = await nextSnapshot(websocket);
  assert.equal(initial.version, 1);
  assert.equal(initial.status.desiredRunning, true);
  const update = nextSnapshot(websocket, ({ status }) => !status.desiredRunning);
  assert.equal((await send("running", "PUT", { running: false })).status, 200);
  assert.equal((await update).status.state, "off");
  const invalid = { expectedRevision: 0, changes: { lighting: { brightness: 2 } } };
  assert.equal((await send("config", "PATCH", invalid)).status, 422);
  const edit = { expectedRevision: 0, changes: { lighting: { brightness: 0.35 } } };
  assert.equal((await send("config", "PATCH", edit, { Origin: "http://other.example" })).status, 403);
  const saved = await send("config", "PATCH", edit, { Origin: origin });
  assert.equal(saved.status, 200);
  assert.equal((await saved.json()).revision, 1);
  assert.equal((await send("config", "PATCH", edit)).status, 409);
  await stop(first);

  const second = await start();
  const persisted = await (await fetch(`${origin}/api/config`)).json();
  assert.equal(persisted.revision, 1);
  assert.equal(persisted.lighting.brightness, 0.35);
  await checkVision();
  await checkLighting();
  if (process.argv[3]) await checkCapture(resolve(process.argv[3]));
  await stop(second);

  const lan = JSON.parse(await readFile(config, "utf8"));
  lan.server.bind = "0.0.0.0";
  lan.server.lan = true;
  await writeFile(config, JSON.stringify(lan));
  const refused = launch();
  assert.equal((await refused.exit)[0], 1);
  assert.match(refused.stderr(), /LAN access requires LUMO_PASSWORD_HASH/);
  console.log("Foundation smoke passed");
} finally {
  for (const service of children) service.kill("SIGKILL");
  await rm(workspace, { recursive: true, force: true });
}
