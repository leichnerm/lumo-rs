import { Canvas, useFrame, useThree } from "@react-three/fiber";
import { useEffect, useLayoutEffect, useMemo, useRef } from "react";
import {
  AdditiveBlending, CanvasTexture, Color, DoubleSide, Group, InstancedMesh, Matrix4, NearestFilter, NoToneMapping,
  OrthographicCamera, PerspectiveCamera, SRGBColorSpace, Vector3,
} from "three";
import { OrbitControls } from "three/addons/controls/OrbitControls.js";
import { TransformControls } from "three/addons/controls/TransformControls.js";
import type { Room, Strip, Vec3, VirtualOutput } from "./model";
import { add, ledOffset, stripAngles, screenSize, subtract } from "./room-geometry";
import { readCorrected, type WeightMap } from "./room-preview";

const TV_BODY_DEPTH = 0.035;
const TV_SCREEN_Z = TV_BODY_DEPTH / 2 + 0.004;

export type View = "Orbit" | "Top" | "Front" | "Side";

export type RoomViewProps = {
  room: Room;
  speakers?: import("./studio").Speaker[];
  wave?: {speed:number};
  view: View;
  background: number;
  playing: boolean;
  generation: number;
  onIdentify: (id: string) => void;
  onScreenReady: (ready: boolean) => void;
  output?: VirtualOutput;
  weights?: WeightMap;
} & RoomInteraction;

export type RoomInteraction = { editing: false } | {
  editing: true;
  selected: string[];
  onSelect: (id: string, extend: boolean) => void;
  onDragStart: (id: string) => boolean;
  rotate: boolean;
  onDrag: (id: string, position: Vec3, strip?: Strip) => void;
  onDragEnd: () => void;
  onDragCancel: () => void;
};

export function RoomView(props: RoomViewProps) {
  const firstTap = useRef<{ id: string; time: number } | null>(null);
  return <Canvas dpr={[1, 1.6]} camera={{ position: [6, 4, 8] }} flat
    gl={{ toneMapping: NoToneMapping }}
    fallback={<p className="room-fallback">WebGL is unavailable.</p>}
    onPointerMissed={(event) => {
      firstTap.current = null;
      if (props.editing && !event.shiftKey && !event.metaKey && !event.ctrlKey) props.onSelect("", false);
    }}>
    <Scene {...props} onTap={(id, time, extend) => {
      const first = firstTap.current;
      if (!extend && first?.id === id && time - first.time <= 400) {
        firstTap.current = null;
        props.onIdentify(id);
        return;
      }
      firstTap.current = extend ? null : { id, time };
      if (props.editing) props.onSelect(id, extend);
    }} />
  </Canvas>;
}

