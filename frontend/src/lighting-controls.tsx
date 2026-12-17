import { type PointerEvent, useEffect, useRef, useState } from "react";
import { acceptSettings, api, ApiError, type Lighting, type ResponseTuning, type Settings, useLumo } from "./model";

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

type Edit = {
  revision: number;
  owner: number[];
  lighting: Lighting;
  preview: boolean;
};

export function LightingForm({ settings, online, active }: { settings: Settings; online: boolean; active: boolean }) {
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
    if (JSON.stringify(edit.lighting) === JSON.stringify(current.settings.lighting)) {
      discard();
      return;
    }
    committing.current = true;
    setSaving(true);
    setError("");
    try {
      acceptSettings(await api<Settings>("config", "PATCH", {
        expectedRevision: edit.revision,
        changes: { lighting: edit.lighting },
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
    update({
      revision: current.settings.revision,
      owner: previous?.preview ? previous.owner : Array.from(crypto.getRandomValues(new Uint32Array(4))),
      lighting: { ...(previous?.lighting ?? current.settings.lighting), [key]: value },
      preview,
    });
    setNotice("");
    setError("");
    clearTimeout(timer.current);
    if (!preview) void save();
    else if (!pointer.current) timer.current = setTimeout(save, 320);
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

  return <section className="surface controls">
    <div className="lighting-heading">
      <h2>Lighting</h2>
      <span role="status">{saving ? "Saving…" : conflict ? "" : draft
        ? !online || !draft.preview ? "Unsaved" : previewError || "Previewing"
        : notice}</span>
    </div>
    <fieldset disabled={!online || conflict}>
      <label>Color mode
        <select value={lighting.mode} onChange={(event) => change("mode", event.target.value as Lighting["mode"])}>
          <option value="natural">Natural</option><option value="cinematic">Cinematic</option><option value="vibrant">Vibrant</option>
        </select>
      </label>
      {sliders.map(([key, label, max]) => (
        <label key={key} className="slider">
          {label} <output>{Math.round(lighting[key] * 100)}%</output>
          <input type="range" aria-label={label}
            disabled={key === "immersion" && !lighting.flashes} min="0" max={max} step="0.01"
            value={lighting[key]} aria-valuetext={`${Math.round(lighting[key] * 100)}%`}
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
      ))}
      <label className="power"><input type="checkbox" checked={lighting.flashes}
        onChange={(event) => change("flashes", event.target.checked)} /> Flashes</label>
      <small>Flashes controls effect output. Raise Immersion for motion, firelight and waves.</small>
      <details className="algorithm-options">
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
      </details>
      <details className="lighting-response">
        <summary>Advanced response</summary>
        {responseFields.map(([field, label, max]) => {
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
