# Delivery roadmap

**Current state** — Stages 1, 3, 4 and 5 passed automated checks. Stage 2 synthetic and local video capture pass the release smoke test. Physical Brio validation and manual camera controls remain open. Workspace, live lighting adjustments and shared controls passed browser checks on synthetic input. Camera and Inspector passed desktop and mobile viewport checks on synthetic input. Each stage ends with a reviewable result. Check items only after verification and link evidence in the delivery log. A simulated input cannot close a physical camera check.

| Stage | Requires | Review artifact |
| --- | --- | --- |
| 1 Foundation | Existing package | Local server with saved settings |
| 2 Capture | 1 | Three playable sources and preview |
| 3 Vision | 2 | Calibrated scene snapshots and fixtures |
| 4 Lighting | 3 | Timed virtual RGB output |
| 5 Room | 4 | Interactive room driven by backend output |
| 6 Integration | 1–5 | Complete desktop flows and mobile Live |
| 7 Stabilization | 6 | Test, performance and release evidence |

## 1 Foundation

Follow [runtime architecture](ARCHITECTURE.md). Establish the smallest runnable service before adding image processing.

- [x] Define the lumo binary, CLI precedence, tracing and clean shutdown.
- [x] Create typed versioned settings with one demo room, TV, four point lights and Cinematic defaults.
- [x] Implement validation, revision conflicts, atomic persistence and recovery from malformed files.
- [x] Start Axum on loopback. Add status, config, running state and WebSocket snapshots.
- [x] Add password-protected LAN opt-in. Test unauthorized REST, WebSocket and preview access as routes land.
- [x] Scaffold React, Vite and shared navigation. Embed production assets and document build order and commands.

**Exit check** — start the built binary without Node.js, edit a setting, restart and verify persistence. Exercise invalid settings, stale revisions and an occupied port. Confirm private LAN access by default and authenticated access when configured.

Passed with [the release smoke test](../scripts/foundation-smoke.mjs). The smoke test exercised the served assets, HTTP and WebSocket. Full browser journeys remain part of Stage 6.

## 2 Capture