function Scene(props: RoomViewProps & { onTap: (id: string, time: number, extend: boolean) => void }) {
  const { room, background } = props;
  const [w, h, d] = room.size;
  const [tw, th] = screenSize(room.tv.diagonalInches);
  const orbit = useRef<OrbitControls | null>(null);
  const anchor = useMemo(() => new Group(), []);
  const primary = room.lights.find((light) => props.editing && light.id === props.selected[0]);
  const speaker = props.editing && props.selected[0]?.startsWith("@") ? props.speakers?.[Number(props.selected[0].slice(1))] : undefined;
  const position = speaker ? speaker.position : primary ? add(primary.position, room.tv.center) : undefined;
  const glow = useMemo(() => {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 64;
    const context = canvas.getContext("2d")!;
    const gradient = context.createRadialGradient(32, 32, 0, 32, 32, 32);
    gradient.addColorStop(0, "rgba(255,255,255,0.65)");
    gradient.addColorStop(0.35, "rgba(255,255,255,0.18)");
    gradient.addColorStop(1, "rgba(255,255,255,0)");
    context.fillStyle = gradient;
    context.fillRect(0, 0, 64, 64);
    return new CanvasTexture(canvas);
  }, []);
  useEffect(() => () => glow.dispose(), [glow]);

  const stripCount = room.lights.slice(0, 16).filter(light => light.strip).length;
  const perStrip = Math.min(5, 1 + Math.floor(Math.max(0, 16 - room.lights.length) / Math.max(stripCount, 1)));
  return <>
    <color attach="background" args={[new Color().setScalar(0.015 + background * 0.045)]} />
    <Camera view={props.view} dimensions={room.size} controls={orbit} />
    <ambientLight intensity={0.14 + background * 0.85} />
    <hemisphereLight args={["#d7e4ff", "#554b41", 0.33 + background * 0.4]} />
    <directionalLight position={[w * 0.72, h * 2, d * 1.5]} intensity={0.45 * background + 0.15} />
    <Surface size={[w, d]} position={[w / 2, 0, d / 2]} rotation={[-Math.PI / 2, 0, 0]} color="#40454d" />
    <Surface size={[w, d]} position={[w / 2, h, d / 2]} rotation={[Math.PI / 2, 0, 0]} color="#45505d" />
    <Surface size={[w, h]} position={[w / 2, h / 2, 0]} rotation={[0, 0, 0]} color="#38434f" />
    <Surface size={[w, h]} position={[w / 2, h / 2, d]} rotation={[0, Math.PI, 0]} color="#38434f" />
    <Surface size={[d, h]} position={[0, h / 2, d / 2]} rotation={[0, Math.PI / 2, 0]} color="#343e4a" />
    <Surface size={[d, h]} position={[w, h / 2, d / 2]} rotation={[0, -Math.PI / 2, 0]} color="#343e4a" />
    {props.editing && <gridHelper position={[w / 2, 0.003, d / 2]} scale={[w, 1, d]} args={[1, 10, "#667682", "#444e59"]} />}
    <group position={room.tv.center}>
      <mesh>
        <boxGeometry args={[tw + 0.045, th + 0.045, TV_BODY_DEPTH]} />
        <meshStandardMaterial color="#12151a" roughness={0.85} />
      </mesh>
      <Screen key={props.generation} size={[tw, th]} playing={props.playing} weights={props.weights} onReady={props.onScreenReady} />
    </group>
    {props.speakers?.map((item,i) => <group key={i} position={item.position}>
      <group onClick={event => {
        if (!props.editing || !props.wave || event.delta>5) return;
        event.stopPropagation();
        props.onSelect("@"+i,false);
      }}>
        <mesh><boxGeometry args={[0.24,0.46,0.21]} /><meshStandardMaterial color={speaker===item?"#429d89":"#252d39"} /></mesh>
        {[-0.075,0.118].map((y,j)=><group position={[0,y,0.107]} key={y}>
          <mesh><circleGeometry args={[j?0.048:0.091,32]}/><meshBasicMaterial color="#11161b" /></mesh>
          <mesh><ringGeometry args={j?[0.038,0.042,32]:[0.077,0.084,32]}/><meshBasicMaterial color="#a8e6cb" /></mesh>
        </group>)}
      </group>
      {props.wave && props.wave.speed>0 && props.output?.music?.beats.slice(0,5).map((age,k)=>{
        const radius=age*3*props.wave!.speed;
        return radius>0 && radius<Math.hypot(w,h,d) && <mesh key={k} rotation={props.view==="Front"?[0,0,0]:props.view==="Side"?[0,Math.PI/2,0]:[-Math.PI/2,0,0]} raycast={()=>{}}>
          <ringGeometry args={[radius,radius+0.035,96]}/><meshBasicMaterial color="#86ffe0" transparent opacity={0.45/(1+radius*0.35)} depthWrite={false} side={DoubleSide}/>
        </mesh>;
      })}
    </group>)}
    {room.lights.map((light, index) => {
      const current = props.output?.lights.find((state) => state.id === light.id);
      const brightness = current?.brightness ?? 0;
      const color = current ? new Color().setRGB(...current.rgb, SRGBColorSpace) : new Color("#e7ebf3");
      const selected = props.editing && props.selected.includes(light.id);
      if (light.strip) return <group key={light.id} position={add(light.position, room.tv.center)}
        onClick={event => {
          event.stopPropagation();
          if (event.button === 0 && event.delta <= 5) props.onTap(light.id, event.timeStamp, event.shiftKey || event.metaKey || event.ctrlKey);
        }}>
        <LedStrip strip={light.strip} state={current} selected={selected} samples={index < 16 ? Math.min(perStrip, light.strip.count) : 0} />
      </group>;
      return <group key={light.id} position={add(light.position, room.tv.center)}>
        {index < 16 && <pointLight color={color} intensity={brightness * 9} distance={0} decay={2} />}
        {brightness > 0.005 && <sprite scale={[0.65, 0.65, 1]}>
          <spriteMaterial map={glow} color={color} opacity={Math.min(1, brightness * 2)} transparent
            depthWrite={false} blending={AdditiveBlending} />
        </sprite>}
        <mesh onClick={event => {
          event.stopPropagation();
          if (event.button !== 0 || event.delta > 5) return;
          props.onTap(light.id, event.timeStamp, event.shiftKey || event.metaKey || event.ctrlKey);
        }}>
          <sphereGeometry args={[selected ? 0.092 : 0.067, 18, 12]} />
          <meshBasicMaterial color={color.clone().multiplyScalar(0.22 + 0.78 * brightness)} />
        </mesh>
        {selected && <mesh>
          <sphereGeometry args={[0.103, 14, 10]} />
          <meshBasicMaterial color="#b7e9cc" wireframe transparent opacity={0.75} />
        </mesh>}
      </group>;
    })}
    {props.editing && (primary || speaker) && position && <>
      <primitive object={anchor} />
      <Gizmo rotation={props.rotate ? primary?.strip : undefined} anchor={anchor} orbit={orbit} position={position} id={props.selected[0]} center={speaker ? [0,0,0] : room.tv.center}
        onDragStart={props.onDragStart} onDrag={props.onDrag} onDragEnd={props.onDragEnd} onDragCancel={props.onDragCancel} />
    </>}
  </>;
}

