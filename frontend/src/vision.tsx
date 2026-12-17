import { type FormEvent, type PointerEvent, useEffect, useRef, useState } from "react";
import { diagnostics } from "./navigation";
import { acceptSettings, api, type Calibration, type Correction, type Point, type Rgb, type Scene, type Settings, type Status } from "./model";

function hasFrame(status: Status, online: boolean) {
  return online && (status.state === "streaming" || status.state === "ended");
}

export function useScene(status: Status, online: boolean) {
  const available = hasFrame(status, online);
  const { generation } = status.capture;
  const [scene, setScene] = useState<Scene>();
  useEffect(() => {
    if (!available) return;
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    async function poll() {
      try {
        const next = await api<Scene | undefined>("scene", "GET", undefined, controller.signal);
        if (!controller.signal.aborted) setScene(next);
      } catch {
        if (!controller.signal.aborted) setScene(undefined);
      } finally {
        if (!controller.signal.aborted) timer = setTimeout(poll, 250);
      }
    }
    void poll();
    return () => { controller.abort(); clearTimeout(timer); };
  }, [available, generation]);
  return available && scene?.generation === generation && scene.settingsRevision === status.revision ? scene : undefined;
}

const stages = ["raw", "rectified", "corrected"] as const;
type Stage = typeof stages[number];

// Removing an MJPEG image from the DOM can leave its HTTP stream running.
function usePreviewImage(src?: string) {
  const ref = useRef<HTMLImageElement>(null);
  useEffect(() => {
    const image = ref.current;
    if (!image || !src) return;
    image.src = src;
    return () => image.removeAttribute("src");
  }, [src]);
  return ref;
}

export function Preview({ stage, status }: { stage: Stage; status: Status }) {
  const image = usePreviewImage(`/api/preview/${stage}?generation=${status.capture.generation}`);
  return <figure className="surface preview vision-preview">
    <img ref={image} alt={`${stage} frame`} />
    <figcaption>{stage[0].toUpperCase() + stage.slice(1)}</figcaption>
  </figure>;
}

const corners = ["Top left", "Top right", "Bottom right", "Bottom left"];
const channels = ["Red", "Green", "Blue"];
const scalarRanges = { blackLevel: [0, 0.5], contrast: [0.25, 4], gamma: [0.25, 4], saturation: [0, 4] } as const;

