import { useEffect, useMemo, useRef, useState } from "react";
import { acceptSettings, api, type Rgb, type Settings, type Status, type VirtualOutput } from "./model";
import { useLightOutput } from "./room-preview";
import { RoomViewport } from "./room-viewport";
import type { View } from "./room-view";
import {
  clampPosition,
  demoRoom,
  effects,
  layer,
  preset,
  presetName,
  paletteName,
  palettes,
  recolor,
  recipes,
  speaker,
  type Layer,
  type Speaker,
  type Studio,
} from "./studio";

const demo = demoRoom();
const name = (s: string) => s[0].toUpperCase() + s.slice(1).replace(/[A-Z]/g, (c) => " " + c);
const hex = (rgb: Rgb) => "#" + rgb.map((c) => c.toString(16).padStart(2, "0")).join("");
const initial = (settings: Settings): Studio =>
  settings.studio.layers.length
    ? settings.studio
    : {
        perTrack: settings.studio.perTrack,
        speakers: settings.studio.speakers.length
          ? settings.studio.speakers
          : [0, 1].map((i) => speaker(settings.room.size, i)),
        layers: preset("Electronic"),
      };

export function MusicStudio({ settings, status, online }: { settings: Settings; status: Status; online: boolean }) {
  const [draft, setDraft] = useState(() => initial(settings));
  const [revision, setRevision] = useState(settings.revision);
  const [mode, setMode] = useState(settings.input.effect === "studio" ? "Live" : "Test");
  const [view, setView] = useState<View>("Orbit");
  const [selected, select] = useState(0);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [simulation, setSimulation] = useState<VirtualOutput>();
  const [simulationError, setSimulationError] = useState("");
  const [demoSpeakers, setDemoSpeakers] = useState(() => [0, 1].map((i) => speaker(demo.size, i)));
  const dragStart = useRef<Speaker | undefined>(undefined);
  const live = mode === "Live";
  const showcase = mode === "Demo";
  const room = showcase ? demo : settings.room;
  const output = useLightOutput(live && online);
  const current = live ? output : simulation;
  const speakers = showcase ? demoSpeakers : draft.speakers;
  const active = speakers[selected];
  const basePreset = useMemo(() => presetName(draft.layers), [draft.layers]);
  const scheme = useMemo(() => paletteName(draft.layers), [draft.layers]);
  const activePreset = live ? current?.music?.preset : null;
  const activeLayers = useMemo(
    () => (activePreset ? preset(activePreset) : (live ? settings.studio : draft).layers),
    [activePreset, live, settings.studio, draft],
  );
  const wave = activeLayers.find((l) => l.enabled && l.effect === "shockwave");
  const dirty = JSON.stringify(draft) !== JSON.stringify(settings.studio) || settings.input.effect !== "studio";
  const conflict = revision !== settings.revision;
  const meter = current?.music;
  const request = useRef({ room, studio: draft });
  request.current = { room, studio: { ...draft, speakers } };
  useEffect(() => {
    if (live || !online) return;
    setSimulation(undefined);
    const controller = new AbortController();
    const start = performance.now();
    let timer: ReturnType<typeof setTimeout>;
    async function render() {
      try {
        if (document.hidden) return;
        const next = await api<VirtualOutput>(
          "studio/preview",
          "POST",
          { ...request.current, time: (performance.now() - start) / 1000 },
          controller.signal,
        );
        if (!controller.signal.aborted) {
          setSimulation(next);
          setSimulationError("");
        }
      } catch (e) {
        if (!controller.signal.aborted) setSimulationError((e as Error).message);
      } finally {
        if (!controller.signal.aborted) timer = setTimeout(render, 85);
      }
    }
    void render();
    return () => {
      controller.abort();
      clearTimeout(timer);
    };
  }, [mode, live, online]);
  function editSpeakers(next: Speaker[]) {
    if (showcase) setDemoSpeakers(next);
    else setDraft({ ...draft, speakers: next });
  }
  function update(patch: Partial<Speaker>) {
    editSpeakers(speakers.map((s, i) => (i === selected ? { ...s, ...patch } : s)));
  }
  function layers(next: Layer[]) {
    setDraft({ ...draft, layers: next });
  }
  async function save(speakersOnly = false) {
    setSaving(true);
    setError("");
    try {
      const next = await api<Settings>("config", "PATCH", {
        expectedRevision: revision,
        changes: speakersOnly ? { studio: { speakers: draft.speakers } } : { studio: draft, input: { effect: "studio" } },
      });
      acceptSettings(next);
      setRevision(next.revision);
      if (speakersOnly) return;
      setDraft(next.studio);
      setMode("Live");
      select(0);
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setSaving(false);
    }
  }
  return (
    <div className="room-layout studio">
      <section className="surface room-stage workspace-stage">
        <div className="room-toolbar">
          <div className="room-views">
            {["Live", "Test", "Demo"].map((m) => (
              <button
                key={m}
                aria-pressed={mode === m}
                onClick={() => {
                  setMode(m);
                  select(0);
                }}
              >
                {m}
              </button>
            ))}
          </div>
          <select aria-label="View" value={view} onChange={(e) => setView(e.target.value as View)}>
            {["Front", "Orbit", "Top", "Side"].map((v) => (
              <option key={v}>{v}</option>
            ))}
          </select>
        </div>
        <RoomViewport
          status={status}
          online={online}
          simulated={!live}
          tvPreview={false}
          room={room}
          view={view}
          background={0.45}
          output={current}
          speakers={live ? settings.studio.speakers : speakers}
          wave={
            live && settings.input.effect !== "studio"
              ? undefined
              : { speed: settings.lighting.flashes && wave?.intensity ? wave.speed : 0 }
          }
          interaction={
            live
              ? { editing: false }
              : {
                  editing: true,
                  rotate: false,
                  selected: active ? ["@" + selected] : [],
                  onSelect: (id) => {
                    if (id.startsWith("@")) select(Number(id.slice(1)));
                  },
                  onDragStart: () => {
                    dragStart.current = active;
                    return true;
                  },
                  onDrag: (_, p) => update({ position: clampPosition(p, room.size) }),
                  onDragEnd: () => {
                    dragStart.current = undefined;
                  },
                  onDragCancel: () => {
                    if (dragStart.current) update(dragStart.current);
                  },
                }
          }
        />
        <div className="studio-meter" aria-label="32 frequency bands">
          {Array.from({ length: 32 }, (_, i) => (
            <i key={i} style={{ height: Math.max(3, (meter?.bands[i] ?? 0) * 100) + "%" }} />
          ))}
        </div>
        <div className="room-toolbar">
          <span>{live ? "Music Assistant · " + status.musicConnection : "Test signal · virtual output only"}</span>
          <span>
            {meter?.bpm ?? "—"} BPM · {Math.round((meter?.energy ?? 0) * 100)}% energy
          </span>
        </div>
        {!live && simulationError && <p className="error">{simulationError}</p>}
      </section>
      <aside className="room-sidebar">
        <section className="surface room-panel">
          <div className="room-heading">
            <h2>Music Studio</h2>
            <button
              className="studio-save"
              disabled={saving || !online || conflict || !dirty || !draft.layers.length}
              onClick={() => save()}
            >
              {saving ? "Saving…" : "Apply scene"}
            </button>
          </div>
          {settings.input.mode === "video" && <p>Choose Music, Auto or Hybrid in Source settings for live playback.</p>}
          {live && dirty && <p>Live shows the saved output. Switch to Test to preview edits.</p>}
          {showcase && (
            <p>Demo lights and speakers are temporary. Apply saves layers with your own room and speaker positions.</p>
          )}
          {conflict && <p role="alert">Settings changed elsewhere. Reload before saving.</p>}
          {error && (
            <p className="error" role="alert">
              {error}
            </p>
          )}
          <label>
            Change on each track
            <select
              value={draft.perTrack}
              onChange={(e) => setDraft({ ...draft, perTrack: e.target.value as Studio["perTrack"] })}
            >
              <option value="off">Off · keep my scene</option>
              <option value="preset">Preset only</option>
              <option value="palette">Colors only</option>
              <option value="both">Preset and colors</option>
            </select>
          </label>
          {draft.perTrack !== "off" && (
            <small>
              Starts with your scene. After 3 seconds of sound, loudness, bass and treble guide the choice for the
              track.
            </small>
          )}
          {live && settings.input.effect === "studio" && settings.studio.perTrack !== "off" && meter && (
            <div className="studio-now">
              <strong>
                {[
                  meter.preset ?? presetName(settings.studio.layers) ?? "Custom",
                  meter.palette ?? paletteName(settings.studio.layers) ?? "Custom colors",
                ].join(" · ")}
              </strong>
              {meter.analyzing && <small>Listening…</small>}
              {!meter.hasTitle && <small>No track title. Changes follow stream starts.</small>}
            </div>
          )}
          <label>
            {draft.perTrack === "both" || draft.perTrack === "preset" ? "Starting preset" : "Preset"}
            <select
              value={basePreset ?? ""}
              onChange={(e) => {
                const next = preset(e.target.value);
                layers(draft.layers.length ? recolor(next, draft.layers[0].palette) : next);
              }}
            >
              {!basePreset && (
                <option value="" disabled>
                  Custom layers
                </option>
              )}
              {Object.keys(recipes).map((k) => (
                <option key={k}>{k}</option>
              ))}
            </select>
          </label>
          <div className="room-heading">
            <span>{draft.perTrack === "both" || draft.perTrack === "palette" ? "Starting colors" : "Colors"}</span>
            {!scheme && <small>Custom</small>}
          </div>
          <div className="studio-colors" role="group" aria-label="Color scheme">
            {Object.entries(palettes).map(([key, colors]) => (
              <button
                key={key}
                aria-pressed={scheme === key}
                disabled={!draft.layers.length}
                onClick={() => layers(recolor(draft.layers, colors))}
              >
                <span style={{ background: "linear-gradient(100deg," + colors.map(hex).join(",") + ")" }} />
                {key}
              </button>
            ))}
          </div>
          <div className="room-heading">
            <small>Test previews your starting scene.</small>
            <button
              onClick={() => {
                setDraft(initial(settings));
                setRevision(settings.revision);
                setError("");
                select(0);
              }}
            >
              {conflict ? "Reload" : "Reset"}
            </button>
          </div>
          <small>Some effects change rapidly. Disable Flashes to suppress beat waves and pulses.</small>
        </section>
        <section className="surface room-panel">
          <details>
            <summary>Speakers · {speakers.length}</summary>
            {!showcase && <button
              disabled={saving || !online || conflict || JSON.stringify(speakers) === JSON.stringify(settings.studio.speakers)}
              onClick={() => save(true)}
            >Save speakers only</button>}
            <button
              disabled={speakers.length >= 8}
              onClick={() => {
                if (live) setMode("Test");
                editSpeakers([...speakers, speaker(room.size, speakers.length)]);
                select(speakers.length);
              }}
            >
              Add speaker
            </button>
            {live ? (
              <button onClick={() => setMode("Test")}>Edit speaker positions</button>
            ) : active ? (
              <>
                <select aria-label="Speaker" value={selected} onChange={(e) => select(Number(e.target.value))}>
                  {speakers.map((s, i) => (
                    <option value={i} key={i}>
                      {i + 1} · {s.name}
                    </option>
                  ))}
                </select>
                <div className="room-inline">
                  <input
                    type="text"
                    aria-label="Speaker name"
                    maxLength={32}
                    value={active.name}
                    onChange={(e) => update({ name: e.target.value })}
                  />
                  <button
                    onClick={() => {
                      editSpeakers(speakers.filter((_, i) => i !== selected));
                      select(0);
                    }}
                  >
                    Remove
                  </button>
                </div>
                <div className="studio-xyz">
                  {active.position.map((n, i) => (
                    <label key={i}>
                      {"XYZ"[i]} · m
                      <input
                        type="number"
                        step="0.01"
                        min={0}
                        max={room.size[i]}
                        value={n}
                        onChange={(e) => {
                          const p = structuredClone(active.position);
                          p[i] = Number(e.target.value);
                          update({ position: clampPosition(p, room.size) });
                        }}
                      />
                    </label>
                  ))}
                </div>
                <small>
                  Drag the XYZ handles or enter metres from the front left floor corner. Shockwave starts at every
                  speaker.
                </small>
              </>
            ) : (
              <p>Shockwave starts at the TV until you add a speaker.</p>
            )}
          </details>
        </section>
        <section className="surface room-panel">
          <details>
            <summary>Advanced · {draft.layers.length} layers</summary>
            <button disabled={draft.layers.length >= 16} onClick={() => layers([...draft.layers, layer("shockwave")])}>
              Add layer
            </button>
            {draft.layers.map((item, i, all) => (
              <LayerEditor
                key={i}
                item={item}
                lights={settings.room.lights}
                change={(patch) => layers(all.map((l, j) => (i === j ? { ...l, ...patch } : l)))}
                remove={() => layers(all.filter((_, j) => i !== j))}
                up={
                  i
                    ? () => {
                        const next = all.slice();
                        next.splice(i, 1);
                        next.splice(i - 1, 0, item);
                        layers(next);
                      }
                    : undefined
                }
              />
            ))}
          </details>
        </section>
      </aside>
    </div>
  );
}