function Surface({ size, position, rotation, color }: {
  size: [number, number]; position: Vec3; rotation: Vec3; color: string;
}) {
  return <mesh position={position} rotation={rotation}>
    <planeGeometry args={size} />
    <meshStandardMaterial color={color} roughness={0.9} />
  </mesh>;
}

function Camera({ view, dimensions, controls }: {
  view: View; dimensions: Vec3; controls: React.RefObject<OrbitControls | null>;
}) {
  const [w, h, d] = dimensions;
  const { gl, size, set, get } = useThree();
  const camera = useMemo(() => view === "Orbit" ? new PerspectiveCamera(38) : new OrthographicCamera(), [view]);
  useEffect(() => {
    const previous = get().camera;
    set({ camera });
    const span = Math.hypot(w, h, d);
    const target = new Vector3(w / 2, h / 2, d / 2);
    camera.up.set(0, 1, 0);
    if (view === "Orbit") camera.position.set(w / 2 + span * 0.68, h / 2 + span * 0.44, d / 2 + span * 1.17);
    if (view === "Front") camera.position.set(w / 2, h / 2, d / 2 + span);
    if (view === "Side") camera.position.set(w / 2 + span, h / 2, d / 2);
    if (view === "Top") {
      camera.position.set(w / 2, h / 2 + span, d / 2);
      camera.up.set(0, 0, -1);
    }
    camera.near = Math.max(0.001, span / 10000);
    camera.far = span * 20;
    camera.lookAt(target);
    const controller = new OrbitControls(camera, gl.domElement);
    controller.target.copy(target);
    controller.enableRotate = view === "Orbit";
    controller.enableDamping = true;
    controller.minDistance = span * 0.16;
    controller.maxDistance = span * 4;
    controller.update();
    controls.current = controller;
    return () => {
      controller.dispose();
      if (controls.current === controller) controls.current = null;
      set({ camera: previous });
    };
  }, [camera, controls, d, get, gl, h, set, view, w]);
  useEffect(() => {
    const aspect = size.width / Math.max(1, size.height) || 1;
    if (camera instanceof PerspectiveCamera) {
      camera.aspect = aspect;
      camera.fov = Math.max(38, 2 * Math.atan(Math.tan(Math.PI * 19 / 180) / aspect) * 180 / Math.PI);
    } else {
      const [width, height] = view === "Top" ? [w, d] : view === "Side" ? [d, h] : [w, h];
      const half = 0.65 * Math.max(height, width / aspect);
      camera.left = -half * aspect;
      camera.right = half * aspect;
      camera.top = half;
      camera.bottom = -half;
    }
    camera.updateProjectionMatrix();
  }, [camera, d, h, size.height, size.width, view, w]);
  useFrame(() => { controls.current?.update(); });
  return null;
}