export function CalibrationPanel({ settings, status, online }: { settings: Settings; status: Status; online: boolean }) {
  const [draft, setDraft] = useState<Calibration>(settings.calibration);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [freeze, setFreeze] = useState(false);
  const snapshot = useRef<HTMLCanvasElement>(null);
  const scene = useScene(status, online);
  const available = hasFrame(status, online);
  const image = usePreviewImage(available && !freeze ? `/api/preview/raw?generation=${status.capture.generation}` : undefined);
  const drag = useRef<number | null>(null);
  useEffect(() => { setFreeze(false); setActive(undefined); }, [status.capture.generation, available]);

  const [active, setActive] = useState<number>();
  const lens = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const source = freeze ? snapshot.current : image.current;
    const context = lens.current?.getContext("2d");
    if (active === undefined || !source || !context) return;
    const [x, y] = draft.corners[active];
    function refresh() {
      if (!source || !context) return;
      const width = source instanceof HTMLImageElement ? source.naturalWidth : source.width;
      const height = source instanceof HTMLImageElement ? source.naturalHeight : source.height;
      if (!width || !height) return;
      context.clearRect(0, 0, 120, 120);
      context.imageSmoothingEnabled = false;
      context.drawImage(source, x * width - 15, y * height - 15, 30, 30, 0, 0, 120, 120);
    }
    refresh();
    if (freeze) return;
    const timer = window.setInterval(refresh, 80);
    return () => clearInterval(timer);
  }, [active, draft.corners, available, freeze]);

  function moveCorner(index: number, point: Point) {
    setDraft((current) => ({
      ...current,
      corners: current.corners.map((corner, i) => i === index ? point : corner) as Calibration["corners"],
    }));
  }

  function pointer(event: PointerEvent<HTMLDivElement>) {
    if (!event.currentTarget.hasPointerCapture(event.pointerId) || drag.current === null) return;
    const box = event.currentTarget.getBoundingClientRect();
    const normalize = (value: number, length: number) => Math.round(Math.max(0, Math.min(1, value / length)) * 1000) / 1000;
    moveCorner(drag.current, [normalize(event.clientX - box.left, box.width), normalize(event.clientY - box.top, box.height)]);
  }

  function toggleFreeze() {
    if (freeze) { setFreeze(false); return; }
    const source = image.current;
    const canvas = snapshot.current;
    if (!source?.naturalWidth || !canvas) return;
    canvas.width = source.naturalWidth;
    canvas.height = source.naturalHeight;
    canvas.getContext("2d")?.drawImage(source, 0, 0);
    setFreeze(true);
  }

  function correction<K extends keyof Correction>(key: K, value: Correction[K]) {
    setDraft((current) => ({ ...current, correction: { ...current.correction, [key]: value } }));
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    setSaving(true);
    setError("");
    try {
      acceptSettings(await api<Settings>("config", "PATCH", {
        expectedRevision: settings.revision,
        changes: {
          calibration: draft,
        },
      }));
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Could not save calibration.");
    } finally {
      setSaving(false);
    }
  }

  return <section className="camera-layout" aria-label="Screen calibration">
      <div className="camera-monitor">
        {!available && <div className="surface preview" role="status">
          {online && status.state === "off" ? "Turn processing on to align the screen." :
            status.capture.error || "Waiting for a source frame…"}
        </div>}
        {available && <figure className="surface calibration-preview">
          <div className="calibration-image" onPointerMove={pointer} onLostPointerCapture={() => { drag.current = null; setActive(undefined); }}
            style={{ aspectRatio: `${status.capture.width ?? 16} / ${status.capture.height ?? 9}` }}>
            <canvas ref={snapshot} hidden={!freeze} aria-label="Frozen source frame" />
            {!freeze && <img ref={image} alt="Raw frame for screen corner adjustment" />}
            <div className="calibration-area" aria-hidden="true" style={{
              clipPath: `polygon(${draft.corners.map(([x, y]) => `${x * 100}% ${y * 100}%`).join(", ")})`,
            }} />
            {draft.corners.map(([x, y], i) => <button key={corners[i]} type="button" className="calibration-handle"
              disabled={saving} aria-label={corners[i] + " corner"} aria-describedby="corner-help"
              onFocus={() => setActive(i)} onBlur={() => setActive(undefined)}
              onKeyDown={(event) => {
                const dx = Number(event.key === "ArrowRight") - Number(event.key === "ArrowLeft");
                const dy = Number(event.key === "ArrowDown") - Number(event.key === "ArrowUp");
                if (!dx && !dy) return;
                event.preventDefault();
                setActive(i);
                const clamp = (value: number) => Math.min(1, Math.max(0, value));
                moveCorner(i, [clamp(x + dx / (status.capture.width || 1)), clamp(y + dy / (status.capture.height || 1))]);
              }}
              style={{ left: `${x * 100}%`, top: `${y * 100}%` }}
              onPointerDown={(event) => {
                if (saving || event.button !== 0 || !event.isPrimary) return;
                event.preventDefault();
                setActive(i);
                drag.current = i;
                event.currentTarget.parentElement?.setPointerCapture(event.pointerId);
              }}>{i + 1}</button>)}
            {active !== undefined && <div aria-hidden="true" className="corner-lens"
              style={draft.corners[active][0] < .5 ? { right: 0 } : { left: 0 }}>
              <canvas ref={lens} width="120" height="120" />
            </div>}
          </div>
          <figcaption className="actions">
            <button type="button" onClick={toggleFreeze}>{freeze ? "Resume preview" : "Freeze preview"}</button>
            <span id="corner-help">Drag a corner or focus it and use arrow keys to move one source pixel.</span>
          </figcaption>
        </figure>}
        {available && <div className="vision-previews">
          <Preview stage="rectified" status={status} />
          <Preview stage="corrected" status={status} />
        </div>}
      </div>
      <form className="surface controls source-form" onSubmit={save}>
        <h2>Screen calibration</h2>
        {scene?.calibrationNeedsReview && <p role="status">Review the saved corners for this source and frame shape, then apply calibration.</p>}
        <fieldset disabled={!online || saving}>
          <legend>Screen corners</legend>
          {draft.corners.map((point, index) => <div className="corner-fields" key={corners[index]}>
            <span>{index + 1}. {corners[index]}</span>
            {(["X", "Y"] as const).map((axis, channel) => <label key={axis}>{axis}
              <input aria-label={`${corners[index]} ${axis}`} type="number" min="0" max="1" step="any" required
                value={point[channel]} onChange={(event) => {
                  const value = Number(event.target.value);
                  moveCorner(index, channel === 0 ? [value, point[1]] : [point[0], value]);
                }} />
            </label>)}
          </div>)}
          <label>Inset per edge <input type="number" min="0" max="0.499" step="any" required value={draft.inset}
            onChange={(event) => setDraft({ ...draft, inset: Number(event.target.value) })} /></label>
        </fieldset>
        <fieldset disabled={!online || saving}>
          <details><summary>Software color correction</summary><div className="controls">
          {draft.correction.lut && <label>
            <input type="checkbox" checked={draft.correction.lut.enabled}
              onChange={event => {
                const lut = draft.correction.lut;
                if (lut) correction("lut", { ...lut, enabled: event.target.checked });
              }} /> Apply saved 3D LUT
          </label>}
          {draft.correction.profile && <div>
            <p>Automatic RGB correction · {draft.correction.profile.knots.length} gray levels and color mixing. Manual controls adjust the calibrated channels.</p>
            <button type="button" onClick={() => setDraft({ ...draft, correction: { ...draft.correction, profile: null, lut: null } })}>Remove automatic profile{draft.correction.lut ? " and LUT" : ""}</button>
          </div>}
          {Object.entries(scalarRanges).map(([field, [min, max]]) => {
            const key = field as keyof typeof scalarRanges;
            return <label key={key}>{key === "blackLevel" ? "Black level" : key[0].toUpperCase() + key.slice(1)}
              <input type="number" min={min} max={max} step="any" required value={draft.correction[key]}
                onChange={(event) => correction(key, Number(event.target.value))} />
            </label>;
          })}
          {(["whiteBalance", "gains"] as const).map((key) => <div key={key} className="corner-fields">
            <span>{key === "whiteBalance" ? "White balance" : "RGB gains"}</span>
            {channels.map((channel, index) => <label key={channel}>{channel}
              <input type="number" min="0.25" max="4" step="any" required value={draft.correction[key][index]}
                onChange={(event) => {
                  const values: Rgb = [...draft.correction[key]];
                  values[index] = Number(event.target.value);
                  correction(key, values);
                }} />
            </label>)}
          </div>)}
          </div></details>
        </fieldset>
        {error && <p className="error" role="alert">{error}</p>}
        <button disabled={!online || saving}>Apply calibration</button>
      </form>
  </section>;
}

