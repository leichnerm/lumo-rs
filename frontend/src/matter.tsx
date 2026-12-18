import { QRCodeSVG } from "qrcode.react";
import { useEffect, useRef, useState } from "react";
import { api } from "./model";

type Options = { enabled: boolean; dynamics: boolean; immersion: boolean };
type Status = Options & {
  running: boolean;
  failed: boolean;
  fabrics: string[];
  remaining: number;
  window: number | null;
  pairing?: { code: string; payload: string };
};

export function MatterSetup({ online }: { online: boolean }) {
  const [status, setStatus] = useState<Status>();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const generation = useRef(0);

  useEffect(() => {
    if (busy || !online) return;
    const controller = new AbortController();
    const version = generation.current;
    let timer: number;
    async function refresh() {
      try {
        const next = await api<Status>("matter", "GET", undefined, controller.signal);
        if (controller.signal.aborted || version !== generation.current) return;
        setStatus(previous => ({
          ...next, pairing: next.remaining && previous?.window === next.window ? previous.pairing : undefined,
        }));
        timer = window.setTimeout(refresh, next.remaining ? 1000 : 3000);
      } catch {
        if (controller.signal.aborted || version !== generation.current) return;
        setStatus(undefined);
        timer = window.setTimeout(refresh, 3000);
      }
    }
    void refresh();
    return () => { controller.abort(); window.clearTimeout(timer); };
  }, [busy, online]);

  async function send(action: string, options?: Options) {
    ++generation.current;
    setBusy(true);
    setError("");
    try {
      setStatus(await api<Status>("matter", "POST", { action, options }));
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not update Matter.");
    } finally {
      setBusy(false);
    }
  }

  if (!status || !online) return <section className="surface"><h2>Matter</h2>
    <p role="status">{online ? "Connecting to Lumo…" : "Lumo is offline."}</p></section>;

  const { enabled, dynamics, immersion, remaining, pairing, fabrics } = status;
  const paired = fabrics.length > 0;
  const configure = (patch: Partial<Options>) => send("configure", { enabled, dynamics, immersion, ...patch });
  const label = !enabled ? "Disabled" : status.failed ? "Unavailable" : !status.running ? "Starting…"
    : remaining ? "Pairing open" : paired ? "Paired" : "Ready to pair";

  return <section className="surface matter-setup">
    <div className="room-heading">
      <h2>Matter</h2>
      <button role="switch" aria-label="Enable Matter" aria-checked={enabled} disabled={busy}
        onClick={() => configure({ enabled: !enabled })}>{enabled ? "On" : "Off"}</button>
    </div>
    <div className="matter-status" data-live={status.running} role="status">{label}</div>
    {!enabled && <p>Control Lumo from Home Assistant over your local network. Turning Matter off keeps your pairings.</p>}
    {status.failed && <p className="error">Matter could not start. Check UDP port 5540 and the service log, then turn Matter off and on.</p>}
    {enabled && <>
      <fieldset disabled={busy || paired || remaining > 0 || !status.running}>
        <legend>Exposed lights</legend>
        <label><input type="checkbox" checked disabled />Ambilight · processing and brightness</label>
        <label><input type="checkbox" checked={dynamics} onChange={e => configure({ dynamics: e.target.checked })} />Dynamics</label>
        <label><input type="checkbox" checked={immersion} onChange={e => configure({ immersion: e.target.checked })} />Immersion</label>
      </fieldset>
      {remaining > 0 ? <div className="matter-pair">
        {pairing ? <>
          <QRCodeSVG value={pairing.payload} size={208} marginSize={4} title="Matter pairing code" />
          <strong>{pairing.code}</strong>
          <p>In Home Assistant, add a Matter device. Scan this code or enter it manually.</p>
        </> : <p>Use the code from the original pairing window.</p>}
        <span>Expires in {Math.floor(remaining / 60)}:{String(remaining % 60).padStart(2, "0")}</span>
        <button disabled={busy} onClick={() => send("cancel")}>Cancel pairing</button>
      </div> : paired ? <>
        <div><h3>Paired networks</h3>
          {fabrics.map((name, i) => <p key={i}>{name}</p>)}
        </div>
        <p>Share Lumo from your paired controller to add another. Reset pairings to change the exposed lights.</p>
        <button className="matter-reset" disabled={busy} onClick={() => {
          if (confirm("Disconnect all Matter networks and erase their credentials? You will need to pair again.")) void send("reset");
        }}>Reset pairings</button>
      </> : <>
        <button className="device-action" disabled={busy || !status.running} onClick={() => send("pair")}>Open pairing window</button>
        <p>Pairing lasts five minutes. Only open it on a trusted network. Some controllers reject uncertified devices.</p>
      </>}
    </>}
    {error && <p role="alert" className="error">{error}</p>}
  </section>;
}