function Gizmo({ rotation, anchor, orbit, position, id, center, onDragStart, onDrag, onDragEnd, onDragCancel }: {
  rotation?: Strip; anchor: Group; orbit: React.RefObject<OrbitControls | null>; position: Vec3; id: string; center: Vec3;
  onDragStart: Extract<RoomViewProps, { editing: true }>["onDragStart"]; onDrag: Extract<RoomViewProps, { editing: true }>["onDrag"]; onDragEnd: Extract<RoomViewProps, { editing: true }>["onDragEnd"]; onDragCancel: Extract<RoomViewProps, { editing: true }>["onDragCancel"];
}) {
  const { camera, gl, scene } = useThree();
  const dragging = useRef(false);
  const rotate = !!rotation;
  const callbacks = useRef({ rotation, onDragStart, onDrag, onDragEnd, onDragCancel, center });
  callbacks.current = { rotation, onDragStart, onDrag, onDragEnd, onDragCancel, center };
  useEffect(() => {
    if (dragging.current) return;
    anchor.position.set(...position);
    anchor.rotation.set((rotation?.panels?.tilt ?? rotation?.matrix?.tilt ?? 0) * Math.PI / 180, -(rotation?.yaw ?? 0) * Math.PI / 180, (rotation?.pitch ?? 0) * Math.PI / 180, "YXZ");
  }, [anchor, position, rotation]);
  useEffect(() => {
    const controls = new TransformControls(camera, gl.domElement);
    controls.setMode(rotate ? "rotate" : "translate");
    if (rotate) controls.setRotationSnap(Math.PI / 180);
    controls.setSize(0.8);
    controls.attach(anchor);
    const helper = controls.getHelper();
    scene.add(helper);
    const start = () => {
      dragging.current = callbacks.current.onDragStart(id);
      if (orbit.current) orbit.current.enabled = false;
    };
    const change = () => {
      if (!dragging.current) return;
      const source = callbacks.current.rotation;
      let strip: Strip | undefined;
      if (source?.matrix || source?.panels) {
        const degrees = (angle: number) => Math.round(angle * 1800 / Math.PI) / 10;
        const { x, y, z } = anchor.rotation;
        strip = { ...source, yaw: degrees(-y), pitch: degrees(z), ...(source.panels ? { panels: { ...source.panels, tilt: degrees(x) } }
            : { matrix: { ...source.matrix!, tilt: degrees(x) } }) };
      } else if (source) {
        const direction = new Vector3(1, 0, 0).applyQuaternion(anchor.quaternion).toArray();
        strip = { ...source, ...stripAngles(direction, source.yaw) };
      }
      callbacks.current.onDrag(id, subtract(anchor.position.toArray(), callbacks.current.center), strip);
    };
    const end = () => {
      const wasDragging = dragging.current;
      dragging.current = false;
      if (orbit.current) orbit.current.enabled = true;
      if (wasDragging) callbacks.current.onDragEnd();
    };
    controls.addEventListener("mouseDown", start);
    controls.addEventListener("objectChange", change);
    controls.addEventListener("mouseUp", end);
    const cancel = () => {
      if (!dragging.current) return;
      dragging.current = false;
      controls.reset();
      controls.pointerUp(null);
      if (orbit.current) orbit.current.enabled = true;
      callbacks.current.onDragCancel();
    };
    gl.domElement.addEventListener("pointercancel", cancel);
    return () => {
      gl.domElement.removeEventListener("pointercancel", cancel);
      dragging.current = false;
      if (orbit.current) orbit.current.enabled = true;
      controls.detach();
      scene.remove(helper);
      controls.dispose();
    };
  }, [anchor, camera, gl, id, orbit, rotate, scene]);
  return null;
}