function displayColor(rgb: Rgb) {
  const bytes = rgb.map((value) => Math.round(255 * (value <= 0.0031308 ? 12.92 * value : 1.055 * value ** (1 / 2.4) - 0.055)));
  return `rgb(${bytes.join(", ")})`;
}

export function ScenePalette({ palette, strip = false }: { palette: Scene["palette"]; strip?: boolean }) {
  if (strip) return <ul className="palette palette-strip" aria-label="Scene palette">
    {palette.map(({ rgb, weight }, index) => {
      const color = displayColor(rgb);
      return <li key={index} aria-label={`${color}, ${Math.round(weight * 100)}%`}
        title={`${color} · ${Math.round(weight * 100)}%`}
        style={{ backgroundColor: color, flexGrow: weight }} />;
    })}
  </ul>;
  return <ul className="palette" aria-label="Scene palette">
    {palette.map(({ rgb, weight }, index) => <li key={index}>
      <span style={{ backgroundColor: displayColor(rgb) }} />{Math.round(weight * 100)}%
    </li>)}
  </ul>;
}

function drawMotion(context: CanvasRenderingContext2D, scene: Scene) {
  const { width, height } = context.canvas;
  context.save();
  context.fillStyle = "rgba(0,0,0,0.5)";
  context.fillRect(0, 0, width, height);
  context.lineWidth = 3;
  context.lineCap = "round";
  function arrow(x: number, y: number, dx: number, dy: number) {
    const angle = Math.atan2(dy, dx);
    context.beginPath();
    context.moveTo(x - dx, y - dy);
    context.lineTo(x, y);
    for (const offset of [-0.5, 0.5]) {
      context.moveTo(x, y);
      context.lineTo(x - 10 * Math.cos(angle + offset), y - 10 * Math.sin(angle + offset));
    }
    context.stroke();
  }
  const [panX, panY] = scene.panDelta;
  if (panX || panY) {
    context.strokeStyle = "#fff";
    arrow(width / 2 + panX * width * 4, height / 2 + panY * height * 4, panX * width * 8, panY * height * 8);
  }
  for (const source of scene.sources) {
    const x = source.position[0] * width;
    const y = source.position[1] * height;
    context.strokeStyle = displayColor(source.rgb);
    const radius = 6 + source.strength * 16;
    if (source.wave) {
      context.beginPath();
      context.arc(x, y, radius, 0, 2 * Math.PI);
      context.stroke();
    } else {
      context.strokeRect(x - radius, y - radius, 2 * radius, 2 * radius);
    }
  }
  for (const spot of scene.highlights) {
    const x = spot.position[0] * width;
    const y = spot.position[1] * height;
    context.strokeStyle = displayColor(spot.rgb);
    context.setLineDash(spot.exited ? [5, 5] : []);
    if (spot.velocity || spot.velocityY) {
      arrow(x, y, spot.velocity * width * 0.15, spot.velocityY * height * 0.15);
    } else {
      context.beginPath();
      context.arc(x, y, 5, 0, 2 * Math.PI);
      context.stroke();
    }
  }
  context.restore();
}

