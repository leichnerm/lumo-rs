import { create } from "zustand";

export type ResponseTuning = {
  attack: number | null;
  release: number | null;
  cut: number;
  flashSensitivity: number;
  flashAttack: number;
  flashDecay: number;
  flashGain: number;
  flashLimit: number;
};

export type RoomStyle = "halo" | "flow" | "echo" | "aurora" | "relief" | "stage";
export type Lighting = {
  spectrumLayout: "bars" | "mirror" | "radial" | "waterfall";
  favoriteStyles: RoomStyle[];
  favoritePalettes: string[];
  musicPerTrack: "off" | "preset" | "palette" | "both";
  musicLevels?: { brightness: number; dynamics: number } | null;
  movieStyle: "classic" | "halo" | "flow" | "aurora";
  musicColors: [Rgb, Rgb];
  algorithms: {
    baseColors: boolean;
    flashDetection: boolean;
    motion: boolean;
    opticalFlow: boolean;
    radiance: boolean;
    stabilize: boolean;
  };
  mode: "natural" | "cinematic" | "vibrant";
  brightness: number;
  dynamics: number;
  saturation: number;
  floor: number;
  flashes: boolean;
  immersion: number;
  response: ResponseTuning;
};

export type Source =
  | { kind: "hyperhdr" }
  | { kind: "lumoUdp"; tvIp: string }
  | { kind: "synthetic"; pattern: string }
  | { kind: "file"; path: string; looping: boolean }
  | { kind: "camera"; index: number; width: number; height: number; fps: number };

export type Device = {
  index: number;
  name: string;
  modes: { width: number; height: number; minFps: number; maxFps: number }[];
};

export type Point = [number, number];
export type Rgb = [number, number, number];

export type Correction = {
  lut?: { enabled: boolean; offsets: Rgb[] } | null;
  profile?: { knots: [number, number, number, number][]; mix: [Point, Point, Point] } | null;
  blackLevel: number;
  whiteBalance: Rgb;
  gains: Rgb;
  contrast: number;
  gamma: number;
  saturation: number;
};

export type Calibration = {
  corners: [Point, Point, Point, Point];
  inset: number;
  correction: Correction;
};

export type Scene = {
  generation: number;
  sequence: number;
  settingsRevision: number;
  rectifiedSize: [number, number];
  calibrationNeedsReview: boolean;
  active: { x: number; y: number; width: number; height: number };
  grid: [number, number];
  cells: { rgb: Rgb; luminance: number }[];
  palette: { rgb: Rgb; weight: number }[];
  brightness: number;
  saturation: number;
  panDelta: Point;
  sources: { position: Point; rgb: Rgb; strength: number; wave: boolean }[];
  highlights: { position: Point; rgb: Rgb; velocity: number; velocityY: number; exited: boolean }[];
  events: { changes: number[]; localFlash: number[]; globalFlash: number; cut: boolean };
  lastFlash: { sequence: number; localEventId: number | null; globalEventId: number | null; globalScore: number; localScores: number[] } | null;
  captureOverwrites: number;
  skippedSequences: number;
  ageMs: number;
  timingsMs: Record<string, number>;
};

export type Vec3 = [number, number, number];
export type Mapping =
  | { kind: "spatial" | "edge" | "ambient" }
  | { kind: "fixed"; rgb: Rgb }
  | { kind: "custom"; rect: [number, number, number, number] };
export type LightOverrides = {
  mode?: Lighting["mode"] | null;
  gain?: number | null;
  dynamics?: number | null;
  saturation?: number | null;
  floor?: number | null;
  ambient?: number | null;
  radius?: number | null;
  rgbGains?: Vec3 | null;
  noise?: number | null;
  shimmer?: number | null;
  waves?: number | null;
  flashSensitivity?: number | null;
  flashes?: boolean | null;
};
export type Tile = { x: number; y: number; angle: number; sides: number };
export type Strip = {
  panels?: { tiles: Tile[]; tilt: number };
  matrix?: { columns: number; rows: number; serpentine: boolean; tilt: number };
  mode: "addressable" | "uniform" | "monochrome";
  count: number; spacingMm: number; yaw: number; pitch: number; tint: Rgb;
};
export type Pixel = { rgb: Rgb; brightness: number };
export type PointLight = { strip?: Strip; id: string; name: string; position: Vec3; mapping: Mapping; overrides: LightOverrides };
export type Room = { size: Vec3; tv: { center: Vec3; diagonalInches: number }; lights: PointLight[] };
export type VirtualOutput = {
  music?: { style: string | null; reason: string | null; bands: number[]; energy: number; bpm: number | null; beats: number[]; preset: string | null; palette: string | null; analyzing: boolean; hasTitle: boolean } | null;
  revision: number;
  sceneRevision: number | null;
  generation: number | null;
  ambientRgb: Rgb | null;
  lights: { pixels?: Pixel[]; id: string; rgb: Rgb; sampledRgb: Rgb | null; brightness: number; flash: number }[];
};

