import { levelsFor, usesMusicLevels } from "./levels";
import { PanelEditor } from "./panel-editor";
import { AssignDevices } from "./devices";
import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { acceptSettings, api, ApiError, type LightOverrides, type Mapping, type PointLight, type Room, type Settings, type Status, type Strip, type Vec3, type VirtualOutput, useLumo } from "./model";
import { atTvEdge, previewStrip, ledCell, type StripEdit, moveLights, screenSize, subtract, withGeometry } from "./room-geometry";
import { useDraftSample, useRoomPreview } from "./room-preview";
import type { diagnostics } from "./navigation";
import type { View } from "./room-view";

import { RoomViewport } from "./room-viewport";
import { SceneInspector, ScenePalette, useScene } from "./vision";

type LayoutEdit = { room: Room; detached: Map<string, string> };

const views: View[] = ["Orbit", "Top", "Front", "Side"];
const axes = ["X", "Y", "Z"] as const;
const modeNames = { natural: "Natural", cinematic: "Cinematic", vibrant: "Vibrant" };

function newLightId() {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  return "light-" + Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

export function RoomWorkspace({ settings, status, online, mode, section, lighting }: {
  settings: Settings; status: Status; online: boolean; mode: "Live" | "Room" | "Inspector";
  section?: typeof diagnostics[number]["name"]; lighting: (meter: VirtualOutput["music"]) => ReactNode;
}) {
  const editing = mode === "Room";
  const inspecting = mode === "Inspector";
  const [selected, setSelected] = useState<string[]>([]);
  const [view, setView] = useState<View>("Orbit");
  const [tvPreview, setTvPreview] = useState(() => {
    try { return localStorage.getItem("lumo.tvPreview") !== "off"; }
    catch { return true; }
  });
  const [background, setBackground] = useState(0.35);
  const [rotate, setRotate] = useState(false);
  const [snap, setSnap] = useState("0.1");
  const [heatmap, setHeatmap] = useState(true);
  const [fullscreen, setFullscreen] = useState(false);
  const [draft, setDraft] = useState<Room>();
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [history, setHistory] = useState<{ undo: LayoutEdit[]; redo: LayoutEdit[] }>({ undo: [], redo: [] });
  const drag = useRef<{ room: Room; next: Room; ids: string[]; revision: number } | null>(null);
  const transaction = useRef(false);
  const lastRoom = useRef(settings.room);
  const committed = settings.room;
  const [stripEdit, setStripEdit] = useState<StripEdit>();
  const preview = editing && stripEdit ? previewStrip(committed, stripEdit) : undefined;
  const room = editing ? draft ?? preview?.room ?? committed : committed;
  const ids = selected.filter((id) => room.lights.some((light) => light.id === id));
  const primary = room.lights.find((light) => light.id === ids[0]);
  const singleStrip = ids.length === 1 && !!primary?.strip;
  const lights = room.lights.filter((light) => ids.includes(light.id));
  const active = online && status.processingActive;
  const editable = editing && online && !saving;
  const scene = useScene(status, online);
  const { output, weights } = useRoomPreview(active, editing && heatmap && !fullscreen && !draft && !preview && primary?.mapping.kind !== "fixed" ? primary?.id : undefined);
  const current = output?.revision === settings.revision ? output : undefined;
  const editingPosition = editing && active && (!!draft || !!preview) && !saving && primary?.mapping.kind !== "fixed";
  const draftSample = useDraftSample(editingPosition ? primary?.id : undefined, primary?.position, settings.revision, primary?.strip);
  const draftState = draftSample && draftSample.generation === status.capture.generation ? draftSample : undefined;
  const candidateMap = editingPosition ? draftState : weights;
  const map = heatmap && candidateMap?.revision === settings.revision && candidateMap.sceneRevision === settings.revision
    && candidateMap.generation === status.capture.generation ? candidateMap : undefined;
  const displayed = current && draftState && primary ? {
    ...current,
    lights: current.lights.map((light) => light.id === primary.id
      ? { ...light, rgb: draftState.rgb, pixels: draftState.pixels, brightness: draftState.brightness, sampledRgb: draftState.sampledRgb, flash: 0 }
      : light),
  } : current;
  const lightState = displayed?.lights.find((light) => light.id === primary?.id);

  useEffect(() => {
    const changed = JSON.stringify(lastRoom.current) !== JSON.stringify(committed);
    lastRoom.current = committed;
    if (changed && !transaction.current) {
      drag.current = null;
      setStripEdit(undefined);
      setDraft(undefined);
      setHistory({ undo: [], redo: [] });
    }
  }, [committed]);

  useEffect(() => {
    if (editing && online) return;
    if (drag.current) {
      drag.current = null;
      setDraft(undefined);
    }
  }, [editing, online]);

  async function commit(next: Room, action: "edit" | "undo" | "redo" = "edit", expectedRevision = settings.revision) {
    if (!online || transaction.current) return false;
    if (preview?.error && action === "edit") {
      setError(preview.error);
      return false;
    }
    if (JSON.stringify(committed) === JSON.stringify(next)) {
      setStripEdit(undefined);
      setDraft(undefined);
      return true;
    }
    transaction.current = true;
    setSaving(true);
    setError("");
    setDraft(next);
    try {
      const detached = new Map<string, string>();
      for (const d of settings.devices) {
        if (d.light && !next.lights.some(l => l.id === d.light)) detached.set(d.id, d.light);
      }
      const previous = { room: committed, detached };
      const restore = action === "edit" ? undefined : history[action].at(-1)?.detached;
      const devices = restore?.size ? settings.devices.map(d =>
        d.light === null && restore.has(d.id) ? { ...d, light: restore.get(d.id) } : d) : undefined;
      const updated = await api<Settings>("config", "PATCH", {
        expectedRevision, changes: { room: next, devices },
      });
      const current = useLumo.getState().settings;
      if (current && current.revision > updated.revision && JSON.stringify(current.room) !== JSON.stringify(updated.room)) {
        setHistory({ undo: [], redo: [] });
        setError("The saved layout was superseded by another client.");
        return false;
      }
      setStripEdit(undefined);
      lastRoom.current = updated.room;
      acceptSettings(updated);
      setHistory(({ undo, redo }) => {
        if (action === "undo") return { undo: undo.slice(0, -1), redo: [...redo, previous] };
        if (action === "redo") return { undo: [...undo, previous], redo: redo.slice(0, -1) };
        return { undo: [...undo.slice(-39), previous], redo: [] };
      });
      return true;
    } catch (reason) {
      if (reason instanceof ApiError && reason.status === 409) {
        try {
          const latest = await api<Settings>("config");
          if (JSON.stringify(latest.room) !== JSON.stringify(committed)) setHistory({ undo: [], redo: [] });
          lastRoom.current = latest.room;
          acceptSettings(latest);
        } catch { /* The connection manager refreshes the settings on reconnect. */ }
        setError("Settings changed in another client. Review the current layout and try again.");
      } else {
        setError(reason instanceof Error ? reason.message : String(reason));
      }
      return false;
    } finally {
      transaction.current = false;
      setDraft(undefined);
      setSaving(false);
    }
  }

  async function select(id: string, extend: boolean) {
    if (drag.current || transaction.current) return;
    if (preview && (extend || id !== stripEdit?.id) && !await commit(room)) return;
    setSelected((current) => !id ? [] : !extend ? [id]
      : current.includes(id) ? current.filter((entry) => entry !== id) : [...current, id]);
  }

  async function addLight(kind: "point" | "strip" | "matrix" | "panel" | "duplicate" = "point") {
    const duplicate = kind === "duplicate";
    if (room.lights.length + (duplicate ? lights.length : 1) > 128) return;
    const copies: PointLight[] = duplicate ? lights.map((light) => ({
      ...light, id: newLightId(), name: [...light.name].slice(0, 75).join("") + " copy",
      position: [...light.position],
    })) : [{
      id: newLightId(), name: "New light",
      position: subtract([room.size[0] * 0.6, room.size[1] * 0.65, room.size[2] * 0.45], room.tv.center),
      mapping: { kind: "spatial" }, overrides: {},
    }];
    if (kind === "matrix" || kind === "strip" || kind === "panel") {
      const remaining = room.lights.reduce((n, l) => n - (l.strip?.count ?? 0), 1024);
      if (!remaining) return setError("The room already has 1024 LEDs.");
      const [, height] = screenSize(room.tv.diagonalInches);
      const side = Math.min(8, Math.floor(Math.sqrt(remaining)), 1 + Math.floor(Math.min(room.size[0], room.size[1]) / 0.04));
      const matrix = kind === "matrix" ? { columns: side, rows: side, serpentine: false, tilt: 0 } : undefined;
      const count = matrix ? side * side : Math.min(remaining, 60, Math.floor(room.size[0] / 0.02) + 1);
      const halfHeight = matrix ? (side - 1) * 0.02 : 0;
      const y = Math.min(room.size[1] - halfHeight, room.tv.center[1] + height / 2 + 0.09 + halfHeight);
      const center: Vec3 = [room.size[0] / 2, y, room.tv.center[2]];
      copies[0].name = matrix ? "LED matrix" : "LED strip";
      copies[0].position = subtract(center, room.tv.center);
      copies[0].strip = { matrix, mode: "addressable", count, spacingMm: matrix ? 40 : 20, yaw: 0, pitch: 0, tint: [255, 255, 255] };
      if (kind === "panel") {
        copies[0].name = "Light panels";
        copies[0].position[1] = Math.min(room.size[1] - 0.1, y + 0.1) - room.tv.center[1];
        copies[0].strip = { ...copies[0].strip, count: 1, spacingMm: 100,
          panels: { tiles: [{ x: 0, y: 0, angle: 0, sides: 6 }], tilt: 0 } };
      }
    }
    let next = { ...room, lights: [...room.lights, ...copies] };
    const first = copies[0];
    const copyIds = copies.map((light) => light.id);
    if (duplicate) {
      const [x, y, z] = first.position;
      const before = next;
      next = moveLights(next, copyIds, first.id, [x + 0.15, y, z], 0);
      if (next.lights.find((light) => light.id === first.id)?.position[0] === x) {
        next = moveLights(before, copyIds, first.id, [x - 0.15, y, z], 0);
      }
    }
    if (await commit(next)) setSelected(copyIds);
  }

  function changeSelected(change: (light: PointLight) => PointLight) {
    void commit({ ...room, lights: room.lights.map((light) => ids.includes(light.id) ? change(light) : light) });
  }

  function startDrag(id: string) {
    if (!editable || transaction.current || preview?.error) return false;
    setError("");
    drag.current = { room, next: room, ids: ids.includes(id) ? ids : [id], revision: settings.revision };
    return true;
  }

  function moveDrag(id: string, position: Vec3, strip?: Strip) {
    const current = drag.current;
    if (!current) return;
    if (strip) {
      const light = current.room.lights.find(l => l.id === id);
      if (!light?.strip) return;
      const rotated = previewStrip(current.room, { id, strip, position: light.position });
      setError(rotated.error ?? "");
      if (rotated.error) return;
      current.next = rotated.room;
    } else {
      current.next = moveLights(current.room, current.ids, id, position, Number(snap), snap === "surface");
    }
    setDraft(current.next);
  }

  function finishDrag() {
    const current = drag.current;
    drag.current = null;
    if (current) void commit(current.next, "edit", current.revision);
  }

  useEffect(() => {
    function keyboard(event: KeyboardEvent) {
      if (event.key === "Escape" && fullscreen) {
        setFullscreen(false);
        return;
      }
      if (!editable || fullscreen || drag.current || (event.target instanceof HTMLElement &&
        event.target.closest("input, textarea, select, [contenteditable=true]"))) return;
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "z") {
        const action = event.shiftKey ? "redo" : "undo";
        const next = history[action].at(-1);
        if (next) { event.preventDefault(); void commit(next.room, action); }
      }
    }
    window.addEventListener("keydown", keyboard);
    return () => window.removeEventListener("keydown", keyboard);
  });

  function saveGeometry(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    const vector = (prefix: string) => axes.map((axis) => Number(data.get(prefix + axis))) as Vec3;
    void commit(withGeometry(room, vector("size"), {
      center: vector("center"), diagonalInches: Number(data.get("diagonal")),
    }));
  }

  return <div className="room-layout">
    <section className={fullscreen ? "room-stage room-fullscreen" : "surface room-stage workspace-stage"} aria-label="Room preview">
      <div className="room-toolbar">
        {!fullscreen && <div className="room-views" aria-label="Camera view">
          {views.map((name) => <button key={name} type="button" aria-pressed={name === view}
            onClick={() => { if (!drag.current) setView(name); }}>{name}</button>)}
        </div>}
        {!fullscreen && editing && singleStrip && <div className="room-views" aria-label={primary?.strip?.panels ? "Panel tool" : primary?.strip?.matrix ? "Matrix tool" : "Strip tool"}>
          <button type="button" aria-pressed={!rotate} onClick={() => setRotate(false)}>Move</button>
          <button type="button" aria-pressed={rotate} onClick={() => setRotate(true)}>Rotate</button>
        </div>}
        <label title="Turn off to stop video requests while keeping lights live">
          <input type="checkbox" checked={tvPreview} onChange={event => {
            const enabled = event.currentTarget.checked;
            setTvPreview(enabled);
            try { localStorage.setItem("lumo.tvPreview", enabled ? "on" : "off"); }
            catch { /* Storage may be disabled. Keep the current view usable. */ }
          }} /> TV preview
        </label>
        <button type="button" onClick={() => { if (!drag.current) setFullscreen(!fullscreen); }}>
          {fullscreen ? "Exit preview" : "Fullscreen preview"}
        </button>
      </div>
      <RoomViewport speakers={settings.studio.speakers} tvPreview={tvPreview} status={status} online={online} room={room} view={view} background={background}
        output={displayed} weights={editing && !fullscreen ? map : undefined}
        interaction={!fullscreen && editable && !preview?.error ? {
          editing: true, rotate: rotate && singleStrip, selected: ids, onSelect: select, onDragStart: startDrag, onDrag: moveDrag, onDragEnd: finishDrag,
          onDragCancel: () => { drag.current = null; setDraft(undefined); },
        } : { editing: false }} />
      {editing && !fullscreen && <div className="room-toolbar room-viewport-settings">
        <label>Background light <input aria-label="Background light" type="range" min="0" max="1" step="0.05"
          value={background} onChange={(event) => setBackground(event.target.valueAsNumber)} /></label>
        <label>Snap <select value={snap} onChange={(event) => { if (!drag.current) setSnap(event.target.value); }}>
          <option value="0">Off</option><option value="0.1">0.1 m grid</option><option value="0.25">0.25 m grid</option>
          <option value="surface">Room surfaces</option>
        </select></label>
        <label><input type="checkbox" checked={heatmap} onChange={(event) => setHeatmap(event.target.checked)} /> Sampling map</label>
      </div>}
      {!fullscreen && online && (scene || (status.state !== "off" && status.capture.error)) &&
        <div className="live-scene">
          {status.state !== "off" && status.capture.error && <p className="error">{status.capture.error}</p>}
          {scene && <ScenePalette palette={scene.palette} strip />}
        </div>}
    </section>
    <aside className="workspace-panel" aria-label="Workspace controls">
      <nav className="workspace-nav panel-nav" aria-label="Workspace mode">
        <a href="#live" aria-current={mode === "Live" ? "page" : undefined}>Lighting</a>
        <a href="#room" aria-current={editing ? "page" : undefined}>Room</a>
        <a href="#inspector" aria-current={inspecting ? "page" : undefined}>Inspector</a>
      </nav>
      <div hidden={mode !== "Live"}>
        {lighting(current?.music)}
      </div>
      {inspecting && section && !fullscreen && <SceneInspector section={section} settings={settings} status={status} online={online} scene={scene} />}
      {editing && <div className="room-sidebar">
        <section className="surface room-panel">
          <div className="room-heading">
            <h2>Lights</h2>
            <div className="actions">
              <button type="button" disabled={!editable || room.lights.length >= 128} onClick={() => void addLight()}>Add light</button>
              <button type="button" disabled={!editable || room.lights.length >= 128} onClick={() => void addLight("strip")}>Add strip</button>
              <button type="button" disabled={!editable || room.lights.length >= 128} onClick={() => void addLight("matrix")}>Add matrix</button>
              <button type="button" disabled={!editable || room.lights.length >= 128} onClick={() => void addLight("panel")}>Add panel</button>
            </div>
          </div>
          <ul className="room-light-list">
            {room.lights.map((light) => {
              const state = current?.lights.find((item) => item.id === light.id);
              return <li key={light.id}>
                <div className="room-light-entry">
                  <input type="checkbox" checked={ids.includes(light.id)} aria-label={`Select ${light.name}`}
                    onChange={() => select(light.id, true)} />
                  <button type="button" aria-pressed={ids.includes(light.id)} onClick={() => select(light.id, false)}>
                    <span className="light-swatch" aria-hidden="true" style={{
                      background: state ? `rgb(${state.rgb.map((v) => Math.round(v * 255)).join(" ")} / ${Math.max(0.15, state.brightness)})` : "#282c34",
                    }} />
                    {light.name}{light.strip && ` · ${light.strip.count} ${light.strip.panels ? (light.strip.count === 1 ? "panel" : "panels") : "LEDs"}`}
                  </button>
                  <output>{state ? `${Math.round(state.brightness * 100)}%` : "—"}</output>
                </div>
              </li>;
            })}
          </ul>
          <div className="actions">
            <button type="button" disabled={!editable || !ids.length || room.lights.length + ids.length > 128}
              onClick={() => void addLight("duplicate")}>Duplicate</button>
            <button type="button" disabled={!editable || !ids.length}
              onClick={() => { void commit({ ...room, lights: room.lights.filter((light) => !ids.includes(light.id)) }); }}>Delete</button>
            <button type="button" disabled={!editable || !history.undo.length} onClick={() => void commit(history.undo.at(-1)!.room, "undo")}>Undo</button>
            <button type="button" disabled={!editable || !history.redo.length} onClick={() => void commit(history.redo.at(-1)!.room, "redo")}>Redo</button>
          </div>
          <div role="status" className="room-message">{saving ? "Saving layout…" : !online ? "Connection lost" : ""}</div>
          {error && <p className="error" role="alert">{error}</p>}
        </section>

        {primary && <section className="surface room-panel">
          <h2>{ids.length === 1 ? primary.name : `${ids.length} lights selected`}</h2>
          {ids.length === 1 && (!primary.strip || (primary.strip.mode === "addressable" && !primary.strip.panels)) && <AssignDevices settings={settings} light={primary.id} disabled={!editable || !!draft} />}
          {primary.strip && !primary.strip.panels && <StripPreview strip={primary.strip} state={lightState} />}
          {primary.strip && ids.length === 1 && <StripControls
            edit={(!draft && stripEdit) || { id: primary.id, position: primary.position, strip: primary.strip }}
            room={committed} center={primary.position} disabled={!editable || !!draft} dirty={!!preview || !!draft}
            warning={preview?.error} shifted={preview?.shifted}
            update={next => { setError(""); setStripEdit(next); }}
            reset={() => { setError(""); setStripEdit(undefined); }}
            apply={() => void commit(room)} />}
          <LightControls key={JSON.stringify([settings.revision, ids])}
            primary={primary} selected={lights} disabled={!editable || !!preview?.error} settings={settings} change={changeSelected}
            move={(target) => void commit(moveLights(room, ids, primary.id, target, 0))} />
          {lightState && <dl className="light-readouts">
            <dt>Output RGB</dt><dd>{lightState.rgb.map((v) => Math.round(v * 255)).join(", ")}</dd>
            {lightState.sampledRgb && <><dt>Sampled RGB</dt><dd>{lightState.sampledRgb.map((v) => Math.round(v * 255)).join(", ")}</dd></>}
            {current?.ambientRgb && <><dt>Ambient RGB</dt><dd>{current.ambientRgb.map((v) => Math.round(v * 255)).join(", ")}</dd></>}
            {draftState && <><dt>Preview brightness</dt><dd>{Math.round(lightState.brightness * 100)}%</dd></>}
            <dt>Flash</dt><dd>{Math.round(lightState.flash * 100)}%</dd>
          </dl>}
        </section>}

        <form className="surface room-panel" key={JSON.stringify([room.size, room.tv])} onSubmit={saveGeometry}>
          <h2>Room and TV</h2>
          <fieldset disabled={!editable}>
            <VectorFields title="Room size (m)" prefix="size" values={room.size} labels={["Width", "Height", "Depth"]} min={0.1} max={100} />
            <VectorFields title="TV center from room origin (m)" prefix="center" values={room.tv.center} min={0} max={100} />
            <label>TV diagonal (in) <input name="diagonal" type="number" step="any" min={1} max={500}
              defaultValue={room.tv.diagonalInches} required /></label>
            <button type="submit">Save room and TV</button>
          </fieldset>
        </form>
      </div>}
    </aside>
    {mode === "Live" && <VirtualLights settings={settings} running={status.processingActive} output={current} />}
  </div>;
}

