import { useEffect, useState } from "react";
import { api, type Wled } from "./model";

export const initialWled: Wled = {
  provider: "wled", ip: "", count: 0, fps: 60, enabled: true,
  reverse: false, vertical: false, right: false, bottom: false, stop: "restore",
};

type Stats = { fps: number; packets: number; bytes: number; errors: number; skipped: number; testing: boolean; sending: boolean };
type Info = { name: string; ver: string; leds: { count: number } };

export function WledSetup({ value: w, change, suggest, id, saved }: {
  value: Wled; change: (w: Wled) => void; suggest: (name: string) => void; id?: string; saved: boolean;
}) {
  const [found, setFound] = useState<Record<string, string>>();
  const [stats, setStats] = useState<Stats>();
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const patch = (fields: Partial<Wled>) => change({ ...w, ...fields });

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setMessage("");
    try { await action(); }
    catch (e) { setMessage(e instanceof Error ? e.message : "Request failed."); }
    finally { setBusy(false); }
  }
  async function search(signal?: AbortSignal) {
    const results = await api<Record<string, string>>("wled/discover", "POST", {}, signal);
    setFound(results);
  }
  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    let timer: number;
    async function refresh() {
      try {
        const status = await api<Record<string, Stats>>("wled", "GET", undefined, signal);
        if (id) setStats(status[id]);
      } catch { setStats(undefined); }
      if (!signal.aborted) timer = window.setTimeout(refresh, 1000);
    }
    if (id) void refresh();
    else void search(signal).catch(() => { if (!signal.aborted) setFound({}); });
    return () => { controller.abort(); clearTimeout(timer); };
  }, [id]);

  function probe(ip: string) {
    patch({ ip });
    void run(async () => {
      const info = await api<Info>("wled/info", "POST", ip);
      patch({ ip, count: info.leds.count });
      suggest(info.name);
      setMessage(`${info.name} · WLED ${info.ver} · ${info.leds.count} LEDs`);
    });
  }

  return <fieldset disabled={busy}>
    <div className="room-heading"><strong>DDP · RGB · UDP 4048</strong>
      <button onClick={() => run(() => search())}>Search LAN</button></div>
    {found && !Object.keys(found).length && <small>No controllers found. Enter an address below.</small>}
    {found && Object.entries(found).map(([ip, host]) =>
      <button key={ip} onClick={() => probe(ip)}>{host} · {ip}</button>)}
    <label>Private IPv4 address<input placeholder="192.168.1.42" value={w.ip}
      onChange={e => { patch({ ip: e.target.value.trim() }); setMessage(""); }} /></label>
    <button disabled={!w.ip} onClick={() => probe(w.ip)}>Test connection &amp; read LED count</button>
    {message && <small role="status">{message}</small>}
    <label>LED count<input type="number" min="1" max="1024" value={w.count || ""}
      onChange={e => patch({ count: Number(e.target.value) })} /></label>
    {w.count > 1024 && <small>Room supports up to 1024 LEDs.</small>}
    <label>Maximum FPS · {w.fps}<input type="range" min="15" max="60" value={w.fps}
      onChange={e => patch({ fps: e.target.valueAsNumber })} /></label>
    <label>On processing stop<select value={w.stop} onChange={e => patch({ stop: e.target.value as Wled["stop"] })}>
      <option value="restore">Restore WLED after timeout</option>
      <option value="blackout">Blackout</option><option value="hold">Hold last frame</option>
    </select></label>
    <label>Output<select value={Number(w.enabled)} onChange={e => patch({ enabled: e.target.value === "1" })}>
      <option value="1">Enabled</option><option value="0">Disabled</option></select></label>
    <label>Pixel order<select value={Number(w.reverse)} onChange={e => patch({ reverse: e.target.value === "1" })}>
      <option value="0">Forward</option><option value="1">Reverse</option></select></label>
    <details><summary>Matrix wiring</summary>
      <label>Start corner<select value={Number(w.right) + 2 * Number(w.bottom)}
        onChange={e => patch({ right: !!(Number(e.target.value) & 1), bottom: Number(e.target.value) >= 2 })}>
        {["Top left", "Top right", "Bottom left", "Bottom right"].map((v,i) => <option key={v} value={i}>{v}</option>)}
      </select></label>
      <label>Scan by<select value={Number(w.vertical)} onChange={e => patch({ vertical: e.target.value === "1" })}>
        <option value="0">Rows</option><option value="1">Columns</option></select></label>
      <small>Set serpentine wiring in Room. Use linear realtime addressing in WLED.</small>
    </details>
    {id && saved && w.enabled && <>
      <div className="actions">{["identify", "chase", "cancel"].map((pattern, i) =>
        <button key={pattern} onClick={() => run(() => api("wled/test", "POST", { id, pattern }))}>
          {["Identify", "RGB chase", "Stop test"][i]}</button>)}</div>
      {stats && <small>{stats.testing ? "Testing" : stats.sending ? "Sending" : "Idle"}
        {stats.sending && ` · ${stats.fps} FPS · ${stats.packets} packets/s · ${(stats.bytes * .008).toFixed(1)} kbit/s`}
        {" · "}{stats.skipped} skipped slots · {stats.errors} send errors · UDP delivery unconfirmed</small>}
    </>}
  </fieldset>;
}
