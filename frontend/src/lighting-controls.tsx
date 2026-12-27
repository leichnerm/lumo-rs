import { changeLevel, levelsFor, usesMusicLevels } from "./levels";
import { palettes } from "./studio";
import { type PointerEvent, useEffect, useRef, useState } from "react";
import { acceptSettings, api, ApiError, type Lighting, type RoomStyle, type ResponseTuning, type Settings, type VirtualOutput, useLumo } from "./model";

const algorithmOptions = [
  ["baseColors", "Base colors"],
  ["flashDetection", "Flash detection"],
  ["motion", "Motion tracking"],
  ["opticalFlow", "Optical flow"],
  ["radiance", "Firelight and waves"],
  ["stabilize", "Still picture stabilization"],
] satisfies [keyof Lighting["algorithms"], string][];

const sliders = [
  ["brightness", "Brightness", 1],
  ["dynamics", "Dynamics", 1],
  ["immersion", "Immersion", 1],
  ["saturation", "Saturation", 2],
  ["floor", "Brightness floor", 1],
] as const;

const responseFields = [
  ["attack", "Base attack (s)", 5],
  ["release", "Base release (s)", 5],
  ["cut", "Cut response", 1],
  ["flashSensitivity", "Flash sensitivity", 2],
  ["flashAttack", "Flash attack (s)", 1],
  ["flashDecay", "Flash decay (s)", 2],
  ["flashGain", "Flash gain", 1],
  ["flashLimit", "Flash peak limit", 1],
] satisfies [keyof ResponseTuning, string, number][];

type MusicEffect = Settings["input"]["effect"];

const styles = [
  ["halo", "Halo", "soft wash"],
  ["flow", "Flow", "moving gradients"],
  ["echo", "Echo", "speaker waves"],
  ["aurora", "Aurora", "light curtains"],
  ["relief", "Spectrum", "frequency bands"],
  ["stage", "Stage", "room sweeps"],
] as const satisfies readonly (readonly [RoomStyle, string, string])[];

function toggle<T>(set: T[], item: T) {
  return set.includes(item) ? set.filter(value => value !== item) : [...set, item];
}

function StyleSample({ id, colors }: { id: RoomStyle; colors: Lighting["musicColors"] }) {
  const gradient = `linear-gradient(110deg, rgb(${colors[0]}), rgb(${colors[1]}), rgb(${colors[0]}))`;
  return <span aria-hidden="true" className={`style-sample sample-${id}`} style={{backgroundImage: gradient}}>
    {id === "relief" && Array.from({length: 16}, (_, i) =>
      <i key={i} style={{animationDelay: `-${(i * 13) % 17 / 10}s`, height: `${20 + i * 41 % 70}%`}} />)}
  </span>;
}

type Edit = {
  music?: boolean;
  effect?: MusicEffect;
  revision: number;
  owner: number[];
  lighting: Lighting;
  preview: boolean;
};

