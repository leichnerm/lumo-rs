import { QRCodeSVG } from "qrcode.react";
import { useEffect, useState } from "react";
import { api, type OutputDevice } from "./model";

export function ScreenSetup({ device }: { device: OutputDevice }) {
  const [base, setBase] = useState<string | null>();
  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    let timer: number;
    async function refresh() {
      const url = await api<string | null>("screens", "GET", undefined, signal).catch(() => null);
      if (signal.aborted) return;
      setBase(url);
      timer = window.setTimeout(refresh, 3000);
    }
    void refresh();
    return () => {
      controller.abort();
      window.clearTimeout(timer);
    };
  }, []);

  const url = base && base + device.id;
  return <div className="screen-setup">
      {url ? <>
        <QRCodeSVG value={url} size={192} marginSize={4} level="M" title={`Screen for ${device.name}`} />
        <a href={url} target="_blank" rel="noreferrer">{url}</a>
        <p>Scan on another device on the same network. Anyone on the LAN can view this color without signing in.</p>
      </> : <p>{base === undefined ? "Finding the screen address…" : "Waiting for a private IPv4 network. Check the connection on the Lumo host."}</p>}
  </div>;
}
