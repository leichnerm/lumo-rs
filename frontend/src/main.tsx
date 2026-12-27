import { MusicStudio } from "./music-studio";
import { Devices } from "./devices";
import { type FormEvent, useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { acceptSettings, api, ApiError, connect, type Device, type Settings, type Source, type Status, useLumo } from "./model";
import { inspectorSection, pageFromHash } from "./navigation";
import { Preview, CalibrationPlayer, AutoCalibration, CalibrationPanel } from "./vision";
import { RoomWorkspace } from "./room";
import { LightingForm } from "./lighting-controls";
import "@fontsource-variable/manrope/wght.css";
import "@fontsource/ibm-plex-mono/latin-400.css";
import "./style.css";

function App() {
  const { settings, status, connection } = useLumo();
  const [hash, setHash] = useState(location.hash);
  const page = pageFromHash(hash);
  const [session, setSession] = useState(0);
  const [error, setError] = useState("");
  const [changingPower, setChangingPower] = useState(false);

  useEffect(() => connect(), [session]);
  useEffect(() => {
    const update = () => setHash(location.hash);
    window.addEventListener("hashchange", update);
    return () => window.removeEventListener("hashchange", update);
  }, []);

  async function togglePower() {
    if (!status || changingPower) return;
    setError("");
    setChangingPower(true);
    try {
      await api("running", "PUT", { running: !status.desiredRunning });
    } catch (error) {
      setError(message(error));
    } finally {
      setChangingPower(false);
    }
  }

  if (connection === "locked") return <Login onSuccess={() => {
    useLumo.setState({ connection: "connecting" });
    setSession((generation) => generation + 1);
  }} />;

  const isWorkspace = page === "Live" || page === "Room";

  return (
    <div className="shell">
      <header className="toolbar">
        <a className="brand" href="#live"><span className="mark" aria-hidden="true" /> Lumo</a>
        <nav className="workspace-nav" aria-label="Main navigation">
          <a href="#live" aria-current={isWorkspace ? "page" : undefined}>Workspace</a>
          <a href="#music" aria-current={page === "Music" ? "page" : undefined}>Music Studio</a>
          <a href="#devices" aria-current={page === "Devices" ? "page" : undefined}>Devices</a>
          <a href="#camera" aria-current={page === "Camera" ? "page" : undefined}>Camera</a>
          <a href="#inspector" aria-current={page === "Inspector" ? "page" : undefined}>Inspector</a>
        </nav>
        <div className="toolbar-controls">
          <SourcePicker settings={settings} online={connection === "online"} />
          {connection === "online" && status?.fps != null && status.state === "streaming" &&
            <a className="telemetry" href="#inspector" aria-label="Open performance diagnostics">
              {status.fps.toFixed(1)} fps{status.latencyMs != null && ` · ${status.latencyMs.toFixed(1)} ms`}
            </a>}
          <span className="connection" role="status" data-warning={connection !== "online" || (!status?.musicActive && status?.state !== "streaming")}>
            {connection === "online"
              ? status?.powerState === "standby" ? "Standby"
              : status?.powerState === "draining" ? "Fading"
              : status?.musicActive ? status.videoActive ? "Hybrid" : "Music"
              : status?.desiredRunning && settings?.input.mode === "music" ? "Waiting for music"
              : status?.state === "streaming" ? "Live" : status ? captureStates[status.state] : "Connected"
              : connection === "offline" ? "Reconnecting" : "Connecting"}
          </span>
          <label className="power toolbar-power">
            <input type="checkbox" role="switch" checked={status?.desiredRunning ?? false}
              disabled={!status || connection !== "online" || changingPower} onChange={togglePower} />
            <span>Processing</span>
          </label>
        </div>
      </header>

      <div className="workspace">
        <main>
          <h1>{page === "Camera" && <a className="room-return" href="#room">Back to Room →</a>}{isWorkspace ? "Workspace" : page}</h1>
          {error && <p className="error" role="alert">{error}</p>}
          {settings && status ? (
            page === "Music" ? <MusicStudio settings={settings} status={status} online={connection === "online"} /> :
            page === "Devices" ? <Devices settings={settings} online={connection === "online"} /> :
            page !== "Camera" ? <RoomWorkspace settings={settings} status={status} online={connection === "online"}
              mode={page} section={inspectorSection(hash)}
              lighting={meter => <LightingForm meter={meter} settings={settings} online={connection === "online"} active={page === "Live"} />} /> :
            <>
              {isNetwork(settings.source) ? <div className="vision-previews">
                <Preview stage="raw" status={status} />
                <Preview stage="corrected" status={status} />
              </div> :
                <CalibrationPanel key={settings.revision} settings={settings} status={status} online={connection === "online"} />}
              <div className="camera-setup">
                <div>
                  <ImageSettings key={JSON.stringify(settings.analysis)} settings={settings} online={connection === "online"} />
                  <SourceForm key={JSON.stringify([settings.source, settings.input])} settings={settings} online={connection === "online"} />
                  <CaptureStatus status={status} online={connection === "online"} />
                </div>
                {!isNetwork(settings.source) && <AutoCalibration settings={settings} online={connection === "online"} />}
              </div>
            </>
          ) : <p role="status">{connection === "offline" ? "Waiting for the local server…" : "Loading settings…"}</p>}
        </main>
      </div>
    </div>
  );
}

function isNetwork(source: Source) {
  return source.kind === "hyperhdr" || source.kind === "lumoUdp";
}

const sourceNames = { lumoUdp: "Lumo UDP (Tizen)", synthetic: "Test pattern", file: "Local video", camera: "USB camera", hyperhdr: "HyperHDR (Tizen)" };
const captureStates = {
  stalled: "No recent frames", waiting: "Waiting for Tizen…", starting: "Starting capture…", streaming: "Capturing", reconnecting: "Reconnecting…",
  ended: "End of video", error: "Capture failed", off: "Processing is off",
};
const patterns = ["solidColor", "colorBars", "gradient", "movingObject", "confetti", "comet", "diagonalComet", "panorama", "explosion", "firelight", "colorCycle", "lightning", "sceneCuts", "letterbox"];

function SourcePicker({ settings, online }: { settings?: Settings; online: boolean }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [dialogOpen, setDialogOpen] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const source = settings?.source;
  const music = settings?.input.mode === "music";
  const pattern = !music && source?.kind === "synthetic" ? source.pattern : "";
  const sourceLabel = music ? "Music Assistant" : source?.kind === "file" ? source.path.split(/[\\/]/).at(-1) || "Local video"
    : source ? sourceNames[source.kind] : "Select source";

  async function select(value: string) {
    if (!settings || !online || saving) return;
    setError("");
    if (value === "configure") {
      dialog.current?.showModal();
      setDialogOpen(true);
      return;
    }
    setSaving(true);
    try {
      await saveSource(settings.revision, { kind: "synthetic", pattern: value }, { ...settings.input, mode: "video" });
    } catch (failure) {
      setError(message(failure));
    } finally {
      setSaving(false);
    }
  }

  return <div className="source-picker">
    <select aria-label="Source" title={pattern ? title(pattern) : sourceLabel} value={pattern}
      aria-busy={saving} disabled={!settings || !online || saving}
      onChange={(event) => void select(event.target.value)}>
      {!pattern && <option value="" disabled>{sourceLabel}</option>}
      <optgroup label="Test patterns">
        {patterns.map((item) => <option key={item} value={item}>{title(item)}</option>)}
      </optgroup>
      <option value="configure">Source settings…</option>
    </select>
    {error && <p className="source-error error" role="alert">{error}</p>}
    <dialog ref={dialog} className="source-dialog" aria-label="Source settings"
      onClose={() => { if (!dialog.current?.open) setDialogOpen(false); }}>
      <button type="button" className="dialog-close" onClick={() => dialog.current?.close()}>Close</button>
      {dialogOpen && settings && <SourceForm key={JSON.stringify([settings.source, settings.input])} settings={settings} online={online}
        onSaved={() => dialog.current?.close()} />}
    </dialog>
  </div>;
}

async function saveSource(revision: number, source: Source, input: Settings["input"]) {
  acceptSettings(await api<Settings>("config", "PATCH", {
    expectedRevision: revision, changes: { source, input },
  }));
}

function ImageSettings({ settings, online }: { settings: Settings; online: boolean }) {
  const { brightness, saturation, detectBars } = settings.analysis;
  const [draft, setDraft] = useState({ brightness, saturation, detectBars });
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");

  async function save(event: FormEvent) {
    event.preventDefault();
    setSaving(true);
    setError("");
    try {
      acceptSettings(await api<Settings>("config", "PATCH", {
        expectedRevision: settings.revision, changes: { analysis: draft },
      }));
    } catch (failure) {
      setError(message(failure));
    } finally {
      setSaving(false);
    }
  }

  return <form className="surface controls" onSubmit={save}>
    <h2>Image</h2>
    <p>Applies to all sources.</p>
    <fieldset disabled={!online || saving}>
      {(["brightness", "saturation"] as const).map(key => <label key={key}>
        {key === "brightness" ? "Brightness" : "Saturation"} · {Math.round(draft[key] * 100)}%
        <input type="range" min="0" max="200" value={Math.round(draft[key] * 100)}
          onChange={event => setDraft({ ...draft, [key]: Number(event.target.value) / 100 })} />
      </label>)}
      <label><input type="checkbox" checked={draft.detectBars}
        onChange={event => setDraft({ ...draft, detectBars: event.target.checked })} /> Detect black bars</label>
      <button disabled={brightness === draft.brightness && saturation === draft.saturation && detectBars === draft.detectBars}>
        {saving ? "Saving…" : "Apply image settings"}
      </button>
    </fieldset>
    {error && <p role="alert" className="error">{error}</p>}
  </form>;
}

function CaptureStatus({ status, online }: { status: Status; online: boolean }) {
  const hasFrame = online && (status.state === "streaming" || status.state === "ended");
  return <section className="surface info" aria-label="Capture status">
    <p role="status">{status.desiredRunning && status.state === "off" ? "Video capture is off" : captureStates[status.state]}</p>
    {hasFrame && (status.capture.width != null || status.capture.nominalFps != null) && <dl>
      {status.capture.width != null && status.capture.height != null &&
        <><dt>Source resolution</dt><dd>{status.capture.width} × {status.capture.height}</dd></>}
      {status.capture.recovery && <>
        <dt>FEC recovered frames</dt><dd>{status.capture.recovery.recoveredFrames}</dd>
        <dt>Interpolated blocks</dt><dd>{status.capture.recovery.interpolatedBlocks}</dd>
      </>}
      {status.capture.nominalFps != null &&
        <><dt>Nominal FPS</dt><dd>{status.capture.nominalFps.toFixed(1)}</dd></>}
    </dl>}
    {status.state !== "off" && status.capture.error && <p className="error">{status.capture.error}</p>}
  </section>;
}

function SourceForm({ settings, online, onSaved }: { settings: Settings; online: boolean; onSaved?: () => void }) {
  const [draft, setDraft] = useState(settings.source);
  const [input, setInput] = useState(settings.input);
  const status = useLumo(state => state.status);
  const musicOnly = input.mode === "music";
  const [devices, setDevices] = useState<Device[]>([]);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [scan, setScan] = useState(0);
  const [scanning, setScanning] = useState(false);
  const [scanError, setScanError] = useState("");
  const kind = draft.kind;
  useEffect(() => {
    if (!online || musicOnly || kind !== "camera") return;
    const controller = new AbortController();
    setScanning(true);
    setScanError("");
    api<Device[]>("camera/devices", "GET", undefined, controller.signal).then(setDevices)
      .catch(() => { if (!controller.signal.aborted) setScanError("Could not list cameras."); })
      .finally(() => { if (!controller.signal.aborted) setScanning(false); });
    return () => controller.abort();
  }, [online, musicOnly, kind, scan]);

  function select(kind: Source["kind"]) {
    setError("");
    setDraft(kind === settings.source.kind ? settings.source :
      kind === "lumoUdp" ? { kind, tvIp: "192.168.0.54" } :
      kind === "hyperhdr" ? { kind } :
      kind === "file" ? { kind, path: "", looping: true } :
      kind === "camera" ? { kind, index: 0, width: 1280, height: 720, fps: 30 } :
      { kind, pattern: "colorBars" });
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    setSaving(true);
    setError("");
    try {
      await saveSource(settings.revision, musicOnly ? settings.source : draft, input);
      onSaved?.();
    } catch (failure) {
      setError(message(failure));
    } finally {
      setSaving(false);
    }
  }

  const camera = draft.kind === "camera" ? devices.find((device) => device.index === draft.index) : undefined;
  const modes = camera?.modes.filter((mode) => mode.width <= 3840 && mode.height <= 2160 && mode.minFps <= 60) ?? [];
  return <form className="surface controls source-form" onSubmit={save}>
    <h2>Source</h2>
    <fieldset disabled={!online || saving}>
      <label>Input mode
        <select value={input.mode} onChange={event => setInput({ ...input, mode: event.target.value as Settings["input"]["mode"] })}>
          <option value="video">Video</option><option value="music">Music</option>
          <option value="auto">Auto · prefer music</option><option value="hybrid">Hybrid · video and music</option>
        </select>
      </label>
      <label><input type="checkbox" checked={input.automaticStandby}
        onChange={event => setInput({ ...input, automaticStandby: event.target.checked })} /> Automatic standby</label>
      {input.automaticStandby && <p>Pause processing when input stops and wake on a fresh signal. Manual Off disables wake.
        {!musicOnly && (kind === "synthetic" || kind === "camera") && " A continuous video feed keeps processing active."}</p>}
      {input.mode !== "video" && <>
        <label>Music Assistant IPv4 address
          <input type="text" required placeholder="192.168.1.42" value={input.server ?? ""}
            onChange={event => setInput({ ...input, server: event.target.value.trim() || null })} />
        </label>
        <p>Legacy Sendspin uses an unencrypted connection on port 8927. Use only on a trusted LAN. After applying, group Lumo Room with your Sendspin player in Music Assistant.</p>
        <label>Music effect
          <select value={input.effect} onChange={event => setInput({ ...input, effect: event.target.value as Settings["input"]["effect"] })}>
            <option value="halo">Halo</option><option value="flow">Flow</option><option value="echo">Echo</option><option value="aurora">Aurora · light curtains</option>
            <option value="relief">Spectrum · frequency bands</option>
            <option value="stage">Stage · room sweeps</option>
            <option value="smooth">Smooth</option><option value="pulse">Pulse</option><option value="spectrum">Spectrum Classic</option><option value="studio" disabled={!settings.studio.layers.length}>Music Studio</option>
          </select>
        </label>
        {input.effect === "pulse" && <p>Uses Flashes for rapid brightness changes. Avoid if sensitive to flashing lights.</p>}
        {status && settings.input.server === input.server && <p role="status">Sendspin · {status.musicConnection}{status.musicActive ? " · Playing" : ""}</p>}
      </>}
      {!musicOnly && <>
      <label>Type <select value={kind} onChange={(event) => select(event.target.value as Source["kind"])}>
        {Object.entries(sourceNames).map(([value, name]) => <option key={value} value={value}>{name}</option>)}
      </select></label>
      {draft.kind === "lumoUdp" && <>
        <label>TV IPv4 address<input required value={draft.tvIp} onChange={(event) => setDraft({ ...draft, tvIp: event.target.value.trim() })} /></label>
        <p>On the TV, select Lumo UDP or Lumo UDP + FEC and send to this computer’s private IPv4 address on UDP port 19400.</p>
      </>}
      {draft.kind === "hyperhdr" && <p>In Tizen Ambilight, open Outputs → HyperHDR. Enter this computer’s private IPv4 address and TCP port 19400, then choose Apply and test. Lumo detects RGB or NV12 and the frame size automatically. Connect one device on your trusted network.</p>}
      {draft.kind === "synthetic" && <label>Pattern <select value={draft.pattern}
        onChange={(event) => setDraft({ ...draft, pattern: event.target.value })}>
        {patterns.map((pattern) => <option key={pattern} value={pattern}>{title(pattern)}</option>)}
      </select></label>}
      {draft.kind === "file" && <>
        <label>Absolute path on this computer <input type="text" required value={draft.path}
          onChange={(event) => setDraft({ ...draft, path: event.target.value })} /></label>
        <label><input type="checkbox" checked={draft.looping} onChange={(event) => setDraft({ ...draft, looping: event.target.checked })} /> Loop video</label>
      </>}
      {draft.kind === "camera" && <>
        <label>Camera <select value={draft.index}
          onChange={(event) => setDraft({ ...draft, index: Number(event.target.value) })}>
          {!camera && <option value={draft.index}>Camera {draft.index}</option>}
          {devices.map((device) => <option key={device.index} value={device.index}>{device.name}</option>)}
        </select></label>
        <button type="button" disabled={scanning} onClick={() => setScan((value) => value + 1)}>Refresh cameras</button>
        {!devices.length && <p role="status">{scanError || (scanning ? "Looking for cameras…" : "No cameras detected")}</p>}
        {modes.length > 0 && <label>Advertised modes <select value="" onChange={(event) => {
          const mode = modes[Number(event.target.value)];
          if (mode) setDraft({ ...draft, width: mode.width, height: mode.height, fps: Math.min(60, Math.round(mode.maxFps)) });
        }}><option value="">Choose a mode</option>
          {modes.map((mode, index) => <option key={index} value={index}>
            {mode.width} × {mode.height} · {mode.minFps.toFixed(1)}–{mode.maxFps.toFixed(1)} FPS
          </option>)}
        </select></label>}
        {(["width", "height", "fps"] as const).map((field) => <label key={field}>{title(field)}
          <input type="number" required min={{ width: 160, height: 120, fps: 1 }[field]}
            max={{ width: 3840, height: 2160, fps: 60 }[field]} value={draft[field] || ""}
            onChange={(event) => setDraft({ ...draft, [field]: Number(event.target.value) })} />
        </label>)}
        <p>Manual exposure, focus and white balance are unavailable.</p>
      </>}
      </>}
    </fieldset>
    {error && <p className="error" role="alert">{error}</p>}
    <button disabled={!online || saving || (JSON.stringify(input) === JSON.stringify(settings.input) && (musicOnly || JSON.stringify(draft) === JSON.stringify(settings.source)))}>Apply source</button>
  </form>;
}

function Login({ onSuccess }: { onSuccess: () => void }) {
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = event.currentTarget;
    const password = new FormData(form).get("password");
    setBusy(true);
    setError("");
    try {
      await api("session", "POST", { password });
      form.reset();
      onSuccess();
    } catch (error) {
      setError(error instanceof ApiError && error.status === 401 ? "Incorrect password." : message(error));
    } finally {
      setBusy(false);
    }
  }
  return <main className="login">
    <form className="surface controls" onSubmit={submit}>
      <h1>Lumo</h1>
      <label>LAN password<input type="password" name="password" autoComplete="current-password" required /></label>
      {error && <p role="alert" className="error">{error}</p>}
      <button disabled={busy}>{busy ? "Signing in…" : "Sign in"}</button>
    </form>
  </main>;
}

function title(value: string) {
  const spaced = value.replace(/([a-z])([A-Z])/g, "$1 $2");
  return spaced[0].toUpperCase() + spaced.slice(1).toLowerCase();
}

function message(error: unknown) {
  return error instanceof ApiError ? error.message : "The local server could not be reached.";
}

createRoot(document.getElementById("root")!).render(
  location.hash === "#target" ? <CalibrationPlayer standalone /> : <App />
);