type Timing = { count: number; median: number; p95: number; max: number } | null;
type TrackerStats = {
  fresh: number;
  dim: number;
  bright: number;
  pan: number;
  bursts: number;
  gaps: number;
  timeMs: Timing;
};
type MotionReport = {
  count: number;
  dim: number;
  bright: number;
  pan: number;
  usedFlow: number;
  regional: TrackerStats;
  flow: TrackerStats | null;
};

function MotionComparison({ live }: { live: MotionReport }) {
  const [snapshot, setSnapshot] = useState<MotionReport>();
  const data = snapshot ?? live;
  const rate = (n: number, total: number) => total ? (100 * n / total).toFixed(1) + "%" : "—";
  const rows: [string, (stats: TrackerStats) => string | number][] = [
    ["Fresh motion", s => rate(s.fresh, data.count)],
    [`Dim motion · ${data.dim}`, s => rate(s.dim, data.dim)],
    [`Bright activity · ${data.bright}`, s => rate(s.bright, data.bright)],
    [`Pan activity · ${data.pan}`, s => rate(s.pan, data.pan)],
    ["Short bursts", s => s.bursts],
    ["Motion gaps", s => s.gaps],
    ["Tracker P95", s => s.timeMs ? s.timeMs.p95.toFixed(2) + " ms" : "—"],
  ];
  return <section className="motion-report">
    <div><h3>Motion tracking</h3>
      <button disabled={!data.count} onClick={() => setSnapshot(snapshot ? undefined : live)}>
        {snapshot ? "Resume" : "Freeze"}
      </button>
    </div>
    <small>{snapshot ? "Snapshot" : "Last 15 s"} · {data.count} frames · {data.flow ? "Flow" : "Regional"} output</small>
    {data.count ? <>
      <table aria-label="Motion tracking">
        <thead><tr><th scope="col">Metric</th><th scope="col">Regional</th>{data.flow && <th scope="col">Flow</th>}</tr></thead>
        <tbody>{rows.map(([name, value]) => <tr key={name}>
          <th scope="row">{name}</th><td>{value(data.regional)}</td>{data.flow && <td>{value(data.flow)}</td>}
        </tr>)}</tbody>
      </table>
      <p>{data.flow
        ? `Same frames in both columns. Flow used regional fallback on ${data.count - data.usedFlow} frames.`
        : "Enable Optical flow in Lighting → Algorithms to compare trackers in a Flow build."}</p>
      <details>
        <summary>How to compare</summary>
        <p>Look for fewer short bursts and gaps while keeping motion visible in dim scenes. Check bright activity on still shots and pan activity when only the camera moves.</p>
        <p>Counts beside labels are eligible frames. Dim means below 5% mean linear luminance and bright means 40% or more. A dash means no eligible frames.</p>
        <p>Fresh motion excludes fades. Activity includes motion, fades and sparkles. Bursts are activity runs under 150 ms. Gaps are interruptions in fresh motion under 150 ms. P95 includes the regional pass in Flow.</p>
        <p>These are tracker signals. Real motion can also cause bursts. Lamp flicker and accuracy require a visual check.</p>
      </details>
    </> : <p>Waiting for analyzed frames…</p>}
  </section>;
}

type LightStats = {
  seconds: number;
  reversals: number;
  jumps: number;
  maxStep: number;
  colorP95: number | null;
  colorMax: number | null;
  peakAccent: number;
  peakFlash: number;
};
type StabilityReport = {
  still: boolean;
  lights: { id: string; all: LightStats | null; still: LightStats | null }[];
};

