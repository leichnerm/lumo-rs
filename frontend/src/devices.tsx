import { MatterSetup } from "./matter";
import { WledSetup, initialWled } from "./wled";
import { useState } from "react";
import { HueSetup, type Area } from "./hue";
import { YeelightSetup } from "./yeelight";
import { ScreenSetup } from "./screens";
import { acceptSettings, api, type OutputDevice, type Settings } from "./model";

function useDevices(settings: Settings) {
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  async function save(devices: OutputDevice[]) {
    setSaving(true);
    setError("");
    try {
      acceptSettings(await api<Settings>("config", "PATCH", {
        expectedRevision: settings.revision, changes: { devices },
      }));
      return true;
    } catch (e) {
      setError(e instanceof Error ? e.message : "Could not save devices.");
      return false;
    } finally {
      setSaving(false);
    }
  }
  return { saving, error, save };
}

function channelName(settings: Settings, device: OutputDevice) {
  return settings.room.lights.find(l => l.id === device.light)?.name ?? "Unassigned";
}

export function AssignDevices({ settings, light, disabled }: { settings: Settings; light: string; disabled: boolean }) {
  const { saving, save, error } = useDevices(settings);
  const assign = (id: string, value: string | null) =>
    save(settings.devices.map(d => d.id === id ? { ...d, light: value } : d));
  const strip = settings.room.lights.find(l => l.id === light)?.strip;
  const available = settings.devices.filter(d => d.light !== light &&
    (strip ? d.target.provider === "wled" && d.target.count === strip.count : d.target.provider !== "wled"));
  return <fieldset className="assign-devices" disabled={saving || disabled}>
    <div className="room-heading"><strong>Assigned devices</strong><a href="#devices">Manage devices →</a></div>
    {settings.devices.filter(d => d.light === light).map(d =>
      <div key={d.id} className="room-heading">{d.name}
        <button aria-label={`Unassign ${d.name}`} onClick={() => assign(d.id, null)}>Unassign</button>
      </div>)}
    {available.length > 0 && <select aria-label="Assign device" value="" onChange={event => {
      const device = available.find(d => d.id === event.target.value);
      if (device && (!device.light || confirm(`Move ${device.name} from ${channelName(settings, device)} to this light?`))) {
        void assign(device.id, light);
      }
    }}>
      <option disabled value="">Assign device…</option>
      {available.map(d => <option key={d.id} value={d.id}>{d.name} · {channelName(settings, d)}</option>)}
    </select>}
    {strip && <small>WLED · {strip.count} LEDs required. Unassign before changing LED count or mode.</small>}
    {!settings.devices.length && <span>Add a device to use this light as its channel.</span>}
    {error && <span role="alert" className="error">{error}</span>}
  </fieldset>;
}

export function Devices({ settings, online }: { settings: Settings; online: boolean }) {
  const { devices } = settings;
  const [selection, select] = useState(devices[0]?.id ?? "");
  const [matter, showMatter] = useState(false);
  const device = devices.find(d => d.id === selection);
  return <div className="devices">
    <section className="surface device-list">
      <div className="room-heading">
        <h2>My devices · {devices.length}</h2>
        {device && <button className="device-action" onClick={() => { showMatter(false); select(""); }}>+ Add device</button>}
      </div>
      {!devices.length && <p>Add a screen or lamp, then assign it to a light in the 3D room.</p>}
      {devices.map(d => <button key={d.id} aria-pressed={!matter && device?.id === d.id} onClick={() => { showMatter(false); select(d.id); }}>
        <span><strong>{d.name}</strong><small>{d.target.provider === "screen" ? "Device screen" : d.target.provider === "wled" ? `WLED · ${d.target.ip} · ${d.target.count} LEDs` : d.target.provider === "yeelight" ? `Yeelight · ${d.target.ip}` : `Philips Hue · Channel ${d.target.channel}`}</small></span>
        <span>{channelName(settings, d)}</span>
      </button>)}
      <a href="#room">Assign channels in Workspace →</a>
      <h2 className="integration-title">Integrations</h2>
      <button aria-pressed={matter} onClick={() => showMatter(true)}>
        <span><strong>Matter</strong><small>Home Assistant and other controllers</small></span>
        <span>Configure →</span>
      </button>
      {matter && !device && <button onClick={() => showMatter(false)}>+ Add device</button>}
    </section>
    {matter ? <MatterSetup online={online} /> : <DeviceEditor key={JSON.stringify([device?.id, device?.name, device?.brightness, device?.target])}
      settings={settings} online={online} device={device} select={select} />}
  </div>;
}