function VirtualLights({ settings, running, output }: { settings: Settings; running: boolean; output?: VirtualOutput }) {
  return <section className="surface info virtual-lights">
    <h2>Virtual lights</h2>
    <ul className="lights">
      {settings.room.lights.map((light) => {
        const state = output?.lights.find((state) => state.id === light.id);
        const brightness = state?.brightness ?? 0;
        const channels = state?.rgb.map((v) => Math.round(v * brightness ** (1 / 2.2) * 255)) ?? [0, 0, 0];
        return <li key={light.id}>
          <div className="light-label">
            <span className="light-swatch" style={{ backgroundColor: `rgb(${channels.join(" ")})` }} aria-hidden="true" />
            {light.name}
          </div>
          <span>{state || !running ? `${Math.round(brightness * 100)}%` : "—"}</span>
        </li>;
      })}
    </ul>
  </section>;
}

function VectorFields({ title, prefix, values, labels = axes, min, max }: {
  title: string; prefix: string; values: Vec3; labels?: readonly string[]; min: number; max: number;
}) {
  return <div className="room-vector">
    <span>{title}</span>
    <div>{axes.map((axis, i) => <label key={axis}>{labels[i]}
      <input type="number" name={prefix + axis} min={min} max={max} step="any"
        defaultValue={Number(values[i].toFixed(4))} required />
    </label>)}</div>
  </div>;
}