function Screen({ size, playing, weights, onReady }: {
  size: [number, number]; playing: boolean; weights?: WeightMap; onReady: (ready: boolean) => void;
}) {
  const [width, height] = size;
  const screen = useMemo(() => {
    const canvas = document.createElement("canvas");
    canvas.width = 640;
    canvas.height = 360;
    const texture = new CanvasTexture(canvas);
    texture.colorSpace = SRGBColorSpace;
    return texture;
  }, []);
  const overlay = useMemo(() => {
    const texture = new CanvasTexture(document.createElement("canvas"));
    texture.magFilter = NearestFilter;
    return texture;
  }, []);
  useEffect(() => () => { screen.dispose(); overlay.dispose(); }, [screen, overlay]);
  useEffect(() => {
    const { image: canvas } = screen;
    const ctx = canvas.getContext("2d") as CanvasRenderingContext2D;
    const controller = new AbortController();
    const clear = () => {
      ctx.fillStyle = "#141a23";
      ctx.fillRect(0, 0, canvas.width, canvas.height);
      screen.needsUpdate = true;
    };
    clear();
    onReady(false);
    let lastFrame = 0;
    async function stream() {
      while (!controller.signal.aborted) {
        try {
          const drawn = await readCorrected(controller.signal, (frame) => {
            ctx.drawImage(frame, 0, 0, canvas.width, canvas.height);
            screen.needsUpdate = true;
          });
          if (drawn) {
            lastFrame = performance.now();
            onReady(true);
          }
        } catch {
          // A transient request or decode failure can recover on the next poll.
        }
        if (controller.signal.aborted) return;
        if (lastFrame && performance.now() - lastFrame > 1500) {
          clear();
          onReady(false);
          lastFrame = 0;
        }
        await new Promise((resolve) => setTimeout(resolve, lastFrame ? 85 : 200));
      }
    }
    if (playing) void stream();
    return () => controller.abort();
  }, [onReady, playing, screen]);
  useEffect(() => {
    if (!weights) return;
    const canvas = overlay.image as HTMLCanvasElement;
    canvas.width = 640;
    canvas.height = 360;
    const ctx = canvas.getContext("2d")!;
    const [cols, rows] = weights.grid;
    const [rw, rh] = weights.rectifiedSize;
    const { x, y, width, height } = weights.active;
    const maximum = Math.max(...weights.weights);
    weights.weights.forEach((value, i) => {
      const col = i % cols;
      const row = Math.floor(i / cols);
      const x0 = (x + Math.floor(col * width / cols)) * canvas.width / rw;
      const x1 = (x + Math.floor((col + 1) * width / cols)) * canvas.width / rw;
      const y0 = (y + Math.floor(row * height / rows)) * canvas.height / rh;
      const y1 = (y + Math.floor((row + 1) * height / rows)) * canvas.height / rh;
      ctx.fillStyle = `rgba(99, 245, 186, ${0.74 * Math.sqrt(value / maximum)})`;
      ctx.fillRect(x0, y0, x1 - x0, y1 - y0);
    });
    overlay.needsUpdate = true;
  }, [overlay, weights]);
  return <>
    <mesh position={[0, 0, TV_SCREEN_Z]}>
      <planeGeometry args={[width, height]} />
      {/* Keep the video in front of the casing at distant and oblique views. */}
      <meshBasicMaterial map={screen} polygonOffset polygonOffsetFactor={-1} polygonOffsetUnits={-2} />
    </mesh>
    {weights && <mesh position={[0, 0, TV_SCREEN_Z + 0.003]} renderOrder={1}>
      <planeGeometry args={[width, height]} />
      <meshBasicMaterial map={overlay} transparent depthWrite={false} polygonOffset polygonOffsetFactor={-2} polygonOffsetUnits={-4} />
    </mesh>}
  </>;
}

// Face the camera at every orbit angle while keeping each LED at its world position.
const ledVertex = `
  varying vec2 offset;
  varying vec3 ledColor;
  void main() {
    offset = uv - 0.5;
    ledColor = instanceColor;
    vec4 center = modelViewMatrix * instanceMatrix * vec4(0., 0., 0., 1.);
    center.xy += position.xy;
    gl_Position = projectionMatrix * center;
  }
`;

const ledFragment = `
  varying vec2 offset;
  varying vec3 ledColor;
  void main() {
    // A compact square core and a diffuse fringe, both tinted by this pixel.
    float edge = max(abs(offset.x), abs(offset.y));
    float aa = clamp(0.5 * fwidth(edge), 0.001, 0.12);
    float core = 1.0 - smoothstep(0.17 - aa, 0.17 + aa, edge);
    float glow = (1.0 - smoothstep(0.0, 0.5, length(offset))) * 0.48;
    gl_FragColor = vec4(ledColor, max(core, glow));
    #include <colorspace_fragment>
  }
`;