function DeviceEditor({ settings, online, device, select }: {
  settings: Settings; online: boolean; device?: OutputDevice; select: (id: string) => void;
}) {
  const { devices } = settings;
  const { saving, save, error } = useDevices(settings);
  const [provider, setProvider] = useState(device?.target.provider ?? "screen");
  const [name, setName] = useState(device?.name ?? "");
  const [brightness, setBrightness] = useState(device?.brightness ?? 1);
  const savedIp = device?.target.provider === "yeelight" ? device.target.ip : "";
  const [wled, setWled] = useState(device?.target.provider === "wled" ? device.target : initialWled);
  const [ip, setIp] = useState(savedIp);
  const [area, setArea] = useState<Area>();
  const [channel, setChannel] = useState("");
  const original = device?.target.provider === "hue" ? device.target : undefined;
  const available = area?.channels.filter(id => !devices.some(d =>
    d.id !== device?.id && d.target.provider === "hue" && d.target.area === area.id && d.target.channel === id)) ?? [];
  const selected = channel || (original ? (original.area === area?.id ? String(original.channel) : "") : String(available[0] ?? ""));
  const target = provider === "wled" ? (wled.ip && wled.count > 0 && wled.count <= 1024 && wled.fps >= 15 && wled.fps <= 60 ? wled : undefined) :
    provider === "screen" ? { provider } :
    provider === "yeelight" ? (ip.trim() ? { provider, ip: ip.trim() } : undefined) :
    area && selected && available.includes(Number(selected)) ? { provider, area: area.id, channel: Number(selected) } : original;
  const unchanged = device && name.trim() === device.name && brightness === device.brightness &&
    JSON.stringify(target) === JSON.stringify(device.target);

  async function submit() {
    if (!target || !name.trim()) return;
    const id = device?.id ?? "device-" + Array.from(crypto.getRandomValues(new Uint8Array(16)),
      byte => byte.toString(16).padStart(2, "0")).join("");
    const next = { id, name: name.trim(), brightness, target, light: device?.light ?? null };
    if (await save(device ? devices.map(d => d.id === id ? next : d) : [...devices, next])) select(id);
  }

  return <section className="surface device-editor">
    <h2>{device ? "Device settings" : "Add device"}</h2>
    <fieldset disabled={!online || saving}>
      {!device && <label>Provider
        <select value={provider} onChange={e => setProvider(e.target.value as OutputDevice["target"]["provider"])}>
          <option value="screen">Device screen</option>
          <option value="hue">Philips Hue</option>
          <option value="wled">WLED · DDP RGB</option>
          <option value="yeelight">Yeelight Music Mode</option>
        </select>
      </label>}
      {provider === "wled" && <WledSetup value={wled} change={setWled} id={device?.id}
        saved={device?.target.provider === "wled" && JSON.stringify(device.target) === JSON.stringify(wled) && device.brightness === brightness}
        suggest={v => setName(old => old || v)} />}
      {provider === "yeelight" && <YeelightSetup ip={ip} setIp={setIp} savedIp={savedIp} assigned={!!device?.light} />}
      {provider === "hue" && <>
        <HueSetup onArea={a => { setArea(a); setChannel(""); }} />
        {area && <label>Hue channel
          <select value={selected} onChange={e => setChannel(e.target.value)}>
            {!selected && <option value="" disabled>{available.length ? "Choose a channel" : "All channels added"}</option>}
            {available.map(id => <option key={id} value={id}>{area.name} · Channel {id}</option>)}
          </select>
        </label>}
        {original && area?.id !== original.area && <p>This device belongs to an inactive area.</p>}
      </>}
      <label>Device name<input value={name} maxLength={80} placeholder={provider === "screen" ? "Tablet" : "Floor lamp"}
        onChange={e => setName(e.target.value)} /></label>
      <label>Device brightness · {Math.round(brightness * 100)}%
        <input type="range" min="0" max="1" step="0.01" value={brightness} onChange={e => setBrightness(e.target.valueAsNumber)} />
      </label>
      <div className="actions">
        <button className="device-action" disabled={!target || !name.trim() || unchanged} onClick={submit}>
          {device ? "Save changes" : "Add device"}
        </button>
        {device && <button onClick={async () => {
          if (!confirm(`Remove ${device.name} from Lumo?`)) return;
          const remaining = devices.filter(d => d.id !== device.id);
          if (await save(remaining)) select(remaining[0]?.id ?? "");
        }}>Remove device</button>}
      </div>
    </fieldset>
    {error && <p role="alert" className="error">{error}</p>}
    {device && <a href="#room">{channelName(settings, device)} · Edit in Workspace →</a>}
    {device?.target.provider === "screen" && <ScreenSetup device={device} />}
  </section>;
}