const mappings: { kind: Mapping["kind"]; label: string }[] = [
  { kind: "spatial", label: "Spatial" }, { kind: "edge", label: "Edge" }, { kind: "ambient", label: "Ambient" },
  { kind: "custom", label: "Custom region" }, { kind: "fixed", label: "Fixed RGB" },
];

function EffectSlider({ title, value, save }: {
  title: string; value: number | undefined; save: (value: number) => void;
}) {
  const [draft, setDraft] = useState(value);
  const input = useRef<HTMLInputElement>(null);
  // Native change commits once on release, while input updates the percentage.
  useEffect(() => {
    const slider = input.current!;
    const commit = () => save(slider.valueAsNumber / 100);
    slider.addEventListener("change", commit);
    return () => slider.removeEventListener("change", commit);
  }, [save]);
  return <label>
    {title} · {draft === undefined ? "Mixed" : Math.round(draft * 100) + "%"}
    <input ref={input} type="range" min={0} max={100} step={1} aria-label={title}
      defaultValue={Math.round((value ?? 0.3) * 100)}
      onInput={event => setDraft(event.currentTarget.valueAsNumber / 100)} />
  </label>;
}

function LightControls({ primary, selected, disabled, settings, change, move }: {
  primary: PointLight; selected: PointLight[]; disabled: boolean; settings: Settings;
  change: (modify: (light: PointLight) => PointLight) => void; move: (target: Vec3) => void;
}) {
  const music = usesMusicLevels(settings.input.mode, useLumo(state => state.status?.musicActive));
  const mapping = selected.every((light) => light.mapping.kind === primary.mapping.kind) ? primary.mapping.kind : "";
  const overrides = primary.overrides;
  const shared = <K extends keyof LightOverrides>(key: K) => selected.every((light) =>
    (light.overrides[key] ?? null) === (overrides[key] ?? null)) ? overrides[key] ?? null : undefined;
  const rect = primary.mapping.kind === "custom" ? primary.mapping.rect : [0.25, 0.25, 0.75, 0.75] as const;
  const [region, setRegion] = useState<readonly number[]>(rect);
  const [regionError, setRegionError] = useState("");
  const regionDrag = useRef<[number, number] | null>(null);
  const sameRegion = selected.every((light) => light.mapping.kind === "custom" && JSON.stringify(light.mapping.rect) === JSON.stringify(rect));
  const sameColor = primary.mapping.kind === "fixed" &&
    selected.every((light) => light.mapping.kind === "fixed" && JSON.stringify(light.mapping) === JSON.stringify(primary.mapping));

  function changeOverride<K extends keyof LightOverrides>(name: K, value: LightOverrides[K]) {
    change((light) => ({ ...light, overrides: { ...light.overrides, [name]: value } }));
  }

  function updateRegion(next: readonly number[]) {
    const [left, top, right, bottom] = next;
    if (!(left >= 0 && top >= 0 && right <= 1 && bottom <= 1 && left < right && top < bottom)) {
      setRegionError("Use a nonempty region within the screen.");
      return;
    }
    setRegionError("");
    change((light) => ({ ...light, mapping: { kind: "custom", rect: [left, top, right, bottom] } }));
  }

  return <fieldset disabled={disabled}>
    {selected.length === 1 && <form className="room-inline" onSubmit={(event) => {
      event.preventDefault();
      const name = String(new FormData(event.currentTarget).get("name")).trim();
      if (name) change((light) => ({ ...light, name }));
    }}>
      <label>Name <input type="text" name="name" defaultValue={primary.name} maxLength={80} required /></label>
      <button type="submit">Rename</button>
    </form>}
    {(selected.length > 1 || !primary.strip) && <form className="room-position" onSubmit={(event) => {
      event.preventDefault();
      const data = new FormData(event.currentTarget);
      move(axes.map((axis) => Number(data.get("position" + axis))) as Vec3);
    }}>
      <VectorFields key={primary.position.join(",")} title={selected.length > 1 ? `${primary.name} position from TV (m)` : "Position from TV (m)"}
        prefix="position" values={primary.position} min={-100} max={100} />
      <button type="submit">Move {selected.length > 1 ? "selection" : "light"}</button>
    </form>}
    <label>Mapping <select value={mapping} onChange={(event) => {
      const kind = event.target.value as Mapping["kind"];
      change((light) => ({ ...light, mapping: kind === "fixed" ? { kind, rgb: [255, 255, 255] }
        : kind === "custom" ? { kind, rect: [0.25, 0.25, 0.75, 0.75] } : { kind } }));
    }}>
      {!mapping && <option value="" disabled>Mixed</option>}
      {mappings.map(({ kind, label }) => <option key={kind} value={kind}>{label}</option>)}
    </select></label>
    {mapping === "fixed" && <form className="room-inline" onSubmit={(event) => {
      event.preventDefault();
      const hex = String(new FormData(event.currentTarget).get("rgb"));
      const rgb = [1, 3, 5].map((i) => Number.parseInt(hex.slice(i, i + 2), 16)) as Vec3;
      change((light) => ({ ...light, mapping: { kind: "fixed", rgb } }));
    }}>
      <label>{sameColor ? "Fixed color" : "Fixed color (mixed)"} <input type="color" name="rgb" defaultValue={
        primary.mapping.kind === "fixed" ? "#" + primary.mapping.rgb.map((v) => v.toString(16).padStart(2, "0")).join("") : "#ffffff"
      } /></label>
      <button type="submit">Apply color</button>
    </form>}
    {mapping === "custom" && <form className="room-position" onSubmit={(event) => {
      event.preventDefault();
      updateRegion(region);
    }}>
      <span>{sameRegion ? "Sampling region" : "Sampling region (mixed)"}</span>
      <div className="room-region" aria-hidden="true" onPointerDown={(event) => {
        if (disabled || event.button !== 0) return;
        const bounds = event.currentTarget.getBoundingClientRect();
        regionDrag.current = [(event.clientX - bounds.left) / bounds.width, (event.clientY - bounds.top) / bounds.height];
        event.currentTarget.setPointerCapture(event.pointerId);
      }} onPointerMove={(event) => {
        if (!regionDrag.current) return;
        const bounds = event.currentTarget.getBoundingClientRect();
        const point = (v: number) => Math.max(0, Math.min(1, Math.round(v * 1000) / 1000));
        const [x, y] = regionDrag.current.map(point);
        const u = point((event.clientX - bounds.left) / bounds.width);
        const v = point((event.clientY - bounds.top) / bounds.height);
        setRegion([Math.min(x, u), Math.min(y, v), Math.max(x, u), Math.max(y, v)]);
      }} onPointerUp={() => { regionDrag.current = null; }} onPointerCancel={() => { regionDrag.current = null; }}>
        <div style={{ left: `${region[0] * 100}%`, top: `${region[1] * 100}%`,
          width: `${Math.max(0, region[2] - region[0]) * 100}%`, height: `${Math.max(0, region[3] - region[1]) * 100}%` }} />
      </div>
      <div className="room-region-fields">
        {["Left", "Top", "Right", "Bottom"].map((name, i) => <label key={name}>{name}
          <input type="number" min={0} max={1} step="any" required value={Number.isFinite(region[i]) ? region[i] : ""}
            onChange={(event) => {
              const value = event.target.valueAsNumber;
              setRegion((current) => current.map((v, index) => i === index ? value : v));
            }} />
        </label>)}
      </div>
      <button type="submit">Apply region</button>
      {regionError && <p className="error" role="alert">{regionError}</p>}
    </form>}
    {selected.every(light => light.strip?.mode === "addressable" && light.strip.count > 1) &&
      <fieldset>
        <legend>Pixel effects</legend>
        {([["noise", "Noise"], ["shimmer", "Shimmer"], ["waves", "Color waves"]] as const)
          .map(([key, title]) => {
            const level = overrides[key] ?? 0.3;
            const same = selected.every(light => (light.overrides[key] ?? 0.3) === level);
            return <EffectSlider key={key} title={title} value={same ? level : undefined}
              save={value => changeOverride(key, value)} />;
          })}
        <small>0% turns an effect off. Requires Flashes, Firelight and waves, and a dynamic scene mapping.</small>
      </fieldset>}
    <details>
      <summary>Individual controls</summary>
      <label>Color mode <select value={shared("mode") === undefined ? "mixed" : shared("mode") ?? ""}
        onChange={(event) => changeOverride("mode", (event.target.value || null) as LightOverrides["mode"])}>
        {shared("mode") === undefined && <option value="mixed" disabled>Mixed</option>}
        <option value="">Inherit ({modeNames[settings.lighting.mode]})</option>
        {Object.entries(modeNames).map(([id, name]) => <option key={id} value={id}>{name}</option>)}
      </select></label>
      {([
        ["gain", "Intensity gain", 0, 2, 1],
        ["dynamics", "Dynamics", 0, 1, levelsFor(settings.lighting, music).dynamics],
        ["saturation", "Saturation", 0, 2, settings.lighting.saturation],
        ["floor", "Brightness floor", 0, 1, settings.lighting.floor],
        ["ambient", "Ambient blend", 0, 1, undefined],
        ["radius", "Sampling radius (m)", 0.02, 10, undefined],
        ["flashSensitivity", "Flash sensitivity", 0, 2, settings.lighting.response.flashSensitivity],
      ] as const).map(([key, title, min, max, inherited]) => <label key={key}>{title}
        <input type="number" min={min} max={max} step="any" defaultValue={shared(key) ?? ""}
          placeholder={shared(key) === undefined ? "Mixed" : inherited === undefined ? "Auto" : `Inherit (${inherited})`}
          onBlur={(event) => {
            const raw = event.target.value;
            const value = raw === "" ? null : event.target.valueAsNumber;
            if (event.target.validity.valid && value !== shared(key) && (raw !== "" || shared(key) !== undefined)) changeOverride(key, value);
          }}
          onKeyDown={(event) => { if (event.key === "Enter") event.currentTarget.blur(); }} />
      </label>)}
      <form className="room-position" onSubmit={(event) => {
        event.preventDefault();
        const data = new FormData(event.currentTarget);
        const gains = ["R", "G", "B"].map((channel) => Number(data.get("gain" + channel))) as Vec3;
        changeOverride("rgbGains", gains);
      }}>
        <div className="room-vector">
          <span>{selected.every((light) => JSON.stringify(light.overrides.rgbGains ?? null) === JSON.stringify(overrides.rgbGains ?? null))
            ? "RGB correction gains" : "RGB correction gains (mixed)"}</span>
          <div>{["R", "G", "B"].map((channel, i) => <label key={channel}>{channel}
            <input name={"gain" + channel} type="number" min={0} max={2} step="any" required defaultValue={overrides.rgbGains?.[i] ?? 1} />
          </label>)}</div>
        </div>
        <div className="actions">
          <button type="submit">Apply gains</button>
          <button type="button" onClick={() => changeOverride("rgbGains", null)}>Reset gains</button>
        </div>
      </form>
      <label>Flashes <select value={shared("flashes") === undefined ? "mixed" : shared("flashes")?.toString() ?? ""}
        onChange={(event) => changeOverride("flashes", event.target.value === "" ? null : event.target.value === "true")}>
        {shared("flashes") === undefined && <option value="mixed" disabled>Mixed</option>}
        <option value="">Inherit</option><option value="true">Follow global</option><option value="false">Disabled</option>
      </select></label>
    </details>
  </fieldset>;
}

