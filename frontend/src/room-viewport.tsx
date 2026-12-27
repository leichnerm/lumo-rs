import { Component, lazy, Suspense, useState, type ReactNode } from "react";
import { api, type Status } from "./model";
import type { RoomInteraction, RoomViewProps } from "./room-view";

const RoomView = lazy(async () => ({ default: (await import("./room-view")).RoomView }));

class ViewBoundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false };
  static getDerivedStateFromError() { return { failed: true }; }
  render() {
    return this.state.failed
      ? <p className="room-fallback" role="status">3D preview unavailable.</p>
      : this.props.children;
  }
}

type Props = Pick<RoomViewProps, "room" | "view" | "background" | "output" | "weights" | "speakers" | "wave"> & {
  simulated?: boolean;
  status: Status;
  online: boolean;
  tvPreview: boolean;
  interaction?: RoomInteraction;
};

export function RoomViewport({ simulated, status, online, tvPreview, interaction = { editing: false }, ...view }: Props) {
  const [screenReady, setScreenReady] = useState(false);
  const [identifyError, setIdentifyError] = useState("");
  async function identify(id: string) {
    if (simulated || !online || !status.processingActive) return;
    setIdentifyError("");
    try {
      await api(`lights/${encodeURIComponent(id)}/identify`, "POST");
    } catch {
      setIdentifyError("Could not identify the light. Double-tap to retry.");
    }
  }
  const playing = online && status.processingActive && (status.state === "streaming" || status.state === "ended");
  const screenStatus = simulated ? "Simulation · 120 BPM" : !online ? "TV preview disconnected" : !status.desiredRunning ? "Processing is off"
    : status.powerState === "standby" ? "Standby · Processing off"
    : status.musicActive && !status.videoActive ? "Music Assistant"
    : status.state === "off" ? "Waiting for music"
    : status.state === "stalled" ? "Waiting for Tizen frames"
    : status.state === "starting" ? "Starting capture…" : !playing ? "TV source unavailable"
    : tvPreview && !screenReady ? "Waiting for TV preview…" : identifyError;
  return <div className="room-canvas">
    <ViewBoundary><Suspense fallback={<p className="room-fallback">Loading room…</p>}>
      <RoomView {...view} {...interaction} playing={tvPreview && playing} onIdentify={identify}
        generation={status.capture.generation} onScreenReady={setScreenReady} />
    </Suspense></ViewBoundary>
    {screenStatus && <span className="room-screen-status" role="status">{screenStatus}</span>}
  </div>;
}
