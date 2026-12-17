import { useEffect, useState } from "react";
import { api } from "./model";

const statuses = {
  connecting: "Connecting…",
  streaming: "Music Mode connected",
  retrying: "Connection failed. Retrying… Check LAN Control and allow incoming TCP connections to Lumo.",
};

export function YeelightSetup({ ip, setIp, savedIp, assigned }: {
  ip: string; setIp: (ip: string) => void; savedIp: string; assigned: boolean;
}) {
  const [lamps, setLamps] = useState<Record<string, string>>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [status, setStatus] = useState("");

  async function search(signal?: AbortSignal) {
    setBusy(true);
    setError("");
    try {
      setLamps(await api<Record<string, string>>("yeelight/discover", "POST", {}, signal));
    } catch (e) {
      if (!signal?.aborted) setError(e instanceof Error ? e.message : "Search failed.");
    } finally {
      if (!signal?.aborted) setBusy(false);
    }
  }

  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    let timer: number;
    async function refresh() {
      try {
        const connections = await api<Record<string, keyof typeof statuses>>("yeelight", "GET", undefined, signal);
        setStatus(statuses[connections[savedIp]] ?? "Idle · Turn processing on to connect.");
      } catch {
        if (!signal.aborted) setStatus("Connection status unavailable.");
      }
      if (!signal.aborted) timer = window.setTimeout(refresh, 2000);
    }
    if (!savedIp) void search(signal);
    if (assigned) void refresh();
    return () => { controller.abort(); window.clearTimeout(timer); };
  }, [savedIp, assigned]);

  return <>
    <p>Enable LAN Control in the Yeelight app. Use an RGB lamp that supports Music Mode.</p>
    {lamps && Object.keys(lamps).length > 0 && <label>Discovered lamps
      <select value={Object.hasOwn(lamps, ip) ? ip : ""} onChange={e => setIp(e.target.value)}>
        <option value="">Choose a lamp or enter its IP</option>
        {Object.entries(lamps).map(([address, model]) =>
          <option key={address} value={address}>{model} · {address}</option>)}
      </select>
    </label>}
    {lamps && !Object.keys(lamps).length && !busy && <p>No compatible lamps found. You can enter the IP manually.</p>}
    {error && <p role="alert" className="error">{error}</p>}
    <label>Lamp IP<input placeholder="192.168.1.42" value={ip} onChange={e => setIp(e.target.value)} /></label>
    <div><button disabled={busy} onClick={() => search()}>{busy ? "Searching…" : "Search LAN"}</button></div>
    {savedIp && savedIp === ip && <p role="status">{assigned ? status : "Assign a light in Workspace to connect."}</p>}
  </>;
}