function LayerEditor({
  item,
  lights,
  change,
  remove,
  up,
}: {
  item: Layer;
  lights: Settings["room"]["lights"];
  change: (patch: Partial<Layer>) => void;
  remove: () => void;
  up?(): void;
}) {
  const controls = [
    ["intensity", 0, 1],
    ["sensitivity", 0.1, 4],
    ["speed", 0.25, 4],
    ["decay", 0.05, 2],
    ["direction", -180, 180],
  ] as const;
  return (
    <details className="studio-layer">
      <summary>
        <span style={{ background: "linear-gradient(90deg," + item.palette.map(hex).join(",") + ")" }} />
        {name(item.effect)} · {item.enabled ? name(item.target) : "Off"}
      </summary>
      <div className="room-heading">
        <label className="studio-toggle">
          <input type="checkbox" checked={item.enabled} onChange={(e) => change({ enabled: e.target.checked })} />
          Enabled
        </label>
        <button disabled={!up} onClick={up}>
          Move up
        </button>
        <button onClick={remove}>Remove</button>
      </div>
      <label>
        Effect
        <select value={item.effect} onChange={(e) => change({ effect: e.target.value as Layer["effect"] })}>
          {effects.map((v) => (
            <option value={v} key={v}>
              {name(v)}
            </option>
          ))}
        </select>
      </label>
      <div className="studio-pair">
        <label>
          Lights
          <select value={item.target} onChange={(e) => change({ target: e.target.value as Layer["target"] })}>
            {["all", "points", "strips", "matrices", "panels", "selection"].map((v) => (
              <option key={v} value={v}>
                {name(v)}
              </option>
            ))}
          </select>
        </label>
        <label>
          Blend
          <select value={item.blend} onChange={(e) => change({ blend: e.target.value as Layer["blend"] })}>
            {["screen", "add", "max", "normal"].map((v) => (
              <option key={v} value={v}>
                {name(v)}
              </option>
            ))}
          </select>
        </label>
      </div>
      {item.effect === "chase" && (
        <div>
          <p>Panel route · {item.route.length ? item.route.map((i) => i + 1).join(" → ") : "assembly order"}</p>
          <div className="room-views">
            {Array.from({ length: Math.max(9, ...lights.map((l) => l.strip?.panels?.tiles.length ?? 0)) }, (_, i) => (
              <button key={i} disabled={item.route.length >= 64} onClick={() => change({ route: [...item.route, i] })}>
                {i + 1}
              </button>
            ))}
            <button onClick={() => change({ route: item.route.slice(0, -1) })}>Undo</button>
            <button onClick={() => change({ route: [] })}>Clear</button>
          </div>
        </div>
      )}
      {item.target === "selection" &&
        lights.map((l) => (
          <label key={l.id} className="studio-toggle">
            <input
              type="checkbox"
              checked={item.ids.includes(l.id)}
              onChange={(e) =>
                change({ ids: e.target.checked ? [...item.ids, l.id] : item.ids.filter((id) => id !== l.id) })
              }
            />
            {l.name}
          </label>
        ))}
      <div className="studio-pair">
        {item.palette.map((color, i) => (
          <label key={i}>
            Color {i + 1}
            <input
              type="color"
              value={hex(color)}
              onChange={(e) => {
                const palette = structuredClone(item.palette);
                palette[i] = e.target.value
                  .slice(1)
                  .match(/../g)!
                  .map((n) => parseInt(n, 16)) as Rgb;
                change({ palette });
              }}
            />
          </label>
        ))}
      </div>
      {controls.map(([key, min, max]) =>
        key === "direction" && item.effect !== "directionalSweep" ? null : (
          <label key={key}>
            <span className="room-heading">
              {name(key)}{" "}
              <output>
                {item[key].toFixed(2)}
                {key === "decay"
                  ? " s"
                  : key === "direction"
                    ? "°"
                    : key === "speed" && item.effect === "shockwave"
                      ? "× · " + (3 * item.speed).toFixed(2) + " m/s"
                      : ""}
              </output>
            </span>
            <input
              type="range"
              min={min}
              max={max}
              step={key === "direction" ? 1 : 0.05}
              value={item[key]}
              onChange={(e) => change({ [key]: Number(e.target.value) })}
            />
          </label>
        ),
      )}
    </details>
  );
}
