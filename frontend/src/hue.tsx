import { useEffect, useState } from "react";
import { api } from "./model";

export type Area = { id: string; name: string; channels: number[] };
type Setup = {
  bridge?: string;
  bridges?: string[];
  external?: boolean;
  saved?: boolean;
  areas?: Area[];
  area?: string;
};

export function HueSetup({ onArea }: { onArea: (area?: Area) => void }) {
  const [setup, setSetup] = useState<Setup>({});
  const [bridge, setBridge] = useState("");
  const [area, setArea] = useState("");
  const [busy, setBusy] = useState("");
  const [error, setError] = useState("");
  const [done, setDone] = useState(false);
  const [refreshed, setRefreshed] = useState(false);

  async function perform(action: string) {
    setBusy(action);
    setError("");
    setDone(false);
    try {
      let result = await api<Setup>("hue", "POST", {
        action, ...(action === "pair" || action === "refresh" ? { bridge: bridge.trim() } : {}),
        ...(action === "save" ? { bridge: setup.bridge, area } : {}),
      });
      if ((action === "status" || action === "forget") && !result.bridge && !result.external) {
        onArea(undefined);
        setSetup({});
        setBusy("discover");
        result = await api<Setup>("hue", "POST", { action: "discover" });
      }
      setRefreshed(action === "refresh");
      setSetup(result);
      setBridge(result.bridge ?? result.bridges?.[0] ?? "");
      setArea(result.areas?.find(a => a.id === result.area)?.id ?? result.areas?.[0]?.id ?? "");
      onArea(result.saved && action !== "refresh" ? result.areas?.find(a => a.id === result.area) : undefined);
      setDone(action === "save");
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not reach Lumo.");
    } finally {
      setBusy("");
    }
  }

  useEffect(() => { void perform("status"); }, []);
  return <div className="hue">
    {busy && <p role="status">{busy === "discover" ? "Looking for bridges on your network…" : "Please wait…"}</p>}
    {error && <p className="error" role="alert">{error}</p>}
    {setup.external ? <p>Hue outputs are managed by the startup file.</p> :
      <fieldset disabled={!!busy}>
        {!setup.bridge ? <>
          {setup.bridges?.length ? <label>Hue Bridge
            <select value={setup.bridges.includes(bridge) ? bridge : ""} onChange={e => setBridge(e.target.value)}>
              {setup.bridges.map(ip => <option key={ip}>{ip}</option>)}
              <option value="">Enter IP manually</option>
            </select>
          </label> : !busy && <p>No bridges found. Check your local network or enter the bridge IP.</p>}
          {!setup.bridges?.includes(bridge) && <label>Bridge IP
            <input placeholder="192.168.1.42" value={bridge} onChange={e => setBridge(e.target.value)} />
          </label>}
          <p>Check the address, then press the round link button on your Hue Bridge.</p>
          <div><button className="hue-action" disabled={!bridge.trim()} onClick={() => perform("pair")}>Pair bridge</button>
            <button onClick={() => perform("discover")}>Search again</button></div>
        </> : <>
          <p>{setup.saved ? "Saved bridge" : "Paired bridge"} · {setup.bridge}</p>
          {setup.areas?.length ? <>
            <label>Entertainment area
              <select value={area} onChange={e => { setArea(e.target.value); setDone(false); }}>
                {setup.areas.map(a => <option key={a.id} value={a.id}>{a.name}</option>)}
              </select>
            </label>
            {setup.saved && setup.area !== area && <p>Changing areas pauses devices in the previous area.</p>}
            {refreshed && <p>Save the area to use the refreshed channels.</p>}
            <button className="hue-action" disabled={!area} onClick={() => perform("save")}>Save area</button>
            {done && <strong role="status">Hue settings saved</strong>}
          </> : <p>Create an Entertainment area in the Hue app, then refresh.</p>}
          <div><button onClick={() => perform("refresh")}>Refresh areas</button>
            <button onClick={() => {
              if (window.confirm("Stop Hue output and forget the bridge on this device?")) void perform("forget");
            }}>Forget bridge</button></div>
        </>}
      </fieldset>}
  </div>;
}