function LightStability({ live, settings }: { live: StabilityReport | null; settings: Settings }) {
  const [snapshot, setSnapshot] = useState<StabilityReport>();
  const [id, setId] = useState("");
  const data = snapshot ?? live;
  const light = data?.lights.find(l => l.id === id) ?? data?.lights[0];
  const points = (v: number) => (100 * v).toFixed(2);
  const rows: [string, (s: LightStats) => string | number][] = [
    ["Duration", s => s.seconds.toFixed(1) + " s"],
    ["Reversals/s", s => (s.reversals / s.seconds).toFixed(2)],
    ["Jumps ≥5 pp", s => s.jumps],
    ["Max step · pp", s => points(s.maxStep)],
    ["Color Δ P95", s => s.colorP95?.toFixed(2) ?? "—"],
    ["Color Δ max", s => s.colorMax?.toFixed(2) ?? "—"],
    ["Accent peak · pp", s => points(s.peakAccent)],
    ["Flash peak · pp", s => points(s.peakFlash)],
  ];
  return <section className="motion-report stability-report">
    <div><h3>Light stability</h3>
      <button disabled={!light} onClick={() => setSnapshot(snapshot ? undefined : live ?? undefined)}>
        {snapshot ? "Resume" : "Freeze"}
      </button>
    </div>
    {light && data ? <>
      <small>{snapshot ? "Snapshot" : "Last 15 s"} · {data.still ? "Still picture" : "Checking for stillness"}</small>
      <label>Light <select value={light.id} onChange={event => setId(event.target.value)}>
        {data.lights.map(l => <option key={l.id} value={l.id}>
          {settings.room.lights.find(point => point.id === l.id)?.name ?? l.id}
          {l.still?.reversals ? " · " + l.still.reversals + " reversals" : ""}
        </option>)}
      </select></label>
      <table aria-label="Light stability">
        <thead><tr><th scope="col">Metric</th><th scope="col">All</th><th scope="col">Still</th></tr></thead>
        <tbody>{rows.map(([name, value]) => <tr key={name}>
          <th scope="row">{name}</th><td>{light.all ? value(light.all) : "—"}</td><td>{light.still ? value(light.still) : "—"}</td>
        </tr>)}</tbody>
      </table>
      <p>Pause playback for 15 seconds. Look for reversals, jumps or color changes in Still. These measure engine output before device delivery.</p>
      <details>
        <summary>How to read stability</summary>
        <p>Still starts after 0.5 s of similar picture colors. A dash means no eligible samples. Preview edits and identification interrupt measurement.</p>
        <p>Brightness uses percentage points (pp). Reversals count changes of direction by at least 1 pp within 250 ms of a peak or dip. Jumps count single steps of 5 pp or more.</p>
        <p>Color Δ measures Oklab distance × 100 between lit ticks, excluding the brightness control. Smaller changes mean steadier color. Peaks show added brightness from immersion and flashes.</p>
      </details>
    </> : <p>Waiting for live light output…</p>}
  </section>;
}

type PerformanceReport = {
  stability?: StabilityReport | null;
  motion?: MotionReport | null;
  profile: string;
  cpuPercent: number | null;
  rssMiB: number | null;
  readMs: Timing;
  copyMs: Timing;
  visionMs: Timing;
  tickMs: Timing;
  firstOutputMs: Timing;
};