export type Wled = {
  provider: "wled"; ip: string; count: number; fps: number; enabled: boolean;
  reverse: boolean; vertical: boolean; right: boolean; bottom: boolean;
  stop: "restore" | "blackout" | "hold";
};
export type DeviceTarget = Wled | { provider: "yeelight"; ip: string } | { provider: "screen" } | { provider: "hue"; area: string; channel: number };
export type OutputDevice = {
  id: string;
  name: string;
  brightness: number;
  target: DeviceTarget;
  light: string | null;
};

export type Settings = {
  studio: import("./studio").Studio;
  input: {
    mode: "video" | "music" | "auto" | "hybrid";
    server: string | null;
    automaticStandby: boolean;
    effect: RoomStyle | "smooth" | "pulse" | "spectrum" | "studio";
  };
  devices: OutputDevice[];
  revision: number;
  source: Source;
  calibration: Calibration;
  analysis: { profile: "custom" | "eco" | "balanced" | "quality" | "detail" | "highDetail" | "auto"; maxFps: number; size: [number, number]; grid: [number, number]; detectBars: boolean; brightness: number; saturation: number };
  room: Room;
  lighting: Lighting;
};

export type Status = {
  flowAvailable: boolean;
  desiredRunning: boolean;
  processingActive: boolean;
  musicActive: boolean;
  videoActive: boolean;
  powerState: "active" | "standby" | "off" | "draining";
  musicConnection: "disabled" | "connecting" | "connected" | "retrying";
  state: "stalled" | "waiting" | "starting" | "streaming" | "reconnecting" | "ended" | "error" | "off";
  revision: number;
  source: Settings["source"];
  fps: number | null;
  latencyMs: number | null;
  capture: {
    generation: number;
    width: number | null;
    height: number | null;
    nominalFps: number | null;
    overwritten: number;
    recovery?: { recoveredFrames: number; interpolatedBlocks: number };
    error: string | null;
  };
};

type Connection = "connecting" | "online" | "offline" | "locked";

export const useLumo = create<{
  settings?: Settings;
  status?: Status;
  connection: Connection;
}>()(() => ({ connection: "connecting" }));

export class ApiError extends Error {
  constructor(public readonly status: number, message: string) {
    super(message);
  }
}

export async function api<T>(path: string, method = "GET", data?: unknown, signal?: AbortSignal): Promise<T> {
  const response = await fetch(`/api/${path}`, {
    method,
    signal,
    ...(data === undefined ? {} : {
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(data),
    }),
  });
  if (!response.ok) {
    const body = await response.json().catch(() => undefined);
    throw new ApiError(response.status, body?.error ?? `Request failed (${response.status}).`);
  }
  return response.status === 204 ? undefined as T : response.json();
}

export function acceptSettings(settings: Settings) {
  useLumo.setState((state) => !state.settings || settings.revision >= state.settings.revision
    ? { settings }
    : state);
}

export function connect() {
  const lifetime = new AbortController();
  const { signal } = lifetime;
  let socket: WebSocket | undefined;
  let retry: ReturnType<typeof setTimeout>;
  let retryMs = 500;

  const reconnect = () => {
    if (signal.aborted) return;
    useLumo.setState({ connection: "offline" });
    retry = setTimeout(start, retryMs);
    retryMs = Math.min(8000, retryMs * 2);
  };

  async function start() {
    try {
      const [settings, status] = await Promise.all([
        api<Settings>("config", "GET", undefined, signal),
        api<Status>("status", "GET", undefined, signal),
      ]);
      if (signal.aborted) return;
      useLumo.setState({ settings, status });
      const url = new URL("/api/events", location.href);
      url.protocol = location.protocol === "https:" ? "wss:" : "ws:";
      const currentSocket = new WebSocket(url);
      socket = currentSocket;
      currentSocket.onopen = () => {
        if (signal.aborted) return;
        retryMs = 500;
        useLumo.setState({ connection: "online" });
      };
      currentSocket.onmessage = async (event) => {
        const snapshot = JSON.parse(event.data);
        if (snapshot.version !== 1 || snapshot.type !== "snapshot") return;
        const status: Status = snapshot.status;
        useLumo.setState({ status });
        if (status.revision !== useLumo.getState().settings?.revision) {
          try {
            const updated = await api<Settings>("config", "GET", undefined, signal);
            if (!signal.aborted) acceptSettings(updated);
          } catch {
            if (!signal.aborted) currentSocket.close();
          }
        }
      };
      currentSocket.onclose = reconnect;
      currentSocket.onerror = () => currentSocket.close();
    } catch (error) {
      if (signal.aborted) return;
      if (error instanceof ApiError && error.status === 401) {
        useLumo.setState({ connection: "locked", settings: undefined, status: undefined });
      } else {
        reconnect();
      }
    }
  }

  void start();
  return () => {
    lifetime.abort();
    clearTimeout(retry);
    socket?.close();
  };
}