function previewColor(color: Color, pixel?: { rgb: Vec3; brightness: number }) {
  if (pixel) {
    color.setRGB(...pixel.rgb, SRGBColorSpace);
    // Lift dim previews without clipping individual channels or lighting black LEDs.
    const peak = Math.max(color.r, color.g, color.b);
    const intensity = peak * pixel.brightness;
    if (peak > 0) color.multiplyScalar((1.02 * intensity / (intensity + 0.02)) / peak);
  } else color.setScalar(0.16);
  return color;
}

function LedStrip({ strip, state, selected, samples }: {
  strip: Strip; state?: VirtualOutput["lights"][number]; selected: boolean; samples: number;
}) {
  const mesh = useRef<InstancedMesh>(null);
  const { count, spacingMm, pitch, yaw } = strip;
  const span = ((strip.matrix?.columns ?? count) - 1) * spacingMm / 1000;
  const height = ((strip.matrix?.rows ?? 1) - 1) * spacingMm / 1000;
  const hitRadius = Math.max(0.009, Math.min(0.025, spacingMm * 0.00046));
  const pixelSize = Math.min(0.075, spacingMm * 0.00125);
  useLayoutEffect(() => {
    const leds = mesh.current;
    if (!leds) return;
    const matrix = new Matrix4();
    for (let i = 0; i < count; i++) {
      leds.setMatrixAt(i, matrix.makeTranslation(...ledOffset(strip, i)));
    }
    leds.instanceMatrix.needsUpdate = true;
    leds.computeBoundingSphere();
  }, [strip, count]);
  useLayoutEffect(() => {
    const leds = mesh.current;
    if (!leds) return;
    const color = new Color();
    for (let i = 0; i < count; i++) {
      const pixel = state?.pixels?.[i] ?? state;
      previewColor(color, pixel);
      leds.setColorAt(i, color);
    }
    if (leds.instanceColor) leds.instanceColor.needsUpdate = true;
  }, [state, count, strip.panels]);
  return <>
    {strip.panels ? <group rotation={[strip.panels.tilt * Math.PI / 180, -yaw * Math.PI / 180, pitch * Math.PI / 180, "YXZ"]}>
      {strip.panels.tiles.map((tile, i) => {
        const unit = spacingMm / 1000;
        const radius = unit * 0.5 / Math.sin(Math.PI / tile.sides);
        const angle = tile.angle - Math.PI / tile.sides;
        const color = previewColor(new Color(), state?.pixels?.[i] ?? state);
        return <group key={i} position={[tile.x * unit, tile.y * unit, 0]}>
          <mesh>
            <ringGeometry args={[radius * 0.94, radius * 0.995, tile.sides, 1, angle]} />
            <meshBasicMaterial side={DoubleSide} color={selected ? "#b7e9cc" : "#50565e"} />
          </mesh>
          <mesh>
            <circleGeometry args={[radius * 0.94, tile.sides, angle]} />
            <meshBasicMaterial side={DoubleSide} color={color} />
          </mesh>
        </group>;
      })}
    </group> : <>
      <mesh visible={false} rotation={[(strip.matrix?.tilt ?? 0) * Math.PI / 180, -yaw * Math.PI / 180, pitch * Math.PI / 180, "YXZ"]}>
        {/* Keep the gaps clickable without drawing a backing panel. */}
        <boxGeometry args={[span + hitRadius * 2, height + hitRadius * 1.3, hitRadius * 1.3]} />
      </mesh>
      <instancedMesh ref={mesh} args={[undefined, undefined, count]}>
        <planeGeometry args={[pixelSize, pixelSize]} />
        <shaderMaterial vertexShader={ledVertex} fragmentShader={ledFragment} transparent depthWrite={false} />
      </instancedMesh>
      {selected && <mesh position={ledOffset(strip, 0)}>
        <sphereGeometry args={[pixelSize * 0.32, 12, 8]} />
        <meshBasicMaterial color="#b7e9cc" wireframe transparent opacity={0.45} />
      </mesh>}
    </>}
    {Array.from({ length: samples }, (_, k) => {
      const index = Math.floor((k + 0.5) * count / samples);
      const pixel = state?.pixels?.[index] ?? state;
      return <pointLight key={k} position={ledOffset(strip, index)}
        color={pixel ? new Color().setRGB(...pixel.rgb, SRGBColorSpace) : "#ffffff"}
        intensity={(pixel?.brightness ?? 0) * 4 / samples} decay={2} />;
    })}
  </>;
}