function PerformancePanel({ settings, online }: { settings: Settings; online: boolean }) {
  const [report, setReport] = useState<PerformanceReport>();
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    if (!online) return;
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    async function poll() {
      try {
        const next = await api<PerformanceReport>("performance", "GET", undefined, controller.signal);
        if (!controller.signal.aborted) setReport(next);
      } catch {
        if (!controller.signal.aborted) setReport(undefined);
      } finally {
        if (!controller.signal.aborted) timer = setTimeout(poll, 1000);
      }
    }
    void poll();
    return () => { controller.abort(); clearTimeout(timer); };
  }, [online, settings.revision]);

  async function changeProfile(profile: string) {
    setSaving(true);
    setError("");
    try {
      acceptSettings(await api<Settings>("config", "PATCH", {
        expectedRevision: settings.revision,
        changes: { analysis: { profile } },
      }));
      setReport(undefined);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Could not save profile.");
    } finally { setSaving(false); }
  }
  const analysis = settings.analysis;
  const timing = (sample: Timing) => sample ? sample.p95.toFixed(2) + " ms" : "—";
  return <section className="surface info vision-section">
    <h2>Performance</h2>
    <label>Analysis profile <select disabled={saving || !online} value={analysis.profile}
      onChange={event => void changeProfile(event.target.value)}>
      <option value="custom">Custom · {analysis.size.join(" × ")} · {analysis.maxFps} FPS</option>
      <option value="eco">Eco · 160 × 90 · 30 FPS</option>
      <option value="balanced">Balanced · 240 × 135 · 30 FPS</option>
      <option value="quality">Quality · 320 × 180 · 60 FPS</option>
      <option value="detail">Detail · 480 × 270 · 60 FPS</option>
      <option value="highDetail">High Detail · 640 × 360 · 60 FPS</option>
      <option value="auto">Auto</option>
    </select></label>
    {error && <p role="alert">{error}</p>}
    {online && report && <>
      {analysis.profile === "auto" && report.visionMs && <p>Active profile · {report.profile}</p>}
      <LightStability key={settings.revision} live={report.stability ?? null} settings={settings} />
      {!settings.lighting.algorithms.motion && <p>Motion tracking is off in Lighting → Algorithms.</p>}
      {report.motion && settings.lighting.algorithms.motion && <MotionComparison key={"motion-" + settings.revision} live={report.motion} />}
      <dl>
        <dt>Process CPU (100% per core)</dt><dd>{report.cpuPercent === null ? "—" : report.cpuPercent.toFixed(1) + "%"}</dd>
        <dt>Resident memory</dt><dd>{report.rssMiB === null ? "—" : report.rssMiB.toFixed(1) + " MiB"}</dd>
        {report.readMs && <>
          <dt>OpenCV read including wait</dt><dd>{timing(report.readMs)}</dd>
          <dt>Fallback copies</dt><dd>{report.copyMs?.count ?? 0} / {report.readMs.count}</dd>
          {report.copyMs && <><dt>Copy time</dt><dd>{timing(report.copyMs)}</dd></>}
        </>}
        <dt>Frame analysis</dt><dd>{timing(report.visionMs)}</dd>
        <dt>Lighting tick</dt><dd>{timing(report.tickMs)}</dd>
        <dt>Receipt to first light output</dt><dd>{timing(report.firstOutputMs)}</dd>
      </dl>
      <small>Times show P95 over the last 15 seconds · {report.firstOutputMs?.count ?? 0} distinct outputs</small>
    </>}
  </section>;
}

export function SceneInspector({ settings, status, online, scene, section }: {
  section: typeof diagnostics[number]["name"];
  settings: Settings; status: Status; online: boolean; scene?: Scene;
}) {
  return <div className="inspector">
    <nav className="inspector-sections" aria-label="Diagnostics">
      {diagnostics.map(({ name, hash }) => <a key={name} href={hash}
        aria-current={section === name ? "page" : undefined}>{name}</a>)}
    </nav>
    {section === "Performance" && <PerformancePanel settings={settings} online={online} />}
    {section === "Scene" && <SceneAnalysis scene={scene} />}
    {section === "Frames" && (hasFrame(status, online)
      ? <div className="vision-previews">
          {stages.map(stage => <Preview stage={stage} key={stage} status={status} />)}
        </div>
      : <p role="status">{status.state === "off" ? "Turn processing on to view frames." : "Waiting for a source frame…"}</p>)}
  </div>;
}