- [x] Receive full-frame LUM1 NV12 with optional XOR repair and interpolation. See [setup](../README.md#tizen-ambilight-via-lumo-udp) and the delivery log.
- [ ] Verify colors and resolution on the physical TV. Compare plain UDP, UDP + FEC and HyperHDR NV12 on the same HDR clip for received FPS, stalls, CPU and drops before tuning the deadline.

- [x] Receive Tizen Ambilight RGB and NV12 over HyperHDR FlatBuffers and follow per-frame format and dimensions. See [setup](../README.md#tizen-ambilight-via-hyperhdr) and the delivery log.
- [ ] Verify format and resolution changes on Tizen 1.4.19, real frame cadence, standby, wake and lighting response on a Samsung TV.

Use the [source contract](VISION.md#capture-and-calibration). Resolve camera access risks before building dependent controls.

- [ ] Record tested macOS, Rust, OpenCV, binding and build tool versions. Verify a native capture read and camera permission handling.
- [x] Implement owned timed frames, generation changes, a latest-frame slot and overwrite counters.
- [x] Implement all eight deterministic sources from the [fixture table](VISION.md#reproducible-inputs).
- [x] Implement local video pacing, looping, end-of-file behavior and invalid-file errors.
- [ ] Enumerate camera devices, modes and controls. Read back negotiated settings and expose supported manual locks.
- [x] Stream raw MJPEG on demand. Share encoding across clients and stop it without subscribers.
- [ ] Handle manual off, source replacement, device loss and bounded reconnect.

**Verified on macOS** — OpenCV 5.1.0 through a C ABI compiled with Apple Clang 21.0.0, Rust 1.99.0, macOS 27.0.1 arm64. MP4 decoding, MJPEG JPEG markers, looping, EOF, invalid paths, manual off and switching away from an absent camera during reconnect passed the [capture smoke test](../scripts/foundation-smoke.mjs). AVFoundation device and mode discovery and permission handling compile. System Profiler and the capture API found no devices. Actual resolution, permissions with a device, device unplug, and supported manual locks remain open.

**Exit check** — switch among synthetic, file and Brio without restarting. Verify 720p30, 1080p60 and 4K30 requests against actual modes. Record any unavailable modes. Disconnect the camera during capture, select another source and verify the previous worker cannot resume over it.

## 3 Vision

Implement [vision processing](VISION.md) in independently testable steps.

- [x] Add normalized corner validation, cached homography, inset and direct downsampling.
- [x] Add neutral-by-default software correction and demand-driven rectified and corrected previews.
- [x] Apply [image settings](../README.md#image-settings) across sources, including HyperHDR TCP and Lumo UDP. See the delivery log.
- [x] Detect black bars with persistence and preserve full dark frames as valid input.
- [x] Produce the spatial map, summary values and stable palette with local affinity.
- [x] Produce change maps, global and local event IDs and cut flags. Reset history at discontinuities.
- [x] Publish immutable scene snapshots and per-stage timing data.
- [x] Offer fixed 480 × 270 and 640 × 360 analysis profiles with denser grids. Verify profile selection and a small moving highlight on synthetic input.

**Exit check** — run the fixture table with deterministic timestamps. Compare a skewed chart to known reference points. Verify RGB order, identity correction, stable crop and no flash on startup, source switch or sustained cut. Record tolerances alongside tests.

Passed on deterministic synthetic fixtures and through the release API with a local H.264 file. See [fixture tolerances](VISION.md#reproducible-inputs). The frontend type check and production build passed. Interactive browser review awaits a connected browser.

## 4 Lighting

Implement the [lighting model](LIGHTING.md) without a browser dependency.

- [x] Implement RGB transfer functions, Oklab conversion, gamut handling and reference tests.
- [x] Add room coordinates and cached normalized maps for Spatial, Edge, Ambient, Custom and Fixed.
- [x] Add Natural, Cinematic and Vibrant with brightness floor and individual overrides.
- [x] Implement elapsed-time smoothing, separate flash envelope and lost-input fade.
- [x] Run the engine at 60 Hz with virtual LightOutput and publish current states and effective heatmaps.
- [x] Add scene-driven texture to addressable strips, matrices and panel assemblies. Synthetic tests cover single-hue brightness, palette variation, pause, controls and activity response.
- [x] Add end-to-end synthetic frame to virtual light tests with a controllable clock.

**Exit check** — sample a blue/red split with mirrored lights and move one across the center. Verify near and distant behavior, equal elapsed-time response at different rates, no duplicate flash and no stale output after recovery. Compare 1, 4 and 16 lights.

Verified with deterministic fixture clocks and the release API smoke test. The tests compare the spatial response with 1, 4 and 16 virtual points, check repeated ticks at 30 and 60 Hz, distinguish global and local pulses, and verify fade and event reset during input loss and recovery. The Live swatches and advanced controls passed the production build. Interactive browser review and latency benchmarking remain pending.

Room now exposes independent Noise, Shimmer and Color waves levels for addressable devices.

Pending device check — review texture strength and motion on large physical arrays with real footage.

## 5 Room

Build the [room editor](UI.md#room) against real engine states.

- [x] Render room surfaces, TV texture, four default emitters, shadows or shading appropriate to the preview, soft bloom and adjustable background.
- [x] Add orbit and orthographic views, occluding wall handling and fullscreen preview.
- [x] Implement room dimensions, TV placement, XYZ gizmo, numeric entry and snapping.
- [x] Support naming, duplication, deletion, multi-selection and gesture-level undo/redo.
- [x] Bind strategies, individual controls, heatmaps and color readouts to backend data.
- [x] Persist one room and restore it with stable light identities.
- [x] Add [virtual straight LED strips](LIGHTING.md#virtual-led-strips) with per-LED, shared RGB and monochrome output. Rust tests cover split colors, reversal, aggregate maps, spacing limits and persistence. Frontend geometry tests cover rotation and group movement. Chromium on synthetic input verified creation, resizing, rotation, tint editing, duplication, undo and reload. Physical strip controllers remain outside this check.
- [x] Add [virtual addressable RGB matrices](LIGHTING.md#virtual-led-matrices) to Room. See the matrix delivery log for geometry, output and browser checks.
- [x] Add [virtual RGB panel assemblies](LIGHTING.md#virtual-rgb-panels) to Room. Rust tests verify independent colors, persistence, connectivity, overlap rejection and wall limits. Frontend tests cover all 16 shape pairings and rotated placement. Chrome with synthetic input saved and reloaded a mixed four-panel assembly tilted by 25°. Hardware integration is out of scope.
- [x] Keep pending LED count and spacing when placing a strip. Separate position submissions previously sent stale dimensions. The unified preview and placement helpers have regression coverage in [room geometry tests](../frontend/test/room-geometry.test.mjs). Chromium verified saving 40 LEDs at 30 mm with X = 0.2 m, rotating through 90° in Front view and then moving 0.5 m with a pending edit to 37 LEDs.
- [x] Identify a light from its 3D marker with three pulses. See the identification delivery log.
- [ ] Verify identification on a physical Hue channel and a phone touchscreen.

**Exit check** — move a point, observe the corresponding weight and color change, undo the move and reload. Check the same coordinates from top, side and front. Verify browser viewpoint does not affect output.

Verified on headless Chrome with the release binary and synthetic input. The browser check exercised the corrected video texture, four views, fullscreen, axis drag, live draft weights, one save per drag, numeric movement, undo/redo, custom mapping, duplication, multi-select, deletion and recovery after service restart. The main viewport shades surfaces with up to 16 point lights and shows markers for all configured lights. Background light, camera view and editor history are session-local.

## 6 Integration

Complete the [UI specification](UI.md) and [acceptance journeys](PRODUCT.md#acceptance-journeys).

- [x] Live shows working global and advanced controls, palette, actual FPS, status and frame analysis timing. Verify phone layout.
- [ ] Camera exposes sources, real controls, freeze, magnifier, keyboard adjustment and side-by-side previews.
- [x] Room and Lighting share one configuration. Apply edits during gestures and report persistence errors.
- [ ] Inspector displays all image stages, maps, palette, bars, timings and counters.
- [x] Test explicit on/off from every page, loss of connection, reconnect and multi-tab conflicts.
- [ ] Verify first launch without camera, full reset confirmation, per-field reset and offline assets.

**Exit check** — complete all six product journeys on a Mac. Close every browser tab, confirm the engine continues processing and reconnect to current state. Confirm idle previews consume no encoding work.

### Workspace update

The shared 3D toolbar can stop TV frame requests independently of light updates. Verify request cancellation and preference persistence in a browser.

- [x] Move navigation, source selection, capture status and processing power into the shared header. Keep the existing routes. Show the weighted scene palette under the TV preview.
- [x] Share a persistent 3D viewport between Lighting and Room in Workspace. Preserve view, selection and undo history when switching panels.
- [x] Add lighting feedback during gestures and revision-safe automatic saving.
- [x] Rework calibration around a large source preview and a quick return to the room.
- [x] Make Inspector available alongside the preview and release subscriptions when closed.
- [x] Review the complete workspace on desktop and phone, including preview load.

### Device management

- [x] Manage screens and individual Hue channels on Devices and assign them to selected lights in Workspace → Room. See the device management delivery log.
- [ ] Verify mixed screen and physical Hue output, area changes and reassignment with a real bridge.

### Device screens

- [x] Serve individual light colors on a dedicated LAN listener and show a QR code and link in Devices. See the device screens delivery log.
- [x] Add an optional HDR PNG renderer with per-screen gain. See the HDR PNG delivery log.
- [ ] Measure full-screen brightness, color fidelity and sustained frame delivery on physical HDR displays.
- [ ] Verify QR scanning, sustained playback, OS sleep behavior, fullscreen support and Wi-Fi recovery on physical phones and TVs.

### Optional hardware output

- [x] Add [WLED RGB output](../README.md#wled-addressable-rgb-strips-and-matrices) with mDNS, manual setup, HTTP info, one matching strip or matrix per controller, wiring controls and test patterns. Rust tests verify settings round trips, rejected bindings, matrix permutations and UDP loopback for 1, 480, 481, 960 and 1024 LEDs including DDP offsets and PUSH.
- [ ] Verify discovery, HTTP info, RGB order, corner and serpentine settings, realtime timeout, stop modes, reconnection and sustained FPS on physical WLED controllers.
- [ ] Support several non-overlapping strip or matrix ranges on one WLED controller in a future release.


- [x] Add independent provider workers and a Hue Entertainment v2 adapter. See the local DTLS test in the delivery log.
- [x] Add Yeelight Music Mode discovery, device settings, connection status and independent streams. See the Yeelight delivery log.
- [ ] Verify discovery, reconnect, black transitions, identification and sustained update rate on physical Yeelight RGB lamps.
- [x] Add local Hue discovery, button pairing, area selection, editable bindings and removal through the UI. See the Hue UI delivery log.
- [ ] On a physical bridge verify pinned HTTPS pairing, channel mapping with a split scene, Off, restart, interrupted connectivity and shutdown. Measure delivered frame rate and physical latency separately.

### Movie and music lighting proposal

See the [design and synthetic measurements](VISUALIZATIONS.md). Live includes separate movie and music profiles. Hardware tuning is pending.

- [x] Preserve stillness across 5–10 FPS frames and restore Studio Dynamics. [Lighting tests](../src/lighting/mod.rs) check individual strip pixels at four fixed cadences and variable 5–7 FPS, plus the initial response of four Studio presets. Formatting, Clippy and 102 Rust tests passed with one ignored.
- [x] Simplify Live to two primary sliders and a source-specific selector. Type checking, 15 frontend tests and the production build passed. See the Live browser checks below. Physical checks remain open.

- [ ] Reproduce the low-cadence video and music stability tests in CI and tune smoothing without delaying deliberate accents.
- [x] Add separate movie and music style choices, Halo, Flow, Echo and a short Auto gap hold. [Field tests](../src/lighting/field.rs) check saved choices and speaker travel. [Handoff tests](../src/lighting/music.rs) cover gap expiry and loss of both signals. Formatting, Clippy, 104 Rust tests (one ignored), frontend type checking, 15 frontend tests and build passed.
- [x] Remember separate brightness and dynamics in Live and smart home controls. [Profile tests](../frontend/test/levels.test.mjs) and [control tests](../src/web/tests.rs) verify edits and persistence. Formatting, Clippy, 107 Rust tests with one ignored, frontend type checking, 17 frontend tests and build passed.
- [x] Suspend Vision during Auto music playback and resume on current video. [Integration test](../src/lighting/music.rs) and [release comparison](PERFORMANCE.md#auto-during-music-playback) verify continued capture, paused analysis and return to movie lighting.
- [x] Spread Halo and Flow base changes across slow frames. [Cadence tests](../src/lighting/cadence.rs) check 5, 6, 7 and 10 FPS endpoints. [Engine test](../src/lighting/mod.rs) verifies twelve even brightness steps at 5 FPS and reset after a missing frame.
- [x] Cancel the Auto gap hold on disconnect. [Simulated clock tests](../src/lighting/music.rs) cover connected pauses, reconnect, simultaneous signal loss, standby and wake. Formatting, strict Clippy and 115 Rust tests passed with one ignored.
- [ ] Check Matter reports on physical devices.
- [x] Add music Aurora, Spectrum and Stage to Live. [Field tests](../src/lighting/field.rs) cover fixture mapping, continuous Stage transitions and Aurora without beats. Formatting, strict Clippy, 109 Rust tests (one ignored), frontend type checking, 17 frontend tests and build passed.
- [x] Add per-track style and color choices to Live independently of Studio. [Track tests](../src/music/tracks.rs) cover silence, gaps, scheduled changes, repeated metadata, explicit beats and bass onsets. [Player tests](../src/lighting/studio.rs) cover the fade, manual controls and flash permission. Formatting, strict Clippy, 112 Rust tests (one ignored), frontend type checking, 17 frontend tests and build passed.
- [x] Add movie Aurora, four Spectrum layouts, panel geometry, energy envelopes, favorites and animated previews. [Lighting](../src/lighting/mod.rs), [layout and favorites](../src/lighting/studio.rs) and [config](../src/config/tests.rs) tests passed. Formatting, strict Clippy, 119 Rust tests (one ignored), frontend type checking, 17 frontend tests and production build passed.
- [x] Check the release build on loopback with isolated Chromium. Selected movie Aurora, switched to music Spectrum using the gallery, saved Waterfall, enabled both per-track changes, selected favorite style and palette and checked persistence after reload. No horizontal overflow at 1280, 390 or 280 px.
- [x] Park lighting and extend idle UDP receive timeouts. [Receiver tests](../src/capture/lumo_udp/tests.rs) cover waking and reverting to idle. [Release measurements](PERFORMANCE.md#lumo-udp-standby) cover power state, processing and frame delivery.
- [ ] Tune transitions and classification with WiiM playback and physical fixtures.
- [ ] Verify 5–7 FPS playback, standby, source switching and physical lighting on the NixOS setup with Lumo Streamer and WiiM.

### Music Studio

- [x] Separate ten presets and ten swatches, collapse advanced editing and support per-track selection. [Frontend tests](../frontend/test/studio.test.mjs) cover 100 combinations. [Track tests](../src/music/tracks.rs) cover scheduled changes, seek, silence and anonymous streams. [Scene tests](../src/lighting/scenes.rs) verify independent overrides.
- [ ] Check swatches on phone and desktop and verify gapless track changes, metadata availability and selection thresholds on Music Assistant with WiiM.

- [x] Add speaker origins, spatial beat waves, low-band fallback, estimated tempo and panel adjacency. [Engine tests](../src/lighting/studio.rs) verify travel time, suppression, persistence, tempo and panel shortcuts. [Sendspin loopback](../src/music.rs) checks bass-triggered lighting, fade and standby.
- [x] Add Studio controls and simulation. [Frontend tests](../frontend/test/studio.test.mjs) cover recipe coverage and placement. The [smoke test](../scripts/studio-smoke.mjs) passed on all ten presets at two times with two points and 441 addressable elements. Live power stayed in standby during the local test.
- [ ] Check the speaker gizmo and responsive editor in a browser. Verify beat accuracy and spatial timing on WiiM Amp Ultra with physical lights, including large arrays.

### Experimental Music Assistant and automatic standby

Follow the [input and power design](MUSIC.md). Video standby works independently of Sendspin.

- [x] Exercise all 16 input combinations, manual priority, signal expiry, pause, recovery and future samples in the [isolated standby model](../tests/standby.rs). Five tests passed with a simulated clock.
- [x] Confirm Music Assistant 2.11.2 negotiates `visualizer@v1` with the [Node probe](../scripts/sendspin-probe.mjs) on a trusted LAN.
- [x] Verify grouped playback with the [watch probe](../README.md#music-assistant-experiments) in legacy mode. After manual grouping, the first observed stream ended with 230 loudness, 229 spectrum, 24 peak and zero beat messages. A second stream started on the same connection. Counts use binary type IDs only. Payload decoding, timing, beat availability and the cause of the restart remain unverified.
- [x] Confirm WiiM Amp Ultra playback and grouping by user report after Squeezelite setup. The second probe stream ended after 3,736 loudness, 3,735 spectrum, 392 peak and zero beat messages (differences between cumulative counters). The probe cannot identify the audio endpoint or attribute these counts to a specific player. Physical light synchronization remains untested.
- [x] Connect standby to the lighting task. The [loopback test](../src/music.rs) drives the real WebSocket client, checks asymmetric spectrum lighting, stream end, fade and a parked output channel. The [video test](../src/web/tests.rs) checks automatic wake from missing input, manual Off and rearming.
- [x] Validate the Rust visualizer with Music Assistant 2.11.2. During reported WiiM Amp Ultra playback the test room received timed data and eight successive API samples showed changing, distinct brightness values across four virtual points. The clock estimate is provisional. [Coordinator tests](../src/lighting/music.rs) cover Auto priority and Hybrid fallback.
- [x] Add source settings, effective activity status and Smooth, Pulse and Spectrum. Rust formatting, strict Clippy and the full test rerun passed (92 passed, one ignored). One earlier concurrent run failed the existing UDP socket test. Frontend type checks, 12 tests and production build passed.
- [ ] Verify desktop and phone interaction, idle counters, stream seek and restart, clock drift and simultaneous video and music on real devices.

Pending device checks — verify TV standby and wake, camera reconnect, provider stop policies and physical synchronization.

## 7 Stabilization

- [x] Run formatting, lint, Rust unit and integration tests, frontend type checks, tests and production build. Record exact commands.
- [ ] Benchmark vision, lighting and the full pipeline in release mode. Compare no browser, Live and Inspector.
- [ ] Stress slow clients and slow analysis. Verify bounded memory, counted drops, fresh output and graceful shutdown.
- [x] Test a 4K60 generated or recorded input separately from the physical Brio. Report actual throughput and any skips.
- [ ] Repeat real camera calibration, restart, unplug and recovery. Verify camera and local file data stay local.
- [ ] Complete README setup, camera permissions, troubleshooting, LAN access and tested versions. Rehearse on a clean macOS environment.
- [ ] Review the release checklist and document unresolved deviations before marking complete.

### Performance protocol

Reference run uses Apple Silicon, Brio 1080p60, 320 × 180 analysis, 32 × 18 grid, 16 virtual points and maximum dynamics. Record chip, RAM, OS, source mode, build revision, analysis rate, browser and preview subscriptions. Proposed sampling method uses 10 seconds of warmup and three 60-second runs per client load.

| Measurement | Target |
| --- | --- |
| Vision worker processing per frame | ≤ 10 ms |
| Lighting computation per tick | ≤ 2 ms |
| Frame receipt to first published light state using that frame | P95 ≤ 30 ms |
| Queue behavior under overload | No accumulating frame backlog |

Report median, P95 and maximum for all durations. Report sample counts, delivered FPS, skipped frames at each handoff, output age and memory over time. Do not count repeated ticks as new frames. A low latency with poor throughput needs investigation. Camera exposure and transport before receipt, browser presentation, intentional smoothing and flash confirmation are separate measurements. The provisional 200 ms screen-to-light aspiration needs an external measurement and cannot be established from backend spans.

### Release checklist

- [ ] Fresh macOS install runs locally with embedded UI and no cloud dependency.
- [ ] Brio, looping files and synthetic inputs work. Four-corner calibration, color correction and bar detection survive restart.
- [ ] Grid, palette, flash detection, three color modes and five mappings pass reproducible tests.
- [ ] Virtual RGB room, live adjustments, per-light overrides and Inspector reflect the same engine state.
- [ ] Manual power, browser independence, access controls and failure recovery pass review.
- [ ] Automated checks and performance results are attached. Device-dependent gaps are explicit.

## Delivery log

Add one row per completed check or unresolved blocker. Reference a command, test result, benchmark report or manual reproduction with expected and observed behavior.

| Date | Stage | Revision and environment | Evidence | Outcome or next action |
| --- | --- | --- | --- | --- |
| 2026-12-14 | 1 | macOS 27.0.1 arm64, Rust 1.99.0 | Release smoke test, explicit CLI port, stderr listener trace, SIGTERM with an open WebSocket | CLI precedence, tracing and clean exit verified |
| 2026-12-14 | 1 | Same environment | `cargo test --locked` and initial config from the smoke test | Typed defaults and four stable point IDs verified |
| 2026-12-14 | 1 | Same environment | `cargo test --locked` and release smoke test | Malformed backup, schema protection, atomic commit, decisions on invalid edits and concurrent revisions verified |
| 2026-12-14 | 1 | Same environment | Release smoke test on temporary loopback port | REST status, settings, running state and initial and updated WebSocket snapshots verified |
| 2026-12-14 | 1 | Same environment | Router login and access test, release smoke test without hash | LAN sign-in and denied requests verified. The preview path is covered by the protected API fallback until MJPEG lands |
| 2026-12-14 | 1 | Same environment, Node 22.16.0 | Frontend type check, navigation test and Vite build. Release smoke with empty PATH and a temporary working directory | Embedded serving verified. See [build commands](../README.md#build-and-run) |
| 2026-12-14 | 2 | Same environment | `pkg-config --modversion opencv4` could not locate OpenCV | Native capture probe pending. Camera permissions and negotiated Brio modes remain unverified |
| 2026-12-14 | 2 | macOS 27.0.1 arm64, Rust 1.99.0, OpenCV 5.1.0, Apple Clang 21.0.0 | Release capture smoke with a generated 320 × 180 H.264 file and fixture reference tests | Synthetic and local video, shared preview route, off and source switch during camera retry verified. No camera enumerated |
| 2026-12-14 | 3 | macOS 27.0.1 arm64, Rust 1.99.0, OpenCV 5.1.0, Node 22.16.0 | Vision fixture tests and release smoke with synthetic and H.264 sources | Warp and correction, crop persistence, RGB maps and palette, event classification, scene publication and processed MJPEG verified. Interactive browser review pending |
| 2026-12-14 | 4 | macOS 27.0.1 arm64, Rust 1.99.0, OpenCV 5.1.0, Node 22.16.0 | 16 Rust tests, frontend production build and release smoke with synthetic and H.264 sources | Spatial RGB, normalized maps, settings, timed flash and manual off verified. Browser review and performance sampling pending |
| 2026-12-14 | 5 | macOS 27.0.1 arm64, headless Chrome, release binary | Browser interaction check, room geometry tests, release smoke with synthetic and H.264 sources | 3D preview, live draft mapping, saved geometry and stable light IDs verified |
| 2026-12-14 | 5 | macOS arm64, Playwright WebKit 26.0, release binary | Room rendered the corrected color-bar JPEG in WebGL and restored it after off/on. Release smoke covers JPEG response and 204 while off | The 3D TV fetches individual frames as same-origin images. Native Safari was not run |
| 2026-12-14 | 6 | macOS arm64, Playwright WebKit, release binary | Synthetic source on Live, Camera, Room and Inspector at 1440 px and 390 px | Verified telemetry labels, Live off/on, selected-light readouts and no horizontal overflow on the four screens |
| 2026-12-14 | 6 | macOS arm64, Playwright WebKit, release binary | Synthetic color bars on Live at 1440 px and 390 px, processing switch across four pages, temporary backend restart, settings save and two-tab conflict | Corrected TV texture, virtual light output, palette, frame analysis time, preview cleanup on navigation, reconnect and engine operation after closing the tabs verified |
| 2026-12-14 | Spatial effects experiment | macOS arm64, release binary, Playwright WebKit | Saved Immersion at 100%, applied Confetti and Comet via Camera, sampled virtual outputs on Live and checked Inspector. Rust fixture covers 136 frames | Independent particle peaks. Comet peaks at cycle frames 12, 31 and 49 on left, right and rear right. Rear left received zero accent. Real footage and Brio checks remain open. See [Lighting](LIGHTING.md#experimental-spatial-effects) |
| 2026-12-14 | Two-axis motion experiment | macOS arm64, release binary, Playwright WebKit | Selected Motion tracks in Inspector with Immersion at 100%. Sampled scene and lights APIs 110 times per pattern. Rust fixture checks ceiling and floor accents and the opposite light | Panorama reported horizontal shift on all 110 samples with zero accent. Diagonal comet showed both directions and exits. 18 Rust and 3 frontend tests passed. Real footage and Brio checks remain open |
| 2026-12-14 | Wave and flicker experiment | macOS arm64, release, Playwright WebKit | 19 Rust and 3 frontend tests passed. WebKit selected Explosion and Firelight at 100% immersion and checked Inspector and API output over 80 polls each | Wave present in 37 Explosion samples. Firelight showed flicker in 79 samples with zero waves. Fixture verified arrival order, independent changes and quiet controls |
| 2026-12-14 | 7, short performance check | Apple M1 Pro, 16 GiB, release | [Baseline, cadence and effects measurements](PERFORMANCE.md) on generated 1080p60 and 4K60 files | Final 4K60 processed 899 input frames without skips in 15 s. Longer runs, memory, first-publication instrumentation and Brio remain open |
| 2026-12-14 | 7, small-board preparation | Apple M1 Pro, macOS arm64, release, Playwright WebKit | 22 Rust tests, 3 frontend tests, formatting, Clippy, production build and file smoke passed. Inspector profile changes verified with synthetic frames, automatic recovery and reload, 1440 and 390 px widths | [Direct timing and file benchmarks](PERFORMANCE.md#small-board-preparation-on-the-development-mac). Raspberry Pi, Linux V4L2, Brio, sustained thermal and memory behavior remain unverified |
| 2026-12-14 | 7, analysis scheduling | Same Mac, release | 23 Rust tests including startup jitter and stall recovery. [Same-file comparison](PERFORMANCE.md#direct-service-measurements) | Balanced 1080p30 first publication P95 measured 15.64 ms after scheduling change. Repeat with device capture before setting ARM defaults |
| 2026-12-14 | 6, shared header | macOS arm64, release, Playwright WebKit and Chromium | Frontend tests, type check, production build and release smoke passed. Checked all four links at 1440, 390 and 280 px, source switching without remounting the canvas, file configuration, Escape, processing power and locally served typography | Shared controls and weighted palette verified. Persistent workspace, automatic saving and physical camera checks remain open |
| 2026-12-14 | 6, shared workspace | macOS arm64, release, Playwright WebKit and Chromium | Browser checks at 1440, 390 and 280 px retained the same canvas, view and selection across modes. Verified old hashes, Back, fullscreen, lighting draft, undo and sampling subscription cleanup. Room regression covered gizmo moves and reload. Frontend tests, type check, production build and release smoke passed | Workspace is shared between Lighting and Room. Calibration and Inspector still have their own views |
| 2026-12-14 | 6, live lighting adjustments | macOS arm64, release, Playwright WebKit and Chromium | Pointer drag with a held preview, one revision on release, keyboard changes, Chromium touch drag, reload, conflicting edit, injected write failure and retry. Release smoke covers an unchanged settings file, owner isolation and automatic expiry | Lighting preview drives the virtual lamps during edits. The committed values survive reload |
| 2026-12-14 | 6, Camera layout | macOS arm64, release, Playwright Chromium | Synthetic input, frozen canvas pixel check, magnifier visibility, arrow nudge, pointer drag, resume, saved coordinates and return to Room. Checked widths of 1440, 390 and 280 px. Frontend type check, three tests and production build passed | No horizontal overflow. Physical camera controls and WebKit review remain pending |
| 2026-12-14 | 6, Inspector panel | macOS arm64, release, Chromium, synthetic input | Tested Performance, Scene and Frames at 1440, 390 and 280 px, Back, fullscreen and Room view retention. Type check, four frontend tests and production build passed | Local HTTP proxy counted three MJPEG connections in Frames and zero after exit or fullscreen. Camera freeze reduced three streams to two, resume restored three and exit closed all three |
| 2026-12-14 | 3, higher-resolution analysis | Apple M1 Pro, macOS arm64, release, Chromium | 25 Rust tests, 3 frontend tests, release smoke and Inspector profile selection with restart persistence. The synthetic fixture tracks a 2 × 2 moving highlight at 640 × 360. [Same-file release measurements](PERFORMANCE.md#higher-resolution-analysis-profiles) | Detail and High Detail sustained over 59 analyzed FPS on generated 1080p60 input. Real footage and USB camera comparison remain pending |
| 2026-12-14 | 3 and 6, automatic calibration | macOS arm64, release, Chromium | 27 Rust tests, 3 frontend tests, type check, production build, Clippy, formatting and release smoke passed. Chromium opened the 640 × 360 MJPEG target from Camera and entered full screen. Synthetic tests covered skewed geometry, chart rejection, gain recovery and tracked motion | [Automatic calibration](VISION.md#automatic-tv-calibration) implemented. Physical TV and USB camera comparison, exposure stability and repeated mode negotiation remain pending |
| 2026-12-14 | 6, TV player | macOS arm64, release, Playwright WebKit | H.264 playback, stage subscription, seek correction and pause passed. Release smoke verified MP4 byte ranges and initial stage. Rust and frontend checks passed | Verify AirPlay routing, seek latency and all four targets on a physical receiver |
| 2026-12-14 | 6, AirPlay LAN video | macOS arm64, release, WebKit | Started from loopback, played the private IPv4 URL, checked anonymous HEAD and byte ranges, seek and pause. Root, config, raw preview and stage events returned 404 on the media port | Physical receiver and firewall behavior remain pending |
| 2026-12-14 | 3, adaptive gray calibration | macOS arm64, release, WebKit | 29 Rust tests and 3 frontend tests passed. Synthetic fixtures cover dim, compressed, clipped and flat ramps. FFmpeg decoded all 15 gray patches within one byte of their references. Release smoke and WebKit LAN playback passed | [Adaptive gray charts](VISION.md#automatic-tv-calibration) and correction search verified on fixtures. Repeat the reported USB camera failure on a physical TV |
| 2026-12-14 | 6, workspace review | macOS arm64, release, synthetic input | Playwright Chromium and WebKit visited Lighting, Room, Camera and all three Inspector sections at 1440 × 900, 390 × 844, 844 × 390 and 280 × 650. Reviewed Chromium desktop and phone screenshots. Repeated calibration, lighting conflict and retry, Room editing and stream cleanup checks | No page errors or horizontal overflow. Phone sizes were emulated. Physical phone and camera checks remain open |
| 2026-12-14 | 7, workspace build | macOS arm64 | `npm run typecheck --prefix frontend`, `npm test --prefix frontend`, `npm run build --prefix frontend`, `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --locked`, `cargo build --release --locked`, `node scripts/foundation-smoke.mjs target/release/lumo` | 4 frontend and 29 Rust tests passed. AirPlay asset generator ignored. Smoke passed. Vite warned about the 981 kB room view chunk |
| 2026-12-14 | Hardware output | Local UDP loopback with synthetic PSK | cargo fmt --check, cargo clippy --all-targets -- -D warnings, cargo test --locked | 31 passed, 1 ignored. Verified invalid bindings and keys, DTLS handshake, HueStream v2 bytes, brightness, missing point and sequence wrap. No physical device results |
| 2026-12-14 | Hue UI | Release binary, Chromium, simulated Hue API | Rust checks and release build, frontend typecheck, tests and build, browser pairing flow | 32 Rust and 4 frontend tests passed. Checked mapping edits, save, reload at 390 px and forget with mocked responses. Rust fixture verified private storage, restoration and removal. Physical discovery and pairing remain pending |
| 2026-12-14 | 6, device screens | macOS arm64, release, Chromium, synthetic input | Decoded two QR codes at 390 px, opened both LAN links, verified separate red and blue displays, fullscreen entry and exit, Off and restart of processing. Control, camera and unknown light routes returned 404 on the screen port | Formatting, Clippy, 34 Rust tests (one additional ignored), frontend type check, four frontend tests and production build passed. Physical device checks pending |
| 2026-12-14 | 6, HDR PNG | Release build, Chromium and WebKit, synthetic fixed lights | Tested mode switching, 1 × 1 image decoding, per-screen isolation, reload, fullscreen and processing Off/On. Encoder tests verified checksums, PQ white levels, gray, black and BT.2020 red | 34 Rust tests and 6 frontend tests passed, one Rust test ignored. Formatting, Clippy, type check and builds passed. No panel luminance or frame rate measured |
| 2026-12-14 | 5, light identification | Release build, Chromium, synthetic input | Tested double-click in Lighting at 1440 px and double-tap in Room at 390 px with emulated touch. Observed three white and black cycles on the LAN screen, no single-click activation and unchanged revision | 36 Rust tests and 6 frontend tests passed, one Rust test ignored. Formatting, Clippy, type check and builds passed. Physical Hue and touchscreen checks pending |
| 2026-12-14 | 6, device management | macOS arm64, release, Chromium, synthetic input and simulated Hue API | Added a LAN screen and a Hue channel, renamed a screen, selected a 3D point, reassigned, deleted and restored the point, detached and removed the screen. Verified stable URL, black when detached, 404 after removal and Devices widths of 280, 390 and 1440 px | 38 Rust tests and 6 frontend tests passed, one Rust test ignored. Formatting, Clippy, type check, builds and foundation smoke passed. Migration covered by Rust fixtures. Physical Hue checks pending |
| 2026-12-14 | 6, Yeelight Music Mode | macOS arm64, release, Chromium, simulated discovery and TCP lamp | Validated discovery packets and private addresses, set_music handshake, RGB and brightness, black and recovery. Added a lamp, assigned a 3D light, verified status, reconnected after socket loss, toggled Off/On and removed the device | 41 Rust tests and 6 frontend tests passed, one Rust test ignored. Formatting, Clippy, type check, builds and foundation smoke passed. LAN search returned no compatible lamps. Physical checks pending |
| 2026-12-14 | 3 and 4, immersion tuning | macOS, 1080p camera, High Detail, release tracker comparison in memory | 42 Rust tests passed, including bright texture, isolated glints, dim motion and a moving target behind 60 fragments. Compared 150 corrected 640 × 360 MJPEG frames at an assumed 80 ms interval | Frames with active sparkles fell from 149 to 0. Frames with motion fell from 147 to 0. With channels scaled to about 37.5% and a moving 16 × 16 target at level 118, motion rose from 0 to 125 frames. These are tracker counts. Natural dark scenes, missed motion and perceived physical lamp flicker at full rate remain open |
| 2026-12-14 | 3, motion and depth probe | Apple M1 Pro, 1080p30 camera, local corrected preview | [Two paired runs](PERFORMANCE.md#motion-and-depth-probe) with 298 live transitions and 528 controlled transitions. Core ML depth added 31.29–31.45 ms median. Three-point patch verification reduced pan false alarms from 4 to 1 with 175 of 176 dim hits | Standalone experiment only. Natural dark motion, full-rate tracking and physical lamp response remain open |
| 2026-12-14 | 3 and 4, opt-in optical flow | Apple M1 Pro, OpenCV 5.1, release tracker replay | [Two paired runs](PERFORMANCE.md#paired-optical-flow) with 240 live preview frames and 720 control frames. Flow hit 143 bright and 161 dim frames with zero pan selections. Formatting, both Clippy checks, release build and 42 default / 44 flow tests passed, including dim virtual accents | Opt-in only. Verify full-rate camera tracking, naturally dark scenes, zoom, exits and physical lamp flicker separately |
| 2026-12-14 | 7, motion metrics | macOS arm64, Chromium, synthetic input | [Same-frame comparison](PERFORMANCE.md#motion-tracking-in-inspector) in Inspector. Checked both builds, Freeze and Resume at 1440, 390 and 280 px. Formatting, both Clippy checks, 43 default and 45 flow tests, frontend type check, tests and build, release flow build passed | Physical lamp flicker and labeled real-world tracking accuracy remain open |
| 2026-12-14 | 3, slow motion and continuity | Apple M1 Pro, paired release replay | [Slow dim hits](PERFORMANCE.md#slow-motion-and-track-continuity) rose from 0 to 136 of 204 eligible frames. Both Flow versions stayed quiet on 480 pan-only frames. Formatting, both Clippy checks, 43 default and 46 Flow tests passed | Four slow target shots missed. Check natural dark motion, competing subjects and physical lamp flicker at camera cadence |
| 2026-12-14 | 3, 4 and 7, pause stability | macOS arm64, release Flow, synthetic input, Chromium | [Light stability](PERFORMANCE.md#light-stability) showed zero reversals, jumps and P95 color change on four lights over 14.98 s of settled color bars. Warm exposure ripple fixture reduced peak false accent from 0.144 to zero. Verified Freeze, light selection and Resume at desktop size and layout at 1440, 390 and 280 px. Both Clippy checks, formatting, 45 default and 48 Flow tests, frontend type check, six tests and build passed | Verify pause detection with real camera noise, subtle movement, physical lamp flicker and adapter delivery separately |
| 2026-12-14 | 3, 4 and 7, algorithm switches | Apple M1 Pro, release Chromium, synthetic input | [Runtime controls](../README.md#runtime-algorithm-switches) and [Panorama timings](PERFORMANCE.md#runtime-algorithm-comparison). Tested both builds, persisted edits, regional fallback selection, muted output and layouts at 1440, 390 and 280 px. Formatting, both Clippy checks, 48 default and 51 Flow tests, frontend type check, six tests and build passed | Camera CPU savings and physical device response remain open |
| 2026-12-15 | 4 and 5, virtual LED matrices | macOS arm64, debug service with production frontend, Chrome, synthetic input | Formatting, Clippy, 51 Rust tests passed with one ignored, frontend type check, 10 tests and build passed. Fixtures cover split colors, wiring, rotation, wall limits and shared LED budget. Chrome saved a 5 × 3 serpentine matrix with 35° tilt, reloaded the grid and settings, verified 15 API pixels, duplicated the panel and undid the copy | Virtual output only. No vendor adapter or physical device checks included |
| 2026-12-15 | 5, matrix preview | Chrome, production UI, synthetic scene and controlled RGB pixels | Type check, 10 frontend tests and build passed. Verified bright individual pixels with matrix wall lighting disabled in Front and Orbit, checked the demo with wall lighting and selected the matrix through a gap | Open grid with smaller luminous pixels. The lighting engine and API are unchanged |
| 2026-12-15 | 5, strip preview | Chrome, production UI, synthetic input | Type check, 10 frontend tests and build passed. Checked individual RGB pixels, uniform color and pink monochrome output in Front view and the tilted view in Orbit | Strips and matrices share a luminous pixel renderer with transparent gaps and reduced wall illumination |
| 2026-12-15 | 3, 4 and 7, shared color calculations | Apple M1 Pro, macOS 27.0.1, release, generated 1080p60 file | [High Detail comparison](PERFORMANCE.md#shared-color-calculations-and-compact-palettes), formatting, Clippy with default and Flow, 53 default and 56 Flow tests passed, release foundation smoke passed | Scene JSON, shared flash history, correction edits and light removal covered. Zero capture overwrites in the final pair. Vision maximum increased. Sustained browser and physical device checks remain open |
| 2026-12-15 | 7, Vision tail latency | Apple M1 Pro, release, High Detail, generated 1080p60 file | [Two 90 s intervals per variant](PERFORMANCE.md#long-vision-p99-comparison), 10,800 frames each, zero measured skips or overwrites | Pooled Vision P99 increased from 5.538 to 6.023 ms. Pair results reversed with run order. Cause unresolved. Camera and browser loads remain open |
| 2026-12-15 | 3 and 7, warp sampling | Apple M1 Pro, OpenCV 5.1, release, generated 1080p60 file | [Paired 90 s runs](PERFORMANCE.md#warp-sampling-comparison), identity and 32 geometry comparisons. Formatting, Clippy, 54 default and 57 Flow tests and release smoke passed | Warp P99 fell 2.8%. Vision P99 was nearly unchanged and four frames exceeded 10 ms. Check real camera geometry and other OpenCV builds separately |
| 2026-12-15 | 3 and 7, CPU fusion investigation | Apple M1 Pro, OpenCV 5.1, release, generated 1080p60 file | [Seven 90 s runs and a controlled kernel comparison](PERFORMANCE.md#cpu-fusion-experiment). Both full fusion prototypes increased Vision P99 and changed sampled colors. Kept the existing pipeline | Full-frame High Detail only. Camera perspective and preview load remain untested |
| 2026-12-15 | 3 and 7, AArch64 NEON | Apple M1 Pro, release, generated 1080p60 file | [Correction and Spatial](PERFORMANCE.md#aarch64-neon) combined median fell 23%, Vision median fell 9%, zero measured skips. Scalar parity, formatting, Clippy, 55 default tests, 58 release Flow tests and release smoke passed | Vision P99 rose 0.080 ms. Verify sustained CPU, cooling and capture on the target Linux board |
| 2026-12-15 | 7, Vision tail profiling | Apple M1 Pro, OpenCV TBB, release, generated 1080p60 file | [Thread CPU and wall time](PERFORMANCE.md#vision-tail-profiling). Warp led on 46 of 54 slow frames. One OpenCV thread reduced process CPU but raised Vision P99 | No runtime change. Distinguish blocking from preemption on the Linux board |
| 2026-12-15 | 3, motion continuity | macOS arm64, debug, High Detail | `diagonal_comet_survives_skipped_frames_at_high_detail` passed with and without Flow. A separate local service reported upward motion in 15 and downward motion in 15 of 72 distinct sampled scenes. | Diagonal Comet keeps its regional track across alternating three- and four-frame intervals at 30 FPS. |
| 2026-12-15 | 3, detailed camera color calibration | Synthetic RGB fixtures and decoded MP4 | Rust tests, formatting, Clippy, frontend type check, 12 frontend tests and build passed. Decoded shadow centers matched 0, 12, 24, 40 and 64 exactly. Held-out gray, dark blue and orange fixtures stayed within three RGB levels after profile reload. | Verify TV playback, camera exposure, neutral shadows and lamp output on physical devices separately. |
| 2026-12-15 | 3, optional 3D LUT | Synthetic nonlinear cast and generated MP4 | 61 Rust tests, formatting, Clippy, frontend type check, 12 tests and build passed. Decoded centers of 125 LUT nodes were within two RGB levels. Synthetic tests cover held-out improvement, neutral preservation, reload, malformed tables and bypass. | Pending physical TV, AirPlay, camera noise and lamp checks. |
| 2026-12-16 | 2, Tizen input | macOS arm64, OpenCV 5.1, debug build | Loopback Python FlatBuffers sender registered twice, received per-message replies, published 64 × 36 frames to scene analysis and verified port closure on source change. Rust fixtures cover RGB order, invalid messages and dark edges. | Physical TV checks pending |
| 2026-12-16 | 2, variable HyperHDR sizes | macOS arm64, debug, isolated loopback port 19481 | Python FlatBuffers sender exercised all ten Tizen 1.4.9 sizes plus 127 × 71 and 320 × 180, then returned to 64 × 36. Verified dimensions and scene sequence for every frame across two sessions. 66 Rust tests and 12 frontend tests passed. | Physical resolution switching pending |
| 2026-12-16 | 2, HyperHDR NV12 | macOS arm64, OpenCV 5.1, debug, isolated loopback port 19481 | Two Python FlatBuffers sessions switched between RGB and NV12 with scene sequence and dimensions verified at 240 × 136, 320 × 180, 480 × 270 and 960 × 540 for NV12. Rust fixtures covered chroma order, padded strides and invalid planes. 67 Rust and 12 frontend tests passed. | Physical TV color and switching checks pending |
| 2026-12-16 | 2, HyperHDR pauses | macOS arm64, live capture status and isolated debug server | Two server timeouts in 65 s. A 3.3 s sender pause failed before the fix and passed afterward. Two isolated 3.5 s pauses showed stalled then streaming with unchanged generation. An incomplete packet still timed out. 68 Rust tests and 12 frontend tests passed. | Validate on the live TV after restart. The origin of the upstream pauses remains unknown. |
| 2026-12-17 | 2, Lumo UDP | Debug, synthetic Tizen v1 fixtures, IPv4 loopback | 72 Rust tests passed, one ignored, 12 frontend tests passed. Checked every single packet loss, duplicates, reordering, deadline and excess loss. | Service produced two 240 × 136 inputs and 32 × 18 scenes across a stall with unchanged generation. One FEC recovery, 408 interpolated blocks and switch back to synthetic verified. Physical TV pending. |
| 2026-12-17 | 3, shared image settings | Synthetic frames, debug | 73 Rust tests passed, one ignored. Frontend type check, 12 tests and production build passed. | Verified brightness, desaturation, persistent bar detection and disabling detection on both network paths, plus legacy defaults and profile changes. Physical TV check pending. |

## NixOS packaging

- Added the [flake and systemd module](NIXOS.md). Package and VM test evaluation passed for x86_64-linux and aarch64-linux with `nix flake check --no-build --all-systems`.
- Pending device checks include physical V4L2 capture and Tizen TCP/UDP streaming on NixOS.

## LAN controls

- New settings and the NixOS module enable LAN controls with optional authentication. Existing standalone settings retain their bind address.
- Rust formatting, Clippy, 74 passing tests (one ignored) and the foundation smoke script verified local startup, peer restrictions, password protection and settings persistence. The NixOS test now requests status from a separate VM.

## Smart home integrations

- [x] Add [shared controls](ARCHITECTURE.md#smart-home-controls) for processing, brightness, dynamics and immersion. The Rust test `smart_home_and_web_share_committed_controls` verifies web updates, concurrent callers, persistence, invalid levels and edits while stopped.
- [x] Add an opt-in [Matter over IP node](../README.md#matter-over-ip-experimental). On macOS with synthetic input, a local matter.js 0.12.6 controller discovered the node via Bonjour, paired by manual code, set and read levels 42, 84 and 126 on endpoints 1–3 and sent Off. It reconnected with saved credentials after restart and observed a web API dynamics edit to 75% as level 191. The controller initially returned cached values for two endpoints before fresh reads.
- [ ] Verify QR scanning, endpoint presentation, state reports and restart with Home Assistant on a separate LAN host. Verify multicast discovery across separate Linux LAN hosts.
- [x] Add [NixOS Matter options](NIXOS.md#matter-and-home-assistant). In a disposable Linux container, `nix flake check --no-build --all-systems` evaluated both Linux architectures. The aarch64-linux Nix package built with 80 tests passing and one ignored. macOS formatting, Clippy and the locked test suite passed with the same test counts.
- [ ] Run the NixOS VM service test with KVM. The build container had no /dev/kvm. Check client discovery, file access modes and stable identity on restart.

- [x] Verify the release package on x86_64 NixOS with OpenCV 4.13.0 and synthetic input. On 2026-12-18, 79 Rust tests passed and one was ignored. A same-host matter.js 0.12.6 controller discovered the temporary node by mDNS, commissioned it, confirmed all three levels through the web API and restored both effects while processing stayed off. A 75% web edit reported level 191. After restarting with `--matter`, the controller reconnected without pairing and read levels 42, 191 and 126. The installed system service was left unchanged.
- [x] Add [Matter management in Devices](UI.md#devices). Local Chrome with synthetic input and matter.js 0.12.6 verified persisted endpoint selection, pairing display at 1280, 390 and 280 px, cancellation, commissioning, all three levels, power isolation, web reports, paired networks, adapter restart and reset. Rust formatting, Clippy, 82 tests (one ignored), frontend type check, 12 tests and production build passed on macOS. Home Assistant and separate-host discovery remain pending.
