import { useEffect, useRef, useState } from "react";
import { api, type Pixel, type Rgb, type Strip, type Vec3, type VirtualOutput } from "./model";

export type WeightMap = {
  revision: number;
  sceneRevision: number;
  generation: number;
  grid: [number, number];
  active: { x: number; y: number; width: number; height: number };
  rectifiedSize: [number, number];
  weights: number[];
};

export function useLightOutput(active: boolean) {
  const [output, setOutput] = useState<VirtualOutput>();
  useEffect(() => {
    if (!active) return;
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    async function readLights() {
      try {
        const next = await api<VirtualOutput>("lights", "GET", undefined, controller.signal);
        if (!controller.signal.aborted) setOutput(next);
      } catch {
        if (!controller.signal.aborted) setOutput(undefined);
      } finally {
        if (!controller.signal.aborted) timer = setTimeout(readLights, 85);
      }
    }
    void readLights();
    return () => { controller.abort(); clearTimeout(timer); };
  }, [active]);
  return active ? output : undefined;
}

export function useRoomPreview(active: boolean, light: string | undefined) {
  const output = useLightOutput(active);
  const [map, setMap] = useState<{ id: string; data: WeightMap }>();
  useEffect(() => {
    if (!active || !light) return;
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    async function readWeights(id: string) {
      try {
        const data = await api<WeightMap>(`lights/${encodeURIComponent(id)}/weights`, "GET", undefined, controller.signal);
        if (!controller.signal.aborted) setMap(data ? { id, data } : undefined);
      } catch {
        if (!controller.signal.aborted) setMap(undefined);
      } finally {
        if (!controller.signal.aborted) timer = setTimeout(() => readWeights(id), 280);
      }
    }
    void readWeights(light);
    return () => { controller.abort(); clearTimeout(timer); };
  }, [active, light]);
  return { output, weights: active && map?.id === light ? map?.data : undefined };
}

type DraftSample = WeightMap & { pixels?: Pixel[]; rgb: Rgb; sampledRgb: Rgb | null; brightness: number };

export function useDraftSample(id: string | undefined, position: Vec3 | undefined, revision: number, strip?: Strip) {
  const latest = useRef({ position, strip });
  latest.current = { position, strip };
  const [sample, setSample] = useState<{ id: string; data: DraftSample }>();
  useEffect(() => {
    if (!id) { setSample(undefined); return; }
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout>;
    async function read(light: string) {
      try {
        const data = await api<DraftSample>(`lights/${encodeURIComponent(light)}/weights`, "POST", {
          expectedRevision: revision, ...latest.current,
        }, controller.signal);
        if (!controller.signal.aborted) setSample(data ? { id: light, data } : undefined);
      } catch {
        if (!controller.signal.aborted) setSample(undefined);
      } finally {
        if (!controller.signal.aborted) timer = setTimeout(() => read(light), 65);
      }
    }
    void read(id);
    return () => { controller.abort(); clearTimeout(timer); };
  }, [id, revision]);
  return id && sample?.id === id && sample.data.revision === revision ? sample.data : undefined;
}

export function readCorrected(signal: AbortSignal, draw: (frame: HTMLImageElement) => void): Promise<boolean> {
  if (signal.aborted) return Promise.resolve(false);
  return new Promise((resolve, reject) => {
    const image = new Image();
    const finish = (loaded: boolean) => {
      signal.removeEventListener("abort", cancel);
      image.onload = null;
      image.onerror = null;
      if (loaded && !signal.aborted) {
        try {
          draw(image);
          resolve(true);
        } catch (error) {
          reject(error);
        }
      } else {
        resolve(false);
      }
    };
    const cancel = () => {
      finish(false);
      image.removeAttribute("src");
    };
    signal.addEventListener("abort", cancel, { once: true });
    image.onload = () => finish(true);
    image.onerror = () => finish(false);
    image.src = `/api/preview/corrected.jpg?frame=${performance.now()}`;
  });
}