function SceneAnalysis({ scene }: { scene?: Scene }) {
  const grid = useRef<HTMLCanvasElement>(null);
  const [map, setMap] = useState<"colors" | "changes" | "flash" | "motion">("colors");
  useEffect(() => {
    if (!scene) return;
    const context = grid.current?.getContext("2d");
    if (!context) return;
    const scale = map === "motion" ? 16 : 1;
    scene.cells.forEach(({ rgb }, i) => {
      const change = scene.events.changes[i];
      const flash = scene.lastFlash?.localScores[i] ?? 0;
      context.fillStyle = displayColor(map === "colors" || map === "motion" ? rgb : map === "flash" ? [flash, flash, flash]
        : change >= 0 ? [change, change * 0.6, 0] : [0, -change * 0.4, -change]);
      context.fillRect((i % scene.grid[0]) * scale, Math.floor(i / scene.grid[0]) * scale, scale, scale);
    });
    if (map === "motion") drawMotion(context, scene);
  }, [scene, map]);

  return (
    <section className="surface info vision-section">
      <h2>Scene analysis</h2>
      {!scene ? <p role="status">Waiting for an analyzed frame.</p> : <>
        <label>Spatial map <select value={map} onChange={(event) => setMap(event.target.value as typeof map)}>
          <option value="colors">Color</option>
          <option value="changes">Luminance change</option>
          <option value="motion">Motion tracks</option>
          <option value="flash">Last confirmed flash</option>
        </select></label>
        <canvas className="scene-grid" ref={grid} width={scene.grid[0] * (map === "motion" ? 16 : 1)} height={scene.grid[1] * (map === "motion" ? 16 : 1)} aria-label="Spatial map of the analyzed scene" />
        {map === "motion" && <p>Circles mark bright regions. Colored arrows show motion, dashed arrows show exits. A white arrow at the center shows background movement.</p>}
        <ScenePalette palette={scene.palette} />
        <dl>
          <dt>Capture generation</dt><dd>{scene.generation}</dd>
          <dt>Frame sequence</dt><dd>{scene.sequence}</dd>
          <dt>Analysis grid</dt><dd>{scene.grid.join(" × ")}</dd>
          <dt>Active rectangle</dt><dd>{scene.active.width} × {scene.active.height} at {scene.active.x}, {scene.active.y}</dd>
          <dt>Brightness</dt><dd>{(scene.brightness * 100).toFixed(1)}%</dd>
          <dt>Saturation</dt><dd>{(scene.saturation * 100).toFixed(1)}%</dd>
          <dt>Bright regions</dt><dd>{scene.highlights.filter(h => !h.exited).length}</dd>
          <dt>Moving highlights</dt><dd>{scene.highlights.filter(h => h.velocity !== 0 || h.velocityY !== 0).length}</dd>
          <dt>Blast waves</dt><dd>{scene.sources.filter(s => s.wave).length}</dd>
          <dt>Flickering zones</dt><dd>{scene.sources.filter(s => !s.wave).length}</dd>
          <dt>Background shift (x, y)</dt><dd>{Math.round(scene.panDelta[0] * scene.active.width)}, {Math.round(scene.panDelta[1] * scene.active.height)} px</dd>
          {scene.lastFlash && <><dt>Last flash</dt><dd>{scene.lastFlash.globalEventId === null ? "Local" : "Global"} · frame {scene.lastFlash.sequence}</dd></>}
          <dt>Frame age</dt><dd>{scene.ageMs.toFixed(1)} ms</dd>
          <dt>Capture overwrites</dt><dd>{scene.captureOverwrites}</dd>
          <dt>Skipped sequences</dt><dd>{scene.skippedSequences}</dd>
          {Object.entries(scene.timingsMs).map(([stage, ms]) => <div key={stage} className="stage-timing">
            <dt>{stage[0].toUpperCase() + stage.slice(1)}</dt><dd>{ms.toFixed(2)} ms</dd>
          </div>)}
        </dl>
      </>}
    </section>
  );
}

const targetLabels: Record<number, string> = {
  0: "Screen markers",
  20: "Brightness · full range",
  40: "Color correction",
  60: "Motion tracking",
  80: "Brightness · darker test stripes",
  100: "Brightness · brighter test stripes",
  120: "3D LUT · color grid",
};

type AirPlayVideo = HTMLVideoElement & { webkitShowPlaybackTargetPicker?: () => void };

export function CalibrationPlayer({ standalone = false }: { standalone?: boolean }) {
  const video = useRef<AirPlayVideo>(null);
  const start = useRef(0);
  const [targetLabel, setTargetLabel] = useState("");
  const [mediaUrl, setMediaUrl] = useState("/calibration.mp4");
  const [opening, setOpening] = useState(false);
  async function enableLan() {
    setOpening(true);
    setError("");
    try {
      const { url } = await api<{ url: string }>("calibration/airplay", "POST", {});
      setMediaUrl(url);
      setPlaying(false);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Could not share the video.");
    } finally {
      setOpening(false);
    }
  }
  const [playing, setPlaying] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    const player = video.current;
    if (!player || !playing) return;
    const events = new EventSource("/api/calibration/stage");
    events.onmessage = event => {
      setError("");
      start.current = Number(event.data);
      setTargetLabel(targetLabels[start.current]);
      player.currentTime = start.current;
    };
    events.onerror = () => setError("Stage sync interrupted. Check your connection and sign in to Lumo.");
    return () => events.close();
  }, [playing]);

  function sync(player: HTMLVideoElement) {
    if (playing && (player.currentTime < start.current - 0.1 || player.currentTime >= start.current + 19.5)) {
      player.currentTime = start.current;
    }
  }

  return <div className={standalone ? "tv-player standalone" : "tv-player"}>
    <video ref={video} controls playsInline loop preload="metadata" src={mediaUrl}
      aria-label="TV calibration patterns" onPlay={() => setPlaying(true)} onPause={() => setPlaying(false)}
      onTimeUpdate={event => sync(event.currentTarget)}
      onError={() => setError("Could not load the calibration video.")} />
    {playing && targetLabel && <p role="status">{targetLabel}</p>}
    {mediaUrl.startsWith("/") ?
      <button type="button" disabled={opening} onClick={() => void enableLan()}>Enable LAN video for AirPlay</button> :
      <p>Public video until Lumo stops · <a href={mediaUrl}>{mediaUrl}</a></p>}
    {typeof (HTMLVideoElement.prototype as AirPlayVideo).webkitShowPlaybackTargetPicker === "function" &&
      <button type="button" onClick={() => video.current?.webkitShowPlaybackTargetPicker?.()}>AirPlay</button>}
    {error && <p role="alert">{error}</p>}
  </div>;
}

