# Runtime architecture

One Rust 2024 Cargo package hosts the engine and embedded web application. Axum serves HTTP and WebSocket on Tokio. Serde handles JSON, tracing records structured events and rust-embed packages the Vite build. OpenCV bindings handle image processing. The browser owns Three.js rendering. A disconnected browser has no role in the engine clock.

The experimental [standby coordinator](MUSIC.md#power-and-signal-detection) separates requested power from active work so input monitoring can restart a parked engine.

## Ownership and data flow

```mermaid
flowchart LR
    Source --> Capture --> LatestFrame --> Vision --> SceneState
    SceneState --> Lighting --> LightOutput --> VirtualState
    LightOutput --> Providers --> Hue
    Providers --> Yeelight
    Providers --> WLED
    Config --> Capture
    Config --> Vision
    Config --> Lighting
    SceneState --> WS
    VirtualState --> WS
    PreviewTaps --> MJPEG
    Capture -.-> PreviewTaps
    Vision -.-> PreviewTaps
    WS --> Browser
    MJPEG --> Browser
    Browser --> REST --> Config
```

| Module under src/ | Responsibility |
| --- | --- |
| main.rs, app.rs | CLI, tracing, lifecycle, worker supervision and shutdown |
| config/ | Typed defaults, validation, revisioning and durable writes |
| capture/ | VideoSource adapters for camera, file and synthetic frames |
| vision/ | Perspective, correction, black bars, spatial map, palette, flashes |
| color.rs | Shared RGB transfer functions, luminance, Oklab and display gamut mapping |
| lighting/ | Sampling maps, color selection and time-dependent engine |
| output/ | Optional device providers consuming the latest lighting state |
| web/ | REST, WebSocket, preview subscriptions, auth and embedded assets |

Keep blocking camera reads and CPU work off Tokio request workers. Use a dedicated capture owner and a vision worker. Pass immutable owned snapshots through bounded latest-value slots. Retain buffers until the final reader releases them. Reuse scratch matrices within each worker. Never expose a mutable camera buffer across threads.

1. Capture stamps a received frame with monotonic time, source generation and sequence number. Replace any unread frame, counting overwrites.
2. Vision reads the newest frame and one consistent settings snapshot. Publish a complete [scene](VISION.md), including source timing and analysis duration.
3. [Lighting](LIGHTING.md) ticks at 60 Hz with elapsed time, consuming the newest scene. Skip missed ticks. Publish a complete set of light states even without clients.
4. Each WebSocket client samples latest state at up to 60 Hz. Slow clients skip intervening snapshots. Report metrics at 2 Hz. Encode each requested preview at most once per frame per variant, at up to 15 FPS. Stop encoding when the final subscriber leaves.
5. On source replacement, invalidate prior generations, stop the old producer, discard stale snapshots and reset temporal history. On shutdown cancel reconnects, release capture devices, flush pending settings and join workers.

## Proposed local API

| Endpoint | Contract |
| --- | --- |
| GET /api/config | Current effective settings and revision, excluding secrets |
| PATCH /api/config | Validated partial update with expected revision, return effective result |
| PUT /api/lighting/preview | Apply validated temporary lighting settings on the current revision for one gesture owner. Returns 204, 409 for a stale revision or a competing owner, or 422 for invalid values |
| DELETE /api/lighting/preview | Release the preview owned by the supplied gesture ID |
| POST /api/calibration/airplay | Start or reuse a dedicated private IPv4 listener serving only the anonymous calibration MP4. Return its URL to the player |
| GET /calibration.mp4 | Public synthetic H.264 asset with byte range support for AirPlay receivers |
| GET /api/calibration/stage | Authenticated server-sent events with the active video offset in seconds. Playing clients subscribe |
| GET /api/calibration/target.mjpeg | Shared generated TV patterns, independent of captured previews |
| POST /api/calibration/run | Accept expectedRevision, compare camera modes and commit a successful calibration. Return settings, captureSize, sampleFps and motionFrames |
| GET /api/sources | Available local inputs, modes and supported camera controls |
| PUT /api/running | Idempotent desired running state |
| GET /api/status | Actual state, desired state, active mode, errors and latest metrics |
| GET /api/events | WebSocket upgrade, initial snapshot then versioned state and metrics |
| GET /api/preview/corrected.jpg | One corrected JPEG for the 3D TV texture, or HTTP 204 while no current frame is available |
| GET /api/scene | Latest immutable analyzed scene, or HTTP 204 without a current revision and source generation |
| GET /api/lights | Latest virtual RGB states with brightness, flash level and source identifiers |
| POST /api/lights/{id}/identify | Temporarily blink one output while processing is running. The latest request wins and settings stay unchanged |
| GET /api/lights/{id}/weights | Effective per-cell weights and active screen bounds for one light, or HTTP 204 if unavailable |
| POST /api/lights/{id}/weights | Preview sampling at a draft TV-relative position for the supplied `expectedRevision`. Returns weights and the unsmoothed target without saving the draft |
| GET /api/preview/{stage} | MJPEG for raw, rectified or corrected image |
| POST /api/session | Authenticate a LAN browser before loading protected data |

Use source IDs from the local catalog. A proposed file workflow lists clips from an explicitly configured local directory. Reject paths outside it. Use normalized RGB triples in sRGB for swatches and a separate brightness fraction. Map and flash overlays use scene grid data. Include generation, frame ID, settings revision and relative timestamps so clients can identify mismatched previews. Avoid transmitting full video frames as JSON.

Reject invalid values with field errors and leave the last good revision running. Reject stale edits with HTTP 409 and let the client reload current values. On WebSocket reconnect fetch fresh status and config. Do not replay old commands.

## Configuration and access

Proposed JSON shape, with one active layout and one set of overrides

| Key | Contents |
| --- | --- |
| schemaVersion | Integer format version |
| server | Bind address, port and local credential reference |
| source | Kind, device ID and mode, file ID and loop flag, or pattern parameters |
| calibration | Source identity, aspect, normalized corners, inset, camera and color controls |
| analysis | Resolution, grid, rate limit and black-bar settings |
| room | Dimensions, TV pose and size, point lights with stable IDs, positions, mapping and overrides |
| lighting | Global color, brightness and response parameters |

CLI options --port, --config and --log-level override startup defaults for this run. Proposed default path is ~/Library/Application Support/Lumo/config.json on macOS. Validate finite numbers, dimensions, IDs, corner geometry, ranges and references. Apply live edits in memory, coalesce disk writes after gestures, write a temporary sibling and replace atomically. Show unsaved state if writing fails. Preserve malformed input under a unique backup name before saving defaults. Never overwrite an unknown newer schema.

Bind to 0.0.0.0 by default and accept only loopback, private and link-local peers. Require a session when a password hash is supplied. Store only a password hash outside editable settings. Protect REST, streams and WebSocket consistently. Check browser origin on mutations and upgrades. Use local assets. Password authentication alone does not encrypt HTTP traffic. Document the transport used before enabling LAN access.

### Foundation behavior

The Stage 1 API accepts `PATCH /api/config` with integer `expectedRevision` and an object `changes`. Objects merge recursively and arrays replace the previous value. Server settings and revision metadata are read-only through the API. A successful response contains the committed configuration. Invalid edits return HTTP 422 and revision conflicts return HTTP 409. The configured server port remains in the document when the CLI supplies a temporary listener port.

Stage 1 commits each Save settings action before publishing its new revision. Write failure returns an error and leaves the previous revision active. A sibling file lock covers the lifetime of the service and protects atomic replacement. Syntax errors trigger a backup and default recovery. Unsupported schemas and structurally invalid settings stop startup while preserving the original file.

Lighting previews use an in-memory slot read by the 60 Hz engine. Each request includes `expectedRevision`, the complete `lighting` settings and an `owner` made of four unsigned 32-bit integers. A preview expires two seconds after its most recent update and becomes invalid after a durable config edit. The lighting engine uses the existing scene, capture generation and published settings revision. The browser commits through the ordinary configuration PATCH request at the end of the gesture.

`PUT /api/running` accepts a Boolean `running`. The process starts with running requested. Actual status is `waitingForPipeline` or `off` until capture is implemented. WebSocket messages have `version: 1`, `type: "snapshot"` and a `status` object. The initial snapshot and later state changes use the same format.

Optional authentication reads `LUMO_PASSWORD_HASH`. A successful `POST /api/session` with a `password` field sets an HttpOnly, SameSite=Strict cookie. The cookie holds a process-scoped random credential. The configuration contains no credentials. Requests use HTTP on the configured IP address or localhost. See [setup](../README.md#lan-access).

## Failure behavior

| Trigger | Response and recovery |
| --- | --- |
| Manual off | Proposed behavior releases camera, stops analysis and fades to zero. Keep UI available. On starts fresh capture. |
| Valid dark frame | Continue analysis and honor the brightness floor. No standby timer. |
| Camera lost | Report unavailable, fade to zero even with a floor, retry with bounded backoff while requested on. Allow immediate source replacement. |
| Unsupported mode | Show actual modes and let the user select a supported one. |
| Bad frame | Drop it, count and rate-limit errors. Persistent capture loss follows the unavailable path. |
| File ends | Loop with temporal reset if selected. Otherwise report ended and fade. |
| Slow consumer | Replace stale data, count skips, avoid unbounded queues. |
| Browser disconnect | Release client resources only. Reconnect with backoff. |

Measure receipt-to-output latency on the first output using each distinct processed frame. Track repeated ticks, capture drops, skipped scenes and current frame age separately. See [Stage 7](ROADMAP.md#7-stabilization) for the measurement protocol.

### Device routing

The revisioned settings field `devices` holds stable device IDs, names, brightness multipliers, optional room light IDs and provider targets. Targets include screens, unique WLED and Yeelight private IPv4 addresses and unique Hue area and channel pairs. The providers consume saved settings independently of the lighting engine. Removing a room point clears its device assignments. Older settings without this field create screen devices with their original URLs. Legacy Hue bindings migrate into settings before the private sidecar is updated.

### Device screens

The authenticated control API provides the current screen URL prefix via GET /api/screens, or null while disconnected. A separate router follows the private IPv4 interface. It serves the static HDR encoder at GET /hdr.mjs and the display page at GET /screen/{id}. GET /screen/{id}/color sends CSS hex colors over server-sent events. The screen provider samples the latest lighting state at a target of 60 Hz and applies the same brightness curve as Virtual lights. Each connection waits for a changed RGB value. Off and missing points yield black. Browsers automatically reconnect after a stream interruption. The optional HDR PNG renderer linearizes the same 8-bit sRGB stream, converts to BT.2020 and encodes PQ at the selected gain. It keeps one pending image decode and the latest color. This expands display luminance without recovering source HDR detail.

### Hardware output

The [WLED adapter](../README.md#wled-addressable-rgb-strips-and-matrices) consumes the latest RGB pixels on a dedicated worker. It translates physical indices into the engine’s row wiring order, applies device and pixel brightness, then sends DDP RGB24 chunks of up to 480 pixels with byte offsets and PUSH on the last chunk. Discovery and HTTP probes run separately from streaming. A bounded command queue controls temporary tests. The adapter keeps the last scene frame separate from the test buffer for Hold.


POST /api/yeelight/discover lists RGB lamps advertising Music Mode, scene and power control at their own private IPv4 address on TCP 55443. GET /api/yeelight returns active connection states. Each assigned lamp gets an independent async task and a watch channel. Lumo sends set_music with a temporary listener on the local interface used to reach the lamp. Only the matching peer IP is accepted. A dropped connection triggers a retry after five seconds. Closing the reverse socket releases Music Mode.

Each configured provider runs on its own blocking worker. It reads the latest shared lighting snapshot at its own rate and releases the watch lock before network operations. Intermediate states are discarded. Processing Off releases the session. A black scene remains an active stream. Closing the lighting publisher ends the workers and the service waits for cleanup. The Hue setup endpoint keeps credentials on the server. A private sidecar file restores credentials and the selected area at startup. A watch channel publishes saved changes to the worker. Explicit --outputs configuration takes precedence for Hue. See [Hue setup](../README.md#philips-hue-entertainment).

## Smart home controls

Give each local integration a clone of the `smart_home::Controls` handle returned by
`web::router` at startup. The adapter owns discovery, authentication, protocol
units and reconnects. It calls `apply` for inbound commands and reports the latest
`subscribe` value on connection and after changes. Never echo reports as commands.
Slow consumers may skip intermediate values. No adapter starts by default.

Processing represents requested power, including during signal loss. Power is
session-only. Brightness, dynamics and immersion use inclusive 0–1 values and
share the web configuration writer. Each command merges one field into the
latest saved revision. Changing a level leaves power and the flashes setting
alone. Subscribers receive committed values only. Live previews, camera data,
device credentials and per-light output stay outside this interface.

### Matter adapter

The optional rs-matter node runs on a dedicated thread using the Tokio runtime
handle. Bonjour advertises it on macOS and the built-in responder handles other
targets. The adapter exposes one required and two optional Dimmable Light endpoints with stable IDs. Their
On/Off and Level Control handlers read the shared state and await successful
commands before acknowledging changes. A watch receiver invalidates affected
clusters for Matter subscribers. A supervisor serializes management requests and restarts only the adapter
when options change. Each window uses new pairing data. The session-protected
Matter API returns the code only to the opening POST and disables caching.
The local pairing page is removed when the window closes or the adapter exits
normally. Saved fabrics and the device serial live next to the configuration.
See [setup and limitations](../README.md#matter-over-ip-experimental).