export function LightingForm({ settings, online, active, meter }: { meter: VirtualOutput["music"]; settings: Settings; online: boolean; active: boolean }) {
  const [draft, setDraft] = useState<Edit | null>(null);
  const [saving, setSaving] = useState(false);
  const [notice, setNotice] = useState("");
  const [error, setError] = useState("");
  const [previewError, setPreviewError] = useState("");
  const pending = useRef<Edit | null>(null);
  const committing = useRef(false);
  const pointer = useRef<AbortController | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const conflict = draft !== null && draft.revision !== settings.revision;
  const lighting = draft?.lighting ?? settings.lighting;
  const flowAvailable = useLumo(state => state.status?.flowAvailable);
  const algorithms = lighting.algorithms;
  const musicActive = useLumo(state => state.status?.musicActive);
  const music = draft?.music ?? usesMusicLevels(settings.input.mode, musicActive);
  const displayed = { ...lighting, ...levelsFor(lighting, music) };
  const effect = draft?.effect ?? settings.input.effect;
  const roomStyle = styles.some(([id]) => id === effect);
  const perTrack = roomStyle ? lighting.musicPerTrack : "off";
  const autoStyle = perTrack === "both" || perTrack === "preset";
  const autoColors = perTrack === "both" || perTrack === "palette";
  const previewing = Boolean(draft?.preview && active && online && !conflict);
  const previewOwner = previewing ? draft?.owner : undefined;

  useEffect(() => {
    if (!previewOwner) return;
    let closed = false;
    let request: Promise<void> | undefined;
    let last: Edit | null = null;
    let lastSent = 0;
    setPreviewError("");

    function preview() {
      const edit = pending.current;
      if (!edit || edit.owner !== previewOwner || request ||
          (edit === last && performance.now() - lastSent < 750)) return;
      last = edit;
      lastSent = performance.now();
      request = api<void>("lighting/preview", "PUT", {
        owner: edit.owner, expectedRevision: edit.revision, lighting: edit.lighting,
      }, AbortSignal.timeout(1500)).then(() => {
        if (!closed) setPreviewError("");
      }).catch((failure) => {
        if (!closed) {
          setPreviewError(failure instanceof ApiError ? failure.message : "Live preview is unavailable.");
        }
      }).finally(() => { request = undefined; });
    }

    preview();
    const interval = setInterval(preview, 100);
    return () => {
      closed = true;
      clearInterval(interval);
      // Clear after any in-flight update. The service also expires previews if the tab disappears.
      void Promise.resolve(request).then(() =>
        api("lighting/preview", "DELETE", { owner: previewOwner }, AbortSignal.timeout(1500))
      ).catch(() => undefined);
    };
  }, [previewOwner]);

  useEffect(() => () => {
    clearTimeout(timer.current);
    pointer.current?.abort();
  }, []);

  useEffect(() => {
    if (online && !conflict) return;
    clearTimeout(timer.current);
    pointer.current?.abort();
    pointer.current = null;
    const edit = pending.current;
    if (edit?.preview && !committing.current) {
      const stopped = { ...edit, preview: false };
      pending.current = stopped;
      setDraft(stopped);
    }
  }, [online, conflict]);

  function update(edit: Edit | null) {
    pending.current = edit;
    setDraft(edit);
  }

  function discard() {
    clearTimeout(timer.current);
    update(null);
    setError("");
    setNotice("");
  }

  async function save() {
    clearTimeout(timer.current);
    const edit = pending.current;
    const current = useLumo.getState();
    if (!edit || committing.current || current.connection !== "online" ||
        current.settings?.revision !== edit.revision) return;
    if ((!edit.effect || edit.effect === current.settings.input.effect) && JSON.stringify(edit.lighting) === JSON.stringify(current.settings.lighting)) {
      discard();
      return;
    }
    committing.current = true;
    setSaving(true);
    setError("");
    try {
      acceptSettings(await api<Settings>("config", "PATCH", {
        expectedRevision: edit.revision,
        changes: { lighting: edit.lighting, ...(edit.effect && { input: { effect: edit.effect } }) },
      }));
      update(null);
      setNotice("Saved");
    } catch (failure) {
      update({ ...edit, preview: false });
      setError(failure instanceof ApiError ? failure.message : "The local server could not be reached.");
      if (failure instanceof ApiError && failure.status === 409) {
        try {
          acceptSettings(await api<Settings>("config"));
        } catch {
          setError("Settings changed. Current settings could not be loaded.");
        }
      }
    } finally {
      committing.current = false;
      setSaving(false);
    }
  }

  function change<K extends keyof Lighting>(key: K, value: Lighting[K], preview = false) {
    const current = useLumo.getState();
    if (!current.settings || current.connection !== "online" || committing.current ||
        (pending.current && pending.current.revision !== current.settings.revision)) return;
    const previous = pending.current;
    const base = previous?.lighting ?? current.settings.lighting;
    const profile = previous?.music ?? music;
    update({
      music: profile,
      effect: previous?.effect,
      revision: current.settings.revision,
      owner: previous?.preview ? previous.owner : Array.from(crypto.getRandomValues(new Uint32Array(4))),
      lighting: (key === "brightness" || key === "dynamics") && typeof value === "number"
        ? changeLevel(base, profile, key, value)
        : { ...base, [key]: value },
      preview,
    });
    setNotice("");
    setError("");
    clearTimeout(timer.current);
    if (!preview) void save();
    else if (!pointer.current) timer.current = setTimeout(save, 320);
  }

  function selectEffect(effect: MusicEffect) {
    update({ music: true, lighting, revision: settings.revision, preview: false, owner: [], effect });
    void save();
  }

  function beginSlider(event: PointerEvent<HTMLInputElement>) {
    if (!event.isPrimary || event.button !== 0 || committing.current) return;
    clearTimeout(timer.current);
    pointer.current?.abort();
    const gesture = new AbortController();
    pointer.current = gesture;
    const id = event.pointerId;
    function finish(cancel: boolean) {
      gesture.abort();
      pointer.current = null;
      if (cancel) discard();
      else timer.current = setTimeout(save, 0);
    }
    window.addEventListener("pointerup", (event) => {
      if (event.pointerId === id) finish(false);
    }, { signal: gesture.signal });
    window.addEventListener("pointercancel", (event) => {
      if (event.pointerId === id) finish(true);
    }, { signal: gesture.signal });
    window.addEventListener("blur", () => finish(true), { once: true, signal: gesture.signal });
  }

  const fields = sliders.map(([key, label, max]) => (
        <label key={key} className="slider">
          {label} <output>{Math.round(displayed[key] * 100)}%</output>
          <input type="range" aria-label={label}
            disabled={key === "immersion" && !lighting.flashes} min="0" max={max} step="0.01"
            value={displayed[key]} aria-valuetext={`${Math.round(displayed[key] * 100)}%`}
            onPointerDown={beginSlider}
            onChange={(event) => change(key, event.target.valueAsNumber, true)}
            onBlur={(event) => {
              if (!event.currentTarget.closest("fieldset")?.contains(event.relatedTarget) &&
                  !pointer.current && pending.current?.preview) void save();
            }}
            onKeyDown={(event) => {
              if (event.key === "Escape" && pending.current?.preview && !committing.current) {
                pointer.current?.abort();
                pointer.current = null;
                discard();
              }
            }} />
        </label>
      ));

  return <section className="surface controls">
    <div className="lighting-heading">
      <h2>{music ? "Music" : settings.input.mode === "hybrid" ? "Hybrid" : "Movie"} lighting</h2>
      <span role="status">{saving ? "Saving…" : conflict ? "" : draft
        ? !online || !draft.preview ? "Unsaved" : previewError || "Previewing"
        : notice}</span>
    </div>
    <fieldset disabled={!online || conflict}>
      {fields.slice(0, 2)}
      {music ? <>
        <label>{autoStyle ? "Starting style" : "Music style"}
          <select disabled={saving || Boolean(draft)} value={effect}
            onChange={event => selectEffect(event.target.value as MusicEffect)}>
            {styles.map(([id, name, description]) => <option key={id} value={id}>{name} · {description}</option>)}
            <option value="smooth">Smooth</option>
            <option value="spectrum">Spectrum Classic</option>
            <option value="pulse">Pulse</option>
            <option value="studio" disabled={!settings.studio.layers.length}>Music Studio</option>
          </select>
        </label>
        <details className="style-gallery">
          <summary>Preview styles</summary>
          <div className="style-grid">
            {styles.map(([id, name]) =>
              <button type="button" key={id} aria-pressed={effect === id} disabled={saving || Boolean(draft)}
                onClick={() => selectEffect(id)}>
                <StyleSample id={id} colors={lighting.musicColors} />{name}
              </button>)}
          </div>
          <small>Illustrations use your starting colors. Select a style to apply it.</small>
        </details>
        {(effect === "relief" || autoStyle) && <label>Spectrum layout
          <select value={lighting.spectrumLayout} disabled={saving}
            onChange={event => change("spectrumLayout", event.target.value as Lighting["spectrumLayout"])}>
            <option value="bars">Bars</option><option value="mirror">Mirrored</option>
            <option value="radial">Radial</option><option value="waterfall">Waterfall</option>
          </select>
        </label>}
        {roomStyle && <label>On each track
          <select disabled={saving || Boolean(draft)} value={perTrack}
            onChange={event => change("musicPerTrack", event.target.value as Lighting["musicPerTrack"])}>
            <option value="off">Keep my settings</option>
            <option value="preset">Change style</option>
            <option value="palette">Change colors</option>
            <option value="both">Change style and colors</option>
          </select>
        </label>}
        {perTrack !== "off" && <>
          {meter && (meter.style || meter.palette) && <small>
            {[meter.style === "relief" ? "Spectrum" : meter.style && meter.style[0].toUpperCase() + meter.style.slice(1),
              meter.palette, !meter.analyzing && meter.reason].filter(Boolean).join(" · ")}
          </small>}
          {meter?.analyzing && <small>Listening for 15 seconds of music…</small>}
          {meter && !meter.hasTitle && <small>No track title. Changes follow stream starts.</small>}
        </>}
        {perTrack !== "off" && <details className="style-gallery">
          <summary>Favorites</summary>
          <small>Only selected favorites are used. Leave a group empty to allow all.</small>
          {autoStyle && <div className="style-grid" role="group" aria-label="Favorite styles">
            {styles.map(([id, name]) => <button key={id} type="button" aria-pressed={lighting.favoriteStyles.includes(id)}
              disabled={saving || (id === "echo" && !lighting.flashes && !lighting.favoriteStyles.includes(id))}
              onClick={() => change("favoriteStyles", toggle(lighting.favoriteStyles, id))}>{name}</button>)}
          </div>}
          {autoStyle && !lighting.flashes && <small>Echo needs Flashes. Flow covers an Echo-only selection while waves are disabled.</small>}
          {autoColors && <div className="live-palettes" role="group" aria-label="Favorite palettes">
            {Object.entries(palettes).map(([name, colors]) => <button type="button" key={name} disabled={saving}
              aria-pressed={lighting.favoritePalettes.includes(name)}
              onClick={() => change("favoritePalettes", toggle(lighting.favoritePalettes, name))}>
              <span style={{backgroundImage: `linear-gradient(100deg, rgb(${colors[0]}), rgb(${colors[1]}))`}} />{name}
            </button>)}
          </div>}
        </details>}
        {effect === "pulse" && <small>{lighting.flashes ? "Pulse can flash rapidly." : "Pulses are disabled in Advanced lighting."}</small>}
        {autoColors && <small>Starting colors</small>}
        {roomStyle && <div className="live-palettes" role="group" aria-label="Music palette">
          {Object.entries(palettes).map(([name, colors]) => (
            <button type="button" key={name} disabled={saving}
              aria-pressed={String(colors) === String(lighting.musicColors)}
              onClick={() => change("musicColors", colors)}>
              <span style={{ backgroundImage: `linear-gradient(100deg, rgb(${colors[0]}), rgb(${colors[1]}))` }} />
              {name}
            </button>
          ))}
        </div>}
        {(autoStyle && meter?.style ? meter.style === "echo" : effect === "echo") && <small>{!lighting.flashes ? "Enable Flashes in Advanced lighting to allow waves." :
          settings.studio.speakers.length ? "Waves start at your speakers." : "Waves start at the TV until you place speakers."}</small>}
        <a href="#music">Speakers and Music Studio</a>
      </> : <>
        <label>Movie style
          <select value={lighting.movieStyle} onChange={event => change("movieStyle", event.target.value as Lighting["movieStyle"])}>
            <option value="halo">Halo · soft screen glow</option>
            <option value="flow">Flow · moving gradients</option>
            <option value="aurora">Aurora · screen curtains</option>
            <option value="classic">Classic · original effects</option>
          </select>
        </label>
        <details className="style-gallery">
          <summary>Preview styles</summary>
          <div className="style-grid">
            {(["halo", "flow", "aurora"] as const).map(id =>
              <button type="button" key={id} disabled={saving} aria-pressed={lighting.movieStyle === id}
                onClick={() => change("movieStyle", id)}>
                <StyleSample id={id} colors={[[40, 90, 193], [255, 164, 87]]} />{id[0].toUpperCase() + id.slice(1)}
              </button>)}
          </div>
          <small>Sample screen colors. Select a style to apply it.</small>
        </details>
        {lighting.movieStyle !== "classic" && <small>Screen colors only. Flashes and motion accents are suppressed.</small>}
        {(lighting.movieStyle === "flow" || lighting.movieStyle === "classic") && <label>Color mode
        <select value={lighting.mode} onChange={(event) => change("mode", event.target.value as Lighting["mode"])}>
          <option value="natural">Natural</option><option value="cinematic">Cinematic</option><option value="vibrant">Vibrant</option>
        </select>
      </label>}
      </>}
      <details className="algorithm-options">
        <summary>Advanced lighting</summary>
        <div className="lighting-options">
          {fields.slice(music || lighting.movieStyle !== "classic" ? 3 : 2)}
      {(music || lighting.movieStyle === "classic") && <label className="power"><input type="checkbox" checked={lighting.flashes}
        onChange={(event) => change("flashes", event.target.checked)} /> Flashes</label>}
      {music ? <small>Enable flashes for Echo waves, Pulse and Studio beat effects.</small> : lighting.movieStyle === "classic" && <small>Enable flashes and raise Immersion for motion, firelight and waves.</small>}
      {!music && <details className="algorithm-options">
        <summary>Algorithms</summary>
        <small>Turn off analysis steps to isolate an effect or reduce CPU use.</small>
        {algorithmOptions.map(([key, label]) => {
          const unavailable = key === "opticalFlow" && (!flowAvailable || !algorithms.motion);
          return <label className="power" key={key}>
            <input type="checkbox" disabled={saving || unavailable} checked={!unavailable && algorithms[key]}
              onChange={event => change("algorithms", { ...algorithms, [key]: event.target.checked })} />
            {label}
          </label>;
        })}
        {!algorithms.baseColors && <small>Only effects and fixed lights remain visible.</small>}
        {!algorithms.flashDetection && <small>Flash detection also supplies blast waves.</small>}
        <small>{!flowAvailable ? "Optical flow requires a build with --features flow."
          : !algorithms.motion ? "Enable motion tracking to use optical flow."
          : algorithms.opticalFlow ? "Flow uses regional tracking as a fallback."
          : "Regional tracking only."}</small>
      </details>}
      <details className="lighting-response">
        <summary>Advanced response</summary>
        {responseFields.filter(([key]) => !music && lighting.movieStyle === "classic" || key === "attack" || key === "release" || music && effect === "pulse" && (key === "flashGain" || key === "flashLimit")).map(([field, label, max]) => {
          const automatic = field === "attack" || field === "release";
          return <label key={field}>{label}
            <input key={lighting.response[field]} type="number" min="0" max={max} step="0.001" required={!automatic}
              placeholder={automatic ? "Auto" : undefined} defaultValue={lighting.response[field] ?? ""}
              onKeyDown={(event) => { if (event.key === "Enter") event.currentTarget.blur(); }}
              onBlur={(event) => {
                const input = event.currentTarget;
                const value = Number.isFinite(input.valueAsNumber) ? input.valueAsNumber : null;
                if (value === lighting.response[field] && !input.validity.badInput) return;
                if (!input.validity.valid || committing.current) {
                  if (!input.validity.valid) {
                    setError(`${label} must be between 0 and ${max} in steps of 0.001.`);
                  }
                  input.value = String(lighting.response[field] ?? "");
                  return;
                }
                change("response", { ...lighting.response, [field]: value });
              }} />
          </label>;
        })}
      </details>
        </div>
      </details>
    </fieldset>
    {conflict && <p role="alert" className="error">Settings changed. Load the current values to edit again.</p>}
    {!conflict && error && <p role="alert" className="error">{error}</p>}
    {(conflict || (draft && !draft.preview && !saving)) && <div className="actions">
      {conflict ? <button type="button" onClick={discard}>Load current</button>
        : <>
          <button type="button" disabled={!online} onClick={save}>Retry save</button>
          <button type="button" onClick={discard}>Discard</button>
        </>}
    </div>}
  </section>;
}