type CalibrationResult = {
  settings: Settings;
  patches: [Rgb, Rgb, Rgb][];
  lutErrors: [number, number] | null;
  motionFrames: number;
  sampleFps: number;
  captureSize: [number, number];
};

export function AutoCalibration({ settings, online }: { settings: Settings; online: boolean }) {
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState("");
  const [error, setError] = useState("");
  const camera = settings.source.kind === "camera";
  const [report, setReport] = useState<CalibrationResult>();
  const [useLut, setUseLut] = useState(Boolean(settings.calibration.correction.lut));

  async function run() {
    setBusy(true);
    setError("");
    setNotice("");
    setReport(undefined);
    try {
      const result = await api<CalibrationResult>("calibration/run", "POST", { expectedRevision: settings.revision, useLut });
      acceptSettings(result.settings);
      setReport(result);
      setNotice(`Saved · ${result.captureSize.join(" × ")} · ${result.sampleFps.toFixed(1)} sampled FPS · ${result.motionFrames} frames with motion`);
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Calibration failed.");
    } finally {
      setBusy(false);
    }
  }

  return <section className="surface info vision-section">
    <h2>Automatic calibration</h2>
    <p>Enable LAN video, press Play and choose your TV in AirPlay, or <a href="/#target" target="_blank" rel="noopener">open the player on the TV</a>.
      Start calibration when all five markers are visible.</p>
    <CalibrationPlayer />
    <p>Tests screen corners, brightness, color and motion. Saves the selected camera mode, correction and analysis profile on success.</p>
    <label><input type="checkbox" checked={useLut} disabled={busy}
      onChange={event => setUseLut(event.target.checked)} /> Calibrate with a 3D LUT</label>
    {useLut && <p>Keep the video playing after the motion test. Lumo measures 125 colors and checks 19 additional samples before enabling the LUT.</p>}
    {!useLut && settings.calibration.correction.lut && <p>A successful run will replace the saved LUT with standard correction.</p>}
    <button type="button" disabled={!camera || busy || !online} onClick={() => void run()}>
      {busy ? "Testing camera modes…" : "Run automatic calibration"}
    </button>
    {!camera && <p>Select a camera in Source to start.</p>}
    {error && <p role="alert">{error}</p>}
    {notice && <p role="status">{notice}</p>}
    {report && <details open>
      <summary>Last calibration · {report.patches.length} RGB samples</summary>
      {report.lutErrors && <p>
        3D LUT {report.settings.calibration.correction.lut?.enabled ? "enabled" : "saved but disabled because accuracy did not improve"}.
        {" "}RGB RMS error on 19 check colors (0–255, lower is better) ·
        {" "}{report.lutErrors[0].toFixed(2)} without LUT · {report.lutErrors[1].toFixed(2)} with LUT.
      </p>}
      <p>{report.settings.calibration.correction.profile ? "Per-channel gray curves and color mixing" : "Standard gamma and RGB gains"} · Average camera readings and corrected estimates, 0–255. These values describe the screen capture, not lamp output.</p>
      <div style={{ overflowX: "auto" }}>
        <table style={{ width: "100%", fontVariantNumeric: "tabular-nums", textAlign: "left" }}>
          <thead><tr><th>Target</th><th>Camera</th><th>Corrected</th></tr></thead>
          <tbody>{report.patches.map((row, i) => <tr key={i}>
            {row.map((rgb, j) => <td key={j}>
              <span aria-hidden style={{ display: "inline-block", width: "1em", height: "1em", marginRight: 4, border: "1px solid #888", background: `rgb(${rgb.join(",")})` }} />
              {rgb.join(" ")}
            </td>)}
          </tr>)}</tbody>
        </table>
      </div>
    </details>}
  </section>;
}
