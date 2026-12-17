import assert from "node:assert/strict";
import { once } from "node:events";
import { spawn } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";

assert(process.argv[3], "Usage: node scripts/measure.mjs BINARY VIDEO [custom|eco|balanced|quality|detail|highDetail|auto]");
const binary = resolve(process.argv[2] ?? "target/release/lumo");
const workspace = await mkdtemp(join(tmpdir(), "lumo-measure-"));
const config = join(workspace, "config.json");
const server = createServer();
await new Promise((resolve, reject) => {
  server.once("error", reject);
  server.listen(0, "127.0.0.1", resolve);
});
const { port } = server.address();
await new Promise((resolve) => server.close(resolve));
const origin = `http://127.0.0.1:${port}`;
const service = spawn(binary, ["--port", String(port), "--config", config], {stdio:"ignore"});
const exit = once(service, "exit");
async function read(endpoint) {
  const response = await fetch(origin + "/api/" + endpoint);
  assert.equal(response.status, 200);
  return response.json();
}
function stats(values) {
  values.sort((a,b) => a-b);
  return [0.5, 0.95, 1].map(p => +values[Math.ceil(values.length*p)-1].toFixed(3));
}
try {
  for (let i=0; i<100 && !await fetch(origin+"/api/status").catch(()=>false); i++) await delay(50);
  const settings = await read("config");
  const lights = Array.from({length:16}, (_,i) => ({
    ...settings.room.lights[i%4], id:"lamp-"+i, name:"Lamp "+i
  }));
  const profile = process.argv[4];
  const changes = {
    ...(profile ? {analysis:{profile}} : {}),
    room:{lights}, lighting:{immersion:1, dynamics:1, flashes:true},
    source:{kind:"file", path:resolve(process.argv[3]), looping:false}
  };
  const saved = await fetch(origin+"/api/config", {
    method:"PATCH", headers:{"Content-Type":"application/json"},
    body:JSON.stringify({expectedRevision:settings.revision,changes})
  });
  assert.equal(saved.status,200,await saved.text());
  await delay(3000);
  const resources = [];
  const instrumented = (await fetch(origin + "/api/performance")).ok;
  const first = await read("scene");
  const start = performance.now();
  const ticks = new Map(), frames = new Map(), scenes = new Map();
  async function sample(endpoint, interval, collect) {
    while (performance.now()-start < 15000) {
      await collect(await read(endpoint));
      await delay(interval);
    }
  }
  let nextSample = start;
  await Promise.all([
    sample("lights", 5, l => {
      assert.equal(l.generation,first.generation);
      ticks.set(l.uptimeMs,l.tickMs);
      if (!frames.has(l.sequence)) frames.set(l.sequence,l.inputAgeMs+l.tickMs);
    }),
    sample("scene", 25, async s => {
      scenes.set(s.sequence,s.timingsMs);
      if (instrumented && performance.now() >= nextSample) {
        nextSample += 1000;
        resources.push(await read("performance"));
      }
    })
  ]);
  const last = await read("scene");
  assert.equal(last.generation,first.generation);
  assert.equal((await read("status")).state, "streaming", "Use a clip longer than 18 seconds");
  const seconds = (performance.now()-start)/1000;
  const count = last.sequence-first.sequence;
  const skipped = last.skippedSequences-first.skippedSequences;
  const fps = n => +(n/seconds).toFixed(2);
  if (instrumented) {
    const report = await read("performance");
    const samples = resources;
    console.log("Rolling service metrics", report);
    console.table(samples.map(({profile, cpuPercent, rssMiB}) => ({
      profile, cpuPercent:cpuPercent?.toFixed(1), rssMiB:rssMiB?.toFixed(1)
    })));
  }
  console.log({seconds,count,skipped,overwrites:last.captureOverwrites-first.captureOverwrites,
    captureFps:fps(count),visionFps:fps(count-skipped),observedOutputFps:fps(frames.size),
    scenes:scenes.size,ticks:ticks.size,outputs:frames.size, tick:stats([...ticks.values()]),
    firstSeen:stats([...frames.values()]),
    ...Object.fromEntries(Object.keys(first.timingsMs).map(k=>[k,stats([...scenes.values()].map(s=>s[k]))]))
  });
} finally {
  service.kill("SIGTERM");
  await exit;
  await rm(workspace,{recursive:true,force:true});
}
