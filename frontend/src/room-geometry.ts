import type { PointLight, Room, Strip, Tile, Vec3 } from "./model";

export function screenSize(diagonal: number): [number, number] {
  const height = diagonal * 0.0254 / Math.hypot(1, 16 / 9);
  return [height * 16 / 9, height];
}

export function add(a: Vec3, b: Vec3): Vec3 {
  return [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
}

export function subtract(a: Vec3, b: Vec3): Vec3 {
  return [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
}

export function withGeometry(room: Room, size: Vec3, tv: Room["tv"]): Room {
  const offset = subtract(room.tv.center, tv.center);
  return { size, tv, lights: room.lights.map((light) => ({
    ...light, position: add(light.position, offset),
  })) };
}

export function ledCell(strip: Strip, index: number): [number, number] {
  const columns = strip.matrix?.columns ?? strip.count;
  const row = Math.floor(index / columns);
  const x = index % columns;
  return [strip.matrix?.serpentine && row % 2 ? columns - 1 - x : x, row];
}

export function ledOffset(strip: Strip, index: number): Vec3 {
  const tile = strip.panels?.tiles[index];
  if (tile) return transform(strip, tile.x, tile.y);
  const [column, row] = ledCell(strip, index);
  const x = column - ((strip.matrix?.columns ?? strip.count) - 1) / 2;
  const y = ((strip.matrix?.rows ?? 1) - 1) / 2 - row;
  return transform(strip, x, y);
}

function transform(strip: Strip, x: number, y: number): Vec3 {
  const pitch = strip.pitch * Math.PI / 180;
  const yaw = strip.yaw * Math.PI / 180;
  const tilt = (strip.panels?.tilt ?? strip.matrix?.tilt ?? 0) * Math.PI / 180;
  const horizontal = x * Math.cos(pitch) - y * Math.sin(pitch);
  const vertical = x * Math.sin(pitch) + y * Math.cos(pitch);
  const depth = vertical * Math.sin(tilt);
  return [
    horizontal * Math.cos(yaw) - depth * Math.sin(yaw),
    vertical * Math.cos(tilt),
    horizontal * Math.sin(yaw) + depth * Math.cos(yaw),
  ].map(v => v * strip.spacingMm / 1000) as Vec3;
}

type XY = [number, number];

export function vertices(tile: Tile): XY[] {
  const radius = 0.5 / Math.sin(Math.PI / tile.sides);
  return Array.from({ length: tile.sides }, (_, i) => {
    const a = tile.angle + (2 * i - 1) * Math.PI / tile.sides;
    return [tile.x + radius * Math.cos(a), tile.y + radius * Math.sin(a)];
  });
}

function separates(a: XY[], b: XY[]) {
  return a.some(([x, y], i) => {
    const [u, v] = a[(i + 1) % a.length];
    return b.every(([p, q]) => (u - x) * (q - y) - (v - y) * (p - x) <= 1e-7);
  });
}

export function attach(tiles: Tile[], parent: Tile, edge: number, sides: number) {
  const a = parent.angle + edge * 2 * Math.PI / parent.sides;
  const apothem = (n: number) => 0.5 / Math.tan(Math.PI / n);
  const distance = apothem(parent.sides) + apothem(sides);
  const tile = { sides, angle: (a + Math.PI) % (2 * Math.PI),
    x: parent.x + distance * Math.cos(a), y: parent.y + distance * Math.sin(a) };
  const polygon = vertices(tile);
  return tiles.every(t => {
    const other = vertices(t);
    return separates(polygon, other) || separates(other, polygon);
  }) ? tile : undefined;
}

function bounds(strip: Strip): [number, number][] {
  if (strip.panels) {
    const points = strip.panels.tiles.flatMap(vertices).map(([x, y]) => transform(strip, x, y));
    return [0, 1, 2].map(i => {
      const values = points.map(p => p[i]);
      return [Math.min(...values), Math.max(...values)];
    });
  }
  const left = ledOffset(strip, 0);
  const right = ledOffset(strip, (strip.matrix?.columns ?? strip.count) - 1);
  return left.map((v, i) => {
    const half = Math.max(Math.abs(v), Math.abs(right[i]));
    return [-half, half];
  });
}

export function moveLights(room: Room, ids: string[], anchor: string, target: Vec3, snap: number, surface = false): Room {
  const selection = room.lights.filter((light) => ids.includes(light.id));
  const origin = selection.find((light) => light.id === anchor);
  if (!origin) return room;
  const delta = subtract(target, origin.position).map((value, i) => {
    const positions = selection.flatMap((light) => {
      const center = light.position[i] + room.tv.center[i];
      const [min, max] = light.strip ? bounds(light.strip)[i] : [0, 0];
      return [center + min, center + max];
    });
    const absolute = origin.position[i] + room.tv.center[i];
    const min = -Math.min(...positions);
    const max = room.size[i] - Math.max(...positions);
    if (surface && Math.abs(value) > 1e-8) {
      const threshold = Math.min(0.12, room.size[i] / 12);
      if (Math.abs(value - min) < threshold) return min;
      if (Math.abs(value - max) < threshold) return max;
    }
    const d = snap && Math.abs(value) > 1e-8 ? Math.round((absolute + value) / snap) * snap - absolute : value;
    return Math.max(min, Math.min(max, d));
  }) as Vec3;

  return { ...room, lights: room.lights.map((light) => {
    if (!ids.includes(light.id)) return light;
    const world = add(add(light.position, room.tv.center), delta);
    const position = world.map((v, i) => Math.max(0, Math.min(room.size[i], v)) - room.tv.center[i]) as Vec3;
    return { ...light, position };
  }) };
}

export type StripEdit = Pick<PointLight, "id" | "position"> & { strip: Strip };

export function atTvEdge(room: Room, edit: StripEdit, edge: "Above" | "Below" | "Left" | "Right"): StripEdit {
  const [width, height] = screenSize(room.tv.diagonalInches);
  const vertical = edge === "Left" || edge === "Right";
  const sign = edge === "Left" || edge === "Below" ? -1 : 1;
  const { matrix, panels } = edit.strip;
  const strip = { ...edit.strip, pitch: vertical && !matrix && !panels ? 90 : 0, yaw: 0,
    ...(panels && { panels: { ...panels, tilt: 0 } }), matrix: matrix && { ...matrix, tilt: 0 } };
  const gap = 0.06 - sign * bounds(strip)[vertical ? 0 : 1][sign > 0 ? 0 : 1];
  return {
    ...edit,
    position: vertical ? [sign * (width / 2 + gap), 0, 0] : [0, sign * (height / 2 + gap), 0],
    strip,
  };
}

export function previewStrip(room: Room, edit: StripEdit): { room: Room; error?: string; shifted?: boolean } {
  const { count, spacingMm, yaw, pitch, matrix, panels } = edit.strip;
  const remaining = room.lights.reduce((n, l) => l.id === edit.id ? n : n - (l.strip?.count ?? 0), 1024);
  if (matrix && (![matrix.columns, matrix.rows].every(n => Number.isInteger(n) && n > 0) || matrix.columns * matrix.rows !== count))
    return { room, error: "Enter positive whole numbers for rows and columns." };
  if (!(Math.abs(panels?.tilt ?? matrix?.tilt ?? 0) <= 90)) return { room, error: "Use ±90° tilt." };
  if (!Number.isInteger(count) || count < 1 || count > remaining)
    return { room, error: `Choose 1–${remaining} LEDs. The room holds up to 1024.` };
  if (!(spacingMm >= 0.1 && spacingMm <= 1000)) return { room, error: "Set spacing between 0.1 and 1000 mm." };
  if (!(Math.abs(yaw) <= 180 && Math.abs(pitch) <= (matrix || panels ? 180 : 90))) return { room, error: matrix || panels ? "Use ±180° yaw and roll." : "Use ±180° yaw and ±90° pitch." };
  if (!edit.position.every(Number.isFinite)) return { room, error: "Enter all three center coordinates." };
  const limits = bounds(edit.strip);
  const axis = limits.findIndex(([min, max], i) => max - min > room.size[i] + 1e-9);
  if (axis >= 0) return { room, error: `${panels ? "Assembly" : matrix ? "Matrix" : "Strip"} won't fit. It needs ${(limits[axis][1] - limits[axis][0]).toFixed(3)} m along ${"XYZ"[axis]}, available ${room.size[axis]} m. Shorten or rotate it.` };
  const position = edit.position.map((v, i) => Math.min(room.size[i] - limits[i][1] - room.tv.center[i],
    Math.max(-limits[i][0] - room.tv.center[i], v))) as Vec3;
  return {
    room: { ...room, lights: room.lights.map(l => l.id === edit.id ? { ...l, strip: edit.strip, position } : l) },
    shifted: position.some((v, i) => Math.abs(v - edit.position[i]) > 1e-8),
  };
}

// Recover the strip direction after a world-space gizmo rotation. Roll has no effect on a line.
export function stripAngles([x, y, z]: Vec3, previousYaw: number) {
  const horizontal = Math.hypot(x, z);
  const degrees = (v: number) => Math.round(v * 1800 / Math.PI) / 10;
  return {
    yaw: horizontal < 1e-8 ? previousYaw : degrees(Math.atan2(z, x)),
    pitch: degrees(Math.atan2(y, horizontal)),
  };
}