function StripPreview({ strip, state }: { strip: Strip; state?: VirtualOutput["lights"][number] }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const context = ref.current?.getContext("2d");
    if (!context) return;
    for (let i = 0; i < strip.count; i++) {
      const pixel = state?.pixels?.[i] ?? state;
      const channels = pixel?.rgb.map(v => Math.round(v * pixel.brightness ** (1 / 2.2) * 255));
      context.fillStyle = channels ? `rgb(${channels.join(" ")})` : "#21262d";
      context.fillRect(...ledCell(strip, i), 1, 1);
    }
  }, [strip, state]);
  return <div className="strip-preview">
    <canvas ref={ref} width={strip.matrix?.columns ?? strip.count} height={strip.matrix?.rows ?? 1}
      className={strip.matrix ? "matrix-preview" : undefined}
      aria-label={strip.matrix ? "Live LED matrix" : "Live LED colors in strip order"} />
    <small className="room-heading"><span>{strip.matrix ? "LED 1 · top left" : "LED 1"}</span>{strip.count > 1 && <span>{strip.matrix ? strip.count + " LEDs" : "LED " + strip.count}</span>}</small>
  </div>;
}

function StripControls({ edit, room, center, dirty, disabled, warning, shifted, update, reset, apply }: {
  edit: StripEdit; room: Room; center: Vec3; dirty: boolean; disabled: boolean; warning?: string; shifted?: boolean;
  update: (next: StripEdit) => void; reset: () => void; apply: () => void;
}) {
  const { strip, position } = edit;
  const change = (patch: Partial<Strip>) => update({ ...edit, strip: { ...strip, ...patch } });
  const { matrix, panels } = strip;
  const plane = matrix ?? panels;
  const resize = (columns: number, rows: number) => {
    if (matrix) change({ matrix: { ...matrix, columns, rows }, count: columns * rows });
  };
  const length = ((matrix?.columns ?? strip.count) - 1) * strip.spacingMm / 1000;
  const number = (v: number) => Number.isFinite(v) ? v : "";
  return <fieldset disabled={disabled}>
    <form className="strip-controls" onSubmit={event => {
      event.preventDefault();
      if (!warning) apply();
    }}>
      {panels ? <PanelEditor key={edit.id} tiles={panels.tiles}
        update={tiles => change({ panels: { ...panels, tiles }, count: tiles.length })} /> : matrix ? <label>Wiring
        <select value={matrix.serpentine ? "snake" : "rows"} onChange={event => change({ matrix: { ...matrix, serpentine: event.target.value === "snake" } })}>
          <option value="rows">Rows · left to right</option>
          <option value="snake">Serpentine · alternate rows</option>
        </select>
      </label> : <label>Strip mode
        <select value={strip.mode} onChange={event => change({ mode: event.target.value as Strip["mode"] })}>
          <option value="addressable">Addressable RGB</option>
          <option value="uniform">Single RGB color</option>
          <option value="monochrome">Monochrome · brightness only</option>
        </select>
      </label>}
      {strip.mode === "monochrome" && <label>LED color<input type="color" name="tint"
        value={"#" + strip.tint.map(v => v.toString(16).padStart(2, "0")).join("")}
        onChange={event => change({ tint: [1, 3, 5].map(i => parseInt(event.target.value.slice(i, i + 2), 16)) as Vec3 })} /></label>}
      <div className="strip-grid">
        {panels ? null : matrix ? <>
          <label>Columns<input type="number" min="1" max="1024" required value={number(matrix.columns)}
            onChange={e => resize(e.target.valueAsNumber, matrix.rows)} /></label>
          <label>Rows<input type="number" min="1" max="1024" required value={number(matrix.rows)}
            onChange={e => resize(matrix.columns, e.target.valueAsNumber)} /></label>
        </> : <label>LED count<input type="number" min="1" max="1024" required value={number(strip.count)}
          onChange={e => change({ count: e.target.valueAsNumber })} /></label>}
        <label>{panels ? "Side" : "Spacing"} (mm)<input type="number" min="0.1" max="1000" step="any" required value={number(strip.spacingMm)}
          onChange={e => change({ spacingMm: e.target.valueAsNumber })} /></label>
      </div>
      {!panels && <div className="room-heading">
        <output>{Number.isFinite(length) && length >= 0 && (!matrix || matrix.rows >= 1) ? length.toFixed(3) + (matrix ? " × " + ((matrix.rows - 1) * strip.spacingMm / 1000).toFixed(3) + " m" : " m span") : "—"}</output>
        {!matrix && <button type="button" onClick={() => change({ yaw: strip.yaw > 0 ? strip.yaw - 180 : strip.yaw + 180, pitch: -strip.pitch })}>Reverse LEDs</button>}
      </div>}
      <div>Place around TV
        <div className="strip-presets">
          {(["Above", "Below", "Left", "Right"] as const).map(edge =>
            <button type="button" key={edge} aria-label={edge + " TV"} onClick={() => update(atTvEdge(room, edit, edge))}>{edge}</button>)}
        </div>
      </div>
      {!plane && <div className="strip-presets">
        {([["Horizontal", 0, 0], ["Vertical", 0, 90], ["Depth", 90, 0]] as const).map(([label, yaw, pitch]) =>
          <button type="button" key={label} aria-pressed={strip.yaw === yaw && strip.pitch === pitch}
            onClick={() => change({ yaw, pitch })}>{label}</button>)}
      </div>}
      {(["yaw", "pitch", "tilt"] as const).map(key => {
        if (key === "tilt" && !plane) return null;
        const value = key === "tilt" ? plane!.tilt : strip[key];
        const setAngle = (angle: number) => key === "tilt"
          ? panels ? change({ panels: { ...panels, tilt: angle } }) : change({ matrix: { ...matrix!, tilt: angle } })
          : change({ [key]: angle });
        const max = key === "yaw" || (plane && key === "pitch") ? 180 : 90;
        const label = key === "yaw" ? "Yaw" : key === "tilt" ? "Tilt" : plane ? "Roll" : "Pitch";
        return <div key={key} className="strip-angle">
          <span>{label}</span>
          <input type="range" min={-max} max={max} aria-label={label + " slider"} value={number(value)}
            onChange={event => setAngle(event.target.valueAsNumber)} />
          <input type="number" aria-label={label + " (°)"} min={-max} max={max} step="any" required value={number(value)}
            onChange={event => setAngle(event.target.valueAsNumber)} />°
        </div>;
      })}
      <div className="room-vector">
        <span>{panels ? "First panel" : matrix ? "Matrix" : "Strip"} center from TV (m)</span>
        <div>{axes.map((axis, i) => <label key={axis}>{axis}
          <input type="number" name={"position" + axis} step="any" required value={number(Number(position[i].toFixed(6)))}
            onChange={event => {
              const next: Vec3 = [...position];
              next[i] = event.target.valueAsNumber;
              update({ ...edit, position: next });
            }} />
        </label>)}</div>
      </div>
      {shifted && <small>Adjusted to fit the room. Final center ({center.map(v => v.toFixed(3)).join(", ")}) m.</small>}
      {warning && <span className="error" role="alert">{warning}</span>}
      <div className="room-heading">
        <small role="status">{dirty ? "Unsaved preview" : "Saved"}</small>
        <div className="actions">
          <button type="button" disabled={!dirty} onClick={reset}>Reset</button>
          <button type="submit" disabled={!dirty || !!warning}>Apply {panels ? "panels" : matrix ? "matrix" : "strip"}</button>
        </div>
      </div>
    </form>
  </fieldset>;
}
