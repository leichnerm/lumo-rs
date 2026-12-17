import { useState } from "react";
import type { Tile } from "./model";
import { attach, vertices } from "./room-geometry";

const shapes = ["Triangle", "Square", "Pentagon", "Hexagon"];

export function PanelEditor({ tiles, update }: { tiles: Tile[]; update: (tiles: Tile[]) => void }) {
  const [index, select] = useState(0);
  const [sides, choose] = useState(tiles[0].sides);
  const active = tiles[Math.min(index, tiles.length - 1)];
  const options = tiles.length === 64 ? [] : vertices(active).map((_, edge) =>
    attach(tiles, active, edge, sides)).filter(t => t !== undefined);
  const points = [...tiles, ...options].flatMap(vertices);
  const xs = points.map(([x]) => x);
  const ys = points.map(([, y]) => -y);
  const x = Math.min(...xs) - 0.15;
  const y = Math.min(...ys) - 0.15;
  const outline = (t: Tile) => vertices(t).map(([x, y]) => [x, -y].join(",")).join(" ");
  function button(label: string, action: () => void) {
    return { role: "button", tabIndex: 0, "aria-label": label, onClick: action,
      onKeyDown: (e: React.KeyboardEvent) => {
        if (e.key === "Enter" || e.key === " ") { e.preventDefault(); action(); }
      } };
  }
  return <>
    {tiles.length === 1 && <label>First panel
      <select value={tiles[0].sides} onChange={e => {
        const n = Number(e.target.value);
        choose(n);
        update([{ ...active, sides: n }]);
      }}>
        {shapes.map((name, i) => <option key={name} value={i + 3}>{name}</option>)}
      </select>
    </label>}
    <label>Attach shape<select value={sides} onChange={e => choose(Number(e.target.value))}>
      {shapes.map((name, i) => <option key={name} value={i + 3}>{name}</option>)}
    </select></label>
    <svg className="panel-map" viewBox={[x, y, Math.max(...xs) - x + 0.15, Math.max(...ys) - y + 0.15].join(" ")}>
      {tiles.map((t, i) => <g key={i} {...button("Select panel " + (i + 1), () => select(i))}>
        <polygon points={outline(t)} fill={active === t ? "var(--accent)" : "#a5b5c8"} stroke="#171c21" strokeWidth=".025" />
        <text x={t.x} y={-t.y}>{i + 1}</text>
      </g>)}
      {options.map((t, i) => <g key={i} {...button("Attach " + shapes[sides - 3] + " " + (i + 1), () => {
        select(tiles.length);
        update([...tiles, t]);
      })}>
        <polygon points={outline(t)} fill="#283c38" stroke="var(--accent)" strokeWidth=".018" strokeDasharray=".06 .04" />
        <text x={t.x} y={-t.y} fill="white">+</text>
      </g>)}
    </svg>
    <small>Select a panel, then + to attach along a free edge.</small>
    <div className="room-heading">{tiles.length} / 64 panels
      <button type="button" disabled={tiles.length === 1} onClick={() => update(tiles.slice(0, -1))}>Remove last</button>
    </div>
  </>;
}
