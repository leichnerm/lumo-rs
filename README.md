# Lumo

Lumo is a local service for spatial ambient lighting from a webcam aimed at a TV. The first release targets macOS and shows the result in a virtual room. All processing happens locally.

Live shows the source preview. Camera switches sources, calibrates the screen and adjusts software color correction. Inspector shows image stages, the active picture, spatial color and change maps, the last confirmed flash, palette and processing timings. Room edits the saved 3D layout. See the [roadmap](docs/ROADMAP.md) for implementation and verification status.

## NixOS

[Install the systemd service from GitHub](docs/NIXOS.md) on x86_64 or aarch64 Linux using the flake and `services.lumo.enable`.

## Build and run

The capture build was tested on Apple Silicon with macOS 27.0.1, Rust 1.99.0, Node.js 22.16.0, OpenCV 5.1.0 and Apple Clang 21. Use a current Rust toolchain and Node.js 22.12 or newer for development. Build the frontend before compiling Rust so the executable can embed the production assets.

```sh
bash scripts/install-opencv-macos.sh
npm ci --prefix frontend
npm run build --prefix frontend
cargo build --release --locked
target/release/lumo
```

Open [http://127.0.0.1:8080](http://127.0.0.1:8080). The binary serves its embedded assets without Node.js at runtime. The binary links against the installed OpenCV libraries at runtime. The build looks for the `opencv5` or `opencv4` pkg-config module. Linux uses V4L2 for cameras and an FFmpeg-enabled OpenCV build for local video. Linux builds and camera modes remain unverified.

```sh
target/release/lumo --port 8081 --config ./config.json --log-level debug
```

On macOS the default settings file is `~/Library/Application Support/Lumo/config.json`. The process holds a sibling lock while using the file, so a second instance needs its own config and port. The CLI port overrides the file for the current run. `--log-level` overrides `RUST_LOG`, and the default filter is `info`. The power switch controls the current process. Each launch requests processing on, as specified for the demo.

Invalid edits leave the current revision intact. An edit based on an outdated revision returns HTTP 409. A file with malformed JSON is backed up alongside the original before restoring defaults. A file with an unsupported schema version or valid JSON containing invalid settings is preserved and startup reports the error.

## Camera and video

Open **Camera**, select a source type and apply the source. For local playback, enter an absolute path on the computer running Lumo. Video plays at the reported nominal rate, with a 30 FPS fallback, and stops on the last frame unless **Loop video** is enabled. On macOS, use an AVFoundation-readable file such as H.264 MP4.

Connect the USB camera and use **Refresh cameras** to load the device list. On macOS, grant camera permission to the app that launches Lumo when prompted. If access was previously denied, enable it under **System Settings → Privacy & Security → Camera**. The resolution and source FPS in preview are read from capture. The toolbar FPS measures delivered frames. The camera may negotiate a different mode from the request. The current adapter has no manual camera locks.

The processing switch pauses capture and clears the published scene. Closing all preview clients for a given image stage stops its JPEG encoding. Vision continues without browser clients. The overwrite counter records frames replaced in the latest slot before vision reads them. Preview JPEG encoding is shared per stage and limited to 12.5 FPS and 960 pixels wide.

### Image settings

Open **Camera → Image** and choose **Apply image settings**. Brightness and saturation range from 0% to 200% with 100% neutral. These settings persist across test patterns, local video, cameras, HyperHDR TCP and Lumo UDP. Compare **Raw** and **Corrected** to see the effect. The adjustments follow any calibration and precede scene analysis. Lighting controls remain independent.

**Detect black bars** excludes persistent dark borders from analysis. Turn it off to use the entire corrected frame. The preview retains the borders in both modes. Existing configurations keep their saved detection setting, which now also applies to network sources.

### Tizen Ambilight via HyperHDR

1. On a trusted LAN, open **Source settings → HyperHDR (Tizen)** in Lumo, apply the source and turn processing on. Wait for **Waiting for Tizen…**.
2. In [Tizen Ambilight](https://github.com/exzos28/tizen-os-ambilight/blob/1f7ad3fc6793bba3bcd9d437da94846b75676bd1/docs/HYPERHDR.md), open **Outputs → HyperHDR**. Enter the Lumo computer's private IPv4 address, TCP port **19400** and priority **150**. Enable the output and choose **Apply and test**. Allow inbound TCP 19400 in the host firewall if needed.
3. Choose RGB or NV12 on the TV. Tizen Ambilight 1.4.19 sends NV12 at the actual capture size. RGB uses an independent output size (16 × 9 through 240 × 135, default 64 × 36). Lumo detects the format and dimensions on every frame. Check **Camera → Source resolution** in Lumo. Lumo bypasses camera calibration and applies the shared image settings. Saved camera settings remain available when switching back.

Lumo accepts FlatBuffers Register, RawImage (RGB24) and NV12Image. NV12 requires even dimensions and separate Y and interleaved UV planes. Lumo respects each row stride and converts limited-range BT.601 to BGR with OpenCV. It accepts a single sender with priority 50–250. Both formats support frames up to 3840 × 2160 and can switch within one connection. The analysis profile stays independent of input size. No separate HyperHDR server is needed. Stop any other listener on port 19400. The input accepts loopback and private IPv4 clients without authentication, independently of web LAN access. Keep the port private. Switching sources or turning processing off closes it. After two seconds without a new frame, **No recent frames** means the TCP session is still open. Lighting keeps its existing stale-scene fade. A fresh frame restores **Live** without registration. Lumo allows 30 seconds between packets after registration. Registration and incomplete packets still have short timeouts. Check the capture error in **Camera** or `/api/status` during reconnect to distinguish an idle sender, an incomplete header or body, and a peer disconnect.

### Tizen Ambilight via Lumo UDP

1. In **Source settings → Lumo UDP (Tizen)** enter the TV's private IPv4 address (initially `192.168.0.54`). Apply and turn processing on. The source JSON is `{"kind":"lumoUdp","tvIp":"192.168.0.54"}`. Loopback is also accepted for tests.
2. On the TV choose **Capture Screen**, **240 × 136** and **Lumo UDP + FEC**. Set the destination to the computer's LAN address and UDP port **19400**. Plain Lumo UDP also works. Allow only the TV through the firewall. The socket listens on all IPv4 interfaces and filters by sender IP. LUM1 has no authentication or encryption.
3. Check resolution, FEC recovered frames and interpolated blocks in **Camera**. Counts accumulate while the receiver is open. Lumo applies the shared image settings after NV12 conversion and skips camera calibration. Pauses keep the socket open. Switching sources or turning processing off closes it.

The receiver accepts even sizes from 64 × 36 through 960 × 540. Complete frames publish immediately. XOR parity can recover one missing packet. A newer frame or the provisional 30 ms deadline triggers interpolation for up to 20% missing data packets. Larger losses discard the frame. The synthetic fixtures under `src/capture/lumo_udp/` come from the Tizen LUM1 v1 encoder test archive.

### Automatic TV calibration

1. Select the USB camera in **Camera**, apply the source and turn processing on. Frame the whole TV with some surrounding background.
2. For AirPlay, open Lumo in Safari on the Mac. In **Automatic calibration**, click **Enable LAN video for AirPlay**, press Play and choose the TV. The button serves only the generated MP4 without authentication on a private IPv4 address and an automatically assigned port until Lumo stops. The main service can stay on loopback. Alternatively, open `/#target` in a signed-in browser on the TV using [LAN access](#lan-access), play the video and enter full screen.
3. When all five markers appear on the TV, choose **Run automatic calibration**. Keep the player running and the camera still while the gray ramp, three-row color chart and moving square appear. If the full gray ramp fails, Lumo tries darker and brighter stripes and searches for black level, gamma and RGB gains that separate the five steps. The player labels each attempt. The sequence can repeat during camera mode comparisons. Pause the video after the result appears.
4. Review **Last calibration** for target, camera and corrected RGB values. The report covers 20 samples with the current video. Check the dark grays for similar red, green and blue values. The report estimates screen capture accuracy on the calibration chart. It does not measure lamp output. Reload the player and run calibration again after updating from the old color bars. The profile persists across restarts. The report lasts until you leave the page.

For optional **3D LUT** calibration, reload the updated player, select **Calibrate with a 3D LUT** before starting and keep playback running after the motion test. The additional grid measures 125 colors and reserves 19 more for checking accuracy. The report compares RGB RMS error with and without the LUT. Lower is better. Lumo enables the saved LUT only if check error drops and the 125 calibration colors do not get worse overall.

To compare the result later, toggle **Camera → Software color correction → Apply saved 3D LUT** and click **Apply calibration**. A successful automatic run with the option unchecked removes the previous LUT. A failed grid measurement leaves the saved settings unchanged.

The player seeks within one bundled H.264 file as the service changes stages. The public media URL `/calibration.mp4` contains only generated patterns. Stage synchronization uses the signed-in browser. The MJPEG alternative remains at `/api/calibration/target.mjpeg`. To regenerate the video after editing the patterns, run `cargo test --locked export_calibration_video -- --ignored` with FFmpeg and libx264 installed, then rebuild the frontend and binary.

The service tests the current request and at most one other advertised mode. A successful run saves capture mode, corners, zero inset, software black level, gamma, RGB gains and analysis profile together. It replaces prior software correction. Exposure, focus and hardware white balance remain camera-controlled. If the test fails, check for glare, missing screen edges and playback delay, then retry or adjust the corners manually.

### Manual calibration

In **Camera → Screen calibration**, drag the four corner handles or edit their normalized X and Y coordinates. Freeze the raw calibration preview while aligning the corners. The backend keeps processing during the freeze. Apply the calibration to update the rectified and corrected previews. Set inset in fractions of the normalized screen per edge. A saved crop is tied to the source and frame aspect. If the source or aspect changes, analysis uses the full frame until you review and apply the crop again. The software correction defaults preserve the input colors.

Use **Inspector** to compare raw, rectified and corrected frames and switch among spatial color, luminance change and last flash maps. The authenticated local `GET /api/scene` endpoint serves the latest analyzed frame as JSON, or HTTP 204 while no current scene is available.

**Live** shows the colors and brightness of the virtual RGB lights. Adjust Brightness and Dynamics directly. Live shows Movie style for video and Music style for music, including during Auto playback. Open Advanced lighting for immersion, saturation, floor, flashes and response tuning. The backend computes lighting at 60 Hz with no web client required. The authenticated local `GET /api/lights` endpoint serves the latest light states with separate sRGB and brightness values. `GET /api/lights/{id}/weights` serves the corresponding spatial sampling weights for mapped lights. The five strategies and per-light overrides can be configured through `PATCH /api/config`. See [lighting settings and examples](docs/LIGHTING.md#configuration-and-output).

### Movie and music styles

On **Live**, choose **Halo** for a steady screen wash or **Flow** for a broad moving gradient that stops on a still picture. **Aurora** bends bands of local and room-wide screen color around the fixtures and settles on a still picture. All three suppress movie flashes and decorative textures. **Classic** preserves the previous video behavior. With Auto selected, edit the movie style while video is active and the music style during grouped playback.

For music, try **Aurora** for slow curtains across the room. Bass bends the curtains, mids set their speed and highs add texture. **Spectrum** follows the strip direction, matrix coordinates and physical arrangement of panels. Choose Bars, Mirrored, Radial or Waterfall under **Spectrum layout**. Point lamps carry the background. **Spectrum Classic** keeps the original horizontal room mapping. **Stage** alternates sides, spreads from the center and sweeps through the room. Each pattern lasts 16 beats including a four-beat crossfade. Timing follows estimated tempo with a 72 BPM fallback.

Open **Preview styles** for animated illustrations. Clicking a style applies it to the room. With any of the six music styles, use **Live → On each track** to change the style, colors or both. The default keeps your settings. Under **Favorites**, select which styles and palettes may rotate. An empty group allows every choice in that group. Lumo listens for 15 seconds of music, then blends into its choice over two seconds. Live shows the choice and the musical cue. Without a title, selection follows stream starts and can span several gapless songs. [Selection details](docs/MUSIC.md#automatic-selection-in-live).

Music **Halo**, **Flow**, **Echo**, **Aurora**, **Spectrum** and **Stage** share a saved palette independent of the movie style and Studio layers. Echo sends waves from the TV or your speakers at 3 m/s. Open **Music Studio → Speakers** and use **Save speakers only** to keep Echo active. Enable **Flashes** for Echo waves. Live remembers Brightness and Dynamics separately for movies and music. Existing settings supply both starting levels. The first adjustment in Live or via Matter separates the two sets. Hybrid uses movie levels. Saturation, flash permission and individual fixture overrides stay shared.

In Auto, music temporarily suspends picture analysis and processed video previews. Capture continues so Lumo can resume from the latest TV frame. Select Video for uninterrupted calibration or inspection.

## Edit the room

Open **Room** to see the corrected TV picture, virtual RGB lights and the sampling map of the selected light. Use Orbit, Top, Front or Side to inspect the layout. Drag an axis handle or enter XYZ coordinates relative to the TV. Select multiple lights with the checkboxes or Shift-clicking markers. Grid and room-surface snapping apply to pointer gestures. The preview updates during a drag and the edited layout saves when you release it. Use Undo and Redo for changes made during the current editor session.

Enter room dimensions and the TV center relative to the room's left-floor-back corner. Room dimensions, TV placement and lights persist across restarts. The background-light control adjusts the current 3D view. Fullscreen preview removes editing overlays and leaves the room camera and live colors running.

## LAN access

New configurations listen on `0.0.0.0:8080`. Open the server's private IPv4 address and port in a browser. Controls accept loopback, private and link-local peers. Without a password, anyone on those networks can view camera previews, change settings and operate lamps. Use only on trusted networks. Do not expose the service through a public proxy. [Device screens](#device-screens) have a separate listener.

Existing standalone configurations keep their saved address. Use `--bind 0.0.0.0` to enable LAN access or `--bind 127.0.0.1` for local controls. The [NixOS module](docs/NIXOS.md) sets this override on every launch.

To require sign-in, supply a valid Argon2id hash. An invalid or empty value prevents startup.

```sh
export LUMO_PASSWORD_HASH="$(target/release/lumo hash-password)"
target/release/lumo
```

If you edited a custom settings file, pass the same `--config` on restart. Open the LAN IP and configured port in the browser and sign in. Browser sessions end when the server restarts. LAN serving uses plain HTTP, so use it only on a trusted network.

## Checks

Run from the repository root after installing the frontend dependencies.

```sh
npm run typecheck --prefix frontend
npm test --prefix frontend
npm run build --prefix frontend
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo build --locked
node scripts/foundation-smoke.mjs
```

The smoke test needs permission to open a temporary TCP port. It launches the binary with an empty `PATH` from a temporary directory, requests embedded assets, exercises config edits and WebSocket updates, and checks restart persistence, scene and virtual lighting output, preview routes and startup failures. Pass `target/release/lumo` as its argument to test the release binary. To also exercise the capture API, generate a one-second video with FFmpeg and provide its path as the second argument.

```sh
video="$(mktemp -d)/capture.mp4"
ffmpeg -v error -f lavfi -i testsrc=size=320x180:rate=30 -t 1 -pix_fmt yuv420p "$video"
node scripts/foundation-smoke.mjs target/release/lumo "$video"
```

## Design and delivery

| Document | Use it to |
| --- | --- |
| [Product](docs/PRODUCT.md) | Check scope, defaults and acceptance scenarios |
| [Architecture](docs/ARCHITECTURE.md) | Trace data flow, configuration and failure handling |
| [Vision](docs/VISION.md) | Implement calibration, scene analysis and test signals |
| [Lighting](docs/LIGHTING.md) | Map scene data to timed RGB output |
| [UI](docs/UI.md) | Build and review the control pages |
| [Music Assistant and standby](docs/MUSIC.md) | Review experimental music modes, automatic wake and idle behavior |
| [Movie and music lighting proposal](docs/VISUALIZATIONS.md) | Explore automatic source selection, 5–7 FPS video, room-wide styles and independent palettes |
| [Roadmap](docs/ROADMAP.md) | Track dependencies, tests and release evidence |
| [Future](docs/FUTURE.md) | Find deferred features and extension points |
| [Contributor instructions](AGENTS.md) | Resume implementation in a new session |

## Short release measurement

Use Node.js and FFmpeg with libx264. Run from the repository root after building the release binary. The generated clip needs about 90 MB. Use 3840x2160 for the separate 4K run.

```sh
video="$(mktemp -d)/test.mp4"
ffmpeg -v error -f lavfi -i testsrc2=s=1920x1080:r=60 -t 25 -c:v libx264 -preset ultrafast -crf 22 "$video"
node scripts/measure.mjs target/release/lumo "$video"
```

The script uses a temporary configuration, 16 virtual points, maximum dynamics and immersion, a 3 s warmup and a 15 s sample. It polls the scene and light APIs without opening a browser. Duration arrays are median, P95 and maximum in milliseconds. The firstSeen estimate adds tick time to the input age of the first observed output for each sequence. Polling can miss outputs. See [measurements and limitations](docs/PERFORMANCE.md).

## Analysis profiles and on-device measurements

Use **Inspector → Performance → Analysis profile**. Selection saves immediately. The light engine keeps its 60 Hz clock and all effects stay available. Set the camera's own resolution and rate separately. Start with 1080p30 and Balanced for a small ARM board.

| Profile | Rectified size | Color grid | Analysis cap | Preview cap |
| --- | --- | --- | --- | --- |
| Custom (default) | Saved size | Saved grid | Saved maxFps | 12.5 FPS |
| Eco | 160 × 90 | 16 × 9 | 30 FPS | 5 FPS |
| Balanced | 240 × 135 | 24 × 14 | 30 FPS | 10 FPS |
| Quality | 320 × 180 | 32 × 18 | 60 FPS | 12.5 FPS |
| Detail | 480 × 270 | 48 × 27 | 60 FPS | 12.5 FPS |
| High Detail | 640 × 360 | 64 × 36 | 60 FPS | 12.5 FPS |
| Auto | Starts with Balanced | Follows active profile | Follows active profile | Follows active profile |

Custom retains existing settings. The other profiles override geometry and rate at runtime. Detail and High Detail give small bright features more pixels for motion tracking and use a finer grid for localized color and luminance changes. Both require more processing. Auto adjusts between Eco, Balanced and Quality based on sustained Vision processing cost. Input decoding, process CPU, temperature and memory do not drive it. At a 30 FPS analysis cap with 60 FPS input, about half the capture sequences will be intentionally skipped. Prefer a 30 FPS source to reduce decoding work too.

The authenticated `GET /api/performance` endpoint works without Node or a browser. On the local host with default settings, run the following command twice at least one second apart to obtain a process CPU sample. Each 100% corresponds to one logical CPU. Resident memory is measured in MiB.

```sh
curl -fsS http://127.0.0.1:8080/api/performance
```

For repeatable file measurements, use the video created above and pass the desired profile as the last argument. The script runs a temporary instance. Use a fixed profile for direct comparisons.

```sh
node scripts/measure.mjs target/release/lumo "$video" balanced
```

The service reports sample counts, median, P95 and maximum over the last 15 seconds. The window resets on generation, settings revision or effective profile changes. Read time includes blocking OpenCV capture and decoding. Copy time covers explicit fallback copies at the Rust boundary. Synthetic frames have neither measurement. First output measures from receipt of decoded pixels to publication of the first lighting tick using a distinct frame. Subsequent ticks reusing that frame contribute only to tick timing. The script also prints independent polling estimates and resource samples.

## Devices and channels

Open **Devices** to add a device screen, a WLED controller, a Yeelight RGB lamp or an individual Philips Hue channel. Name each device and adjust its brightness independently. New devices start unassigned. Select a saved device to edit or remove it.

In **Workspace → Room**, click a light in the 3D view and choose **Assign device**. Several devices can follow one light. Selecting a device already assigned elsewhere asks before moving it. Use **Unassign** to disconnect it from the light. Deleting a light keeps the devices. Existing configurations retain their screen links and saved Hue assignments when upgraded.

## Identify a light

With processing on, double-tap or double-click a light in the 3D view. It blinks white three times in the preview and on every output mapped to that light, then resumes the current scene. The pulses respect master brightness and per-light gain. Identifying another light replaces the previous request. Turning processing off cancels the sequence.

## Device screens

In **Devices**, choose **Device screen**, enter a name and click **Add device**. Select the saved screen to see its QR code. Scan its QR code on a phone, tablet or TV on the same network, or open the link directly. Tap the translucent button to enter fullscreen on supported browsers. Tap the screen or press Escape to exit. Keep the device awake. Processing Off turns the screen black. Closing the workspace leaves the stream running.

The screen starts in **SDR**. Before entering fullscreen, choose **HDR PNG · 2×** to try brighter highlights. The browser remembers the mode per screen URL when local storage is available. The 1× to 4× settings scale the encoded light level relative to 203 cd/m² reference white. They do not change the device brightness setting. Each update uses a local 1 × 1 pixel [16-bit PNG with BT.2100 PQ metadata](https://www.w3.org/TR/png-3/#11cICP).

HDR PNG is experimental. The [dynamic range query](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/At-rules/@media/dynamic-range) checks display capability only. The page warns when HDR is undetected and allows manual testing. A failed image decode switches to SDR. If a browser ignores HDR metadata or colors look washed out, choose SDR. Actual brightness depends on the display, browser and operating system.

Lumo automatically serves the screens over plain HTTP on the default route's private IPv4 address, even when controls are loopback-only. Anyone on that network can view a light's color without signing in. Use a trusted network. The dedicated listener exposes only the display page and its color stream. It prefers the control port plus one (normally 8081) and picks a free port if busy. Each URL uses the stable device ID and stays the same when switching channels. An unassigned screen is black. If the host address or port changes, scan the updated QR code. If a device cannot connect, check the host firewall and Wi-Fi client isolation.

## WLED addressable RGB strips and matrices

1. Configure the LED outputs and current limit in WLED. Enable realtime reception on a trusted LAN and allow [DDP](https://kno.wled.ge/interfaces/ddp/) on UDP 4048. Use the full output with zero offset and linear realtime addressing. Disable additional LED remapping for realtime data when Lumo handles the wiring.
2. Open **Devices → Add device → WLED · DDP RGB**. Select a discovered controller or enter its private IPv4 address. **Test connection & read LED count** requests `/json/info` over HTTP port 80. You can also enter the count manually. Reserve the IP in DHCP. Discovery uses `_wled._tcp.local.` and runs when opening setup or choosing **Search LAN**.
3. Save the device. **Identify** shows dim white for two seconds. **RGB chase** follows physical indices for six seconds, cycling through red, green and blue. Both tests temporarily override normal output, including while processing is off.
4. In **Workspace → Room**, select an addressable RGB strip or matrix with the same LED count and choose **Assign device**. One controller follows one object from index zero. The room budget is 1024 LEDs. Unassign before changing count or mode.
5. For a matrix, set serpentine wiring in Room and choose the starting corner and row or column scan in Devices. Reverse flips the entire physical sequence. Leave these settings at their defaults for a top-left row scan.

The adapter targets 15–60 FPS and refreshes static frames. **Restore** stops sending on processing Off and lets the WLED realtime timeout expire. **Blackout** keeps sending black and **Hold** repeats the last frame while Lumo runs with the assignment enabled. Removing, disabling or unassigning a controller or exiting Lumo releases it after the receiver timeout. A black scene during processing remains an active frame.

Device statistics describe local UDP sends. Rates count complete frames and include DDP headers in the estimated bandwidth. Skipped slots count missed transmit intervals. Send errors count failed frames. HTTP availability and UDP delivery are independent. Verify physical output with a test pattern.

## Yeelight Music Mode

Enable **LAN Control** for the RGB lamp in the Yeelight app. Connect the lamp and Lumo to the same trusted LAN. In **Devices → Add device → Yeelight Music Mode**, choose a discovered lamp or enter its private IPv4 address. Name it, click **Add device**, then assign a light in **Workspace → Room**. Reserve the lamp address in DHCP or update it in Devices if it changes.

With processing on, open the saved device to check the connection. Discovery uses UDP multicast on port 1982. Lumo contacts the lamp on TCP 55443 and the lamp connects back to a temporary TCP port on Lumo. Allow incoming connections for Lumo and check Wi-Fi client isolation if it keeps retrying. The connection status describes the socket. It cannot confirm visible output.

The adapter targets up to 50 color updates per second per lamp. Actual response depends on firmware and network conditions. Black turns the lamp off and a new color turns it back on. Stopping processing, unassigning or removing a lamp closes Music Mode and may leave the last color visible. See the [Yeelight LAN protocol](https://www.yeelight.com/download/Yeelight_Inter-Operation_Spec.pdf).

## Philips Hue Entertainment

In **Devices**, start adding a device and choose **Philips Hue**. Lumo searches the local network for Hue bridges. Select the bridge or enter its private IPv4 address if multicast discovery is unavailable. Verify the address on your trusted network before the first pairing. Lumo pins the bridge public key on first use.

Press the physical link button and click **Pair bridge**. Select an Entertainment area and click **Save area**. Choose a Hue channel, enter a name and click **Add device**. Repeat for other channels, then assign devices in **Workspace → Room**. If the list is empty, create an area in the Hue app and click **Refresh areas**. Stop other sync clients before enabling output.

The UI manages one bridge and one active area. Switching areas leaves devices from other areas inactive. Streaming starts when a channel in the active area has an assignment and processing is on. Unassigned channels in a streaming area receive black. Lumo stores the keys and area in a private file alongside the settings file with an extra `.hue` extension. **Forget bridge** stops this output and removes the local file. Remove the app in Hue to revoke its authorization. Processing Off releases the area. A saved mapping does not confirm that lamps received a frame.

### Optional file-based setup

Starting with `--outputs` overrides UI-managed Hue output and disables pairing in the panel. The build needs OpenSSL with DTLS and PSK support and libcurl with public key pinning. On macOS install the build and setup tools with `brew install openssl@3 pkg-config jq`. Create an Entertainment area in the Hue app and close other sync clients. Use a trusted local network for initial pairing. The first command trusts the public key returned by the specified bridge IP. Verify the IP independently before pairing.

Run these commands in the same shell. Replace the example IPv4 address. The pin authenticates the bridge even with its private certificate.

```sh
bridge=192.168.1.42
pin="sha256//$(openssl s_client -connect "$bridge:443" </dev/null 2>/dev/null |
  openssl x509 -pubkey -noout | openssl pkey -pubin -outform DER |
  openssl dgst -sha256 -binary | openssl base64 -A)"
```

Press the link button on the bridge. Run the following in a fresh private directory outside the repository. Keep shell tracing disabled. The pairing response contains both keys.

```sh
umask 077
mkdir -p "$HOME/.config/lumo-hue"
cd "$HOME/.config/lumo-hue"
curl --noproxy '*' -kfsS --pinnedpubkey "$pin" "https://$bridge/api" \
  -H 'Content-Type: application/json' \
  -d '{"devicetype":"lumo#local","generateclientkey":true}' |
  jq -e '.[0].success | select(.username and .clientkey)' > keys.json
```

If pairing failed, press the button and retry before continuing. List area UUIDs and channel IDs. Match positions to stable room IDs from `GET /api/lights`. A channel ID can differ from a lamp number.

```sh
jq -r '"hue-application-key: " + .username' keys.json |
  curl --noproxy '*' -kfsS --pinnedpubkey "$pin" -H @- \
    "https://$bridge/clip/v2/resource/entertainment_configuration" |
  jq '.data[] | {id, name: .metadata.name, channels: [.channels[] | {channel_id, position}]}'
```

Replace the UUID and channel bindings below. The command creates a new file. Keep the keys and output file private. Run the binary from the project directory.

```sh
area=11111111-2222-3333-4444-555555555555
jq --arg bridge "$bridge" --arg pin "$pin" --arg area "$area" \
  '[{provider:"hue", $bridge, $pin, $area, username, clientkey,
     channels:[{id:0,light:"left"},{id:1,light:"right"}]}]' keys.json > outputs.json
cd -
./target/release/lumo --outputs "$HOME/.config/lumo-hue/outputs.json"
```

The JSON array supports independent providers. Use one entry per bridge. Restart after editing bindings. Multiple channels can follow one room light. A light removed during playback sends black until restored. Live edits and synthetic scenes drive physical lights immediately. Processing Off and graceful shutdown request release of the area. The bridge controls the resulting lamp state. For virtual-only operation, forget the saved bridge and omit `--outputs`.

The Hue adapter targets up to 50 packets/s over DTLS 1.2 on UDP 2100. Detected failures trigger a retry after five seconds. UDP sends cannot confirm delivery. If a silent interruption persists, toggle processing off and on. Protocol references include [Hue Entertainment](https://github.com/music-assistant/hue-entertainment) and the [HueStream v2 packet layout](https://github.com/MrLongNight/HueFlow).

### Motion and depth probe

On Apple Silicon with uv and a running Lumo on loopback port 8080, install the optional probe dependencies and download Apple's [Depth Anything V2 Small](https://huggingface.co/apple/coreml-depth-anything-v2-small) FP16 package once.

```sh
uv venv --python 3.11 target/depth/env
uv pip install --python target/depth/env/bin/python coremltools==9.0 opencv-python-headless==5.1.0.95 numpy==2.4.6 pillow==13.0.0
pkg=DepthAnythingV2SmallF16.mlpackage
revision=cfef6f6f2a70783dedc0bfae40cecbc2052285d3
for file in Manifest.json Data/com.apple.CoreML/model.mlmodel Data/com.apple.CoreML/weights/weight.bin
do
  curl -fsSL --create-dirs -o "target/depth/$pkg/$file" "https://huggingface.co/apple/coreml-depth-anything-v2-small/resolve/$revision/$pkg/$file" || break
done
```

Run the following command during playback. It reads 150 corrected preview frames into RAM, runs local comparisons and prints aggregate counts and timings. It leaves the service and lamps unchanged.

```sh
target/depth/env/bin/python scripts/depth/probe.py target/depth/DepthAnythingV2SmallF16.mlpackage
```

See [motion and depth measurements](docs/PERFORMANCE.md#motion-and-depth-probe) for column order and limitations.

### Experimental optical flow

Build the opt-in tracker with OpenCV video support. OpenCV 5 also needs the features module. The default build retains regional tracking.

```sh
cargo build --release --locked --features flow
cargo test --locked --features flow
cargo clippy --all-targets --features flow -- -D warnings
```

With a local Lumo already playing a source, run this separate comparison. FFmpeg streams 120 corrected preview frames to the release test in memory. The test prints aggregates and does not send lamp commands.

```sh
cargo test --release --locked --features flow --no-run
ffmpeg -nostdin -loglevel error -i http://127.0.0.1:8080/api/preview/corrected -frames:v 120 -vf scale=640:360 -fps_mode passthrough -pix_fmt bgr24 -f rawvideo - | cargo test --release --locked --features flow paired_flow -- --ignored --nocapture
```

See [paired tracker results](docs/PERFORMANCE.md#paired-optical-flow) and [tracking limits](docs/VISION.md#optional-optical-flow).

To compare live tracker metrics after stopping an earlier instance, run `cargo run --release --locked --features flow` and open **Inspector → Performance → Motion tracking**. Use **Freeze** to hold the last 15 seconds of [motion metrics](docs/PERFORMANCE.md#motion-tracking-in-inspector) without pausing playback.

For flicker during playback or pause, open **Inspector → Performance → [Light stability](docs/PERFORMANCE.md#light-stability)**. Compare all output ticks with still intervals for each light. Both builds include this panel.

### Runtime algorithm switches

Open **Lighting → Algorithms** to save individual switches without restarting. Existing settings enable all available algorithms. The build capability is exposed as `flowAvailable` in `/api/status`. To change a single switch, patch `lighting.algorithms` with the matching boolean key and the current expected revision.

| Switch | Key | When disabled |
| --- | --- | --- |
| Base colors | `baseColors` | Skip palette clustering and scene-based lamp sampling. Effects use a dark background. Fixed lights retain their settings. |
| Flash detection | `flashDetection` | Skip pulse detection and clear flash output. Blast waves also need detected pulses. |
| Motion tracking | `motion` | Skip pan estimation, regional highlights, sparkles and Flow. The Inspector hides tracker statistics. |
| Optical flow | `opticalFlow` | Use only the regional tracker. Flow requires motion tracking and a build with `--features flow`. |
| Firelight and waves | `radiance` | Skip the radiance detector. Motion accents and ordinary flashes remain available. |
| Still picture stabilization | `stabilize` | Allow base targets and firelight to change on still pictures. Stillness measurement continues for comparison. |

The existing **Flashes** checkbox controls all effect output. An enabled detector can still run for diagnostics while its output is muted. For base lighting alone, leave Base colors and Still picture stabilization on and disable Flash detection, Motion tracking and Firelight and waves. For motion alone, disable Base colors, Flash detection and Firelight and waves, enable Flashes and Motion tracking and raise Immersion. Shared capture, picture correction, spatial analysis, cuts and stability metrics continue running.

## Matter over IP (experimental)

Lumo can expose three dimmable lights on the local network. This development
node uses rs-matter test attestation credentials. Use a trusted network.
Controllers may reject uncertified devices. Matter is disabled by default.
Enabling it opens a separate UDP listener on port 5540 even with a loopback
web bind. Allow local IPv6 and multicast DNS between Lumo and the controller.

Open **Devices → Integrations → Matter**, switch it on and choose the
optional Dynamics and Immersion lights. Select **Open pairing window**.
In Home Assistant add a Matter device and scan the QR code or enter the
manual code within five minutes. Only the initiating view receives the
code. Cancel and reopen the window if you navigate away. The status shows
paired networks, not live controller connections. To change the lights later,
reset pairings and pair again. Switching Matter off preserves credentials.

Anyone with control access can open pairing or erase pairings. Protect LAN
controls with a password and use a trusted network. Web settings persist in
`<config>.matter/options.json` and take precedence over startup defaults.

For initial setup without the web UI follow these steps.

1. Run `cargo run --locked -- --matter-pair` on the Mac. Use the same
   `--config` path as usual if you have one. Stop any previous instance first.
2. Open the local file named in the startup message, by default
   `~/Library/Application Support/Lumo/config.json.matter/pair.html`.
   In the Home Assistant companion app add a Matter device and scan the QR
   code or enter the manual code within five minutes. Keep this page private.
3. On later launches use `cargo run --locked -- --matter`. Keep the private
   `<config>.matter` directory with the configuration. It contains controller
   credentials. To share the node use the paired controller. Remove it from
   all fabrics before starting a fresh pairing.

| Endpoint | Suggested name | Power | Level |
| --- | --- | --- | --- |
| 1 | Lumo Ambilight | Processing | Global brightness |
| 2 | Lumo Dynamics | Zero or restore | Dynamics |
| 3 | Lumo Immersion | Zero or restore | Immersion |

Name the three lights in the controller. Exclude the last two from whole-home
light groups if those groups should leave tuning alone. Restore uses the last
nonzero value seen in this process, defaulting to 100%. Immersion still needs
Flashes enabled in Lumo. Absolute level commands apply immediately. Continuous
dimming and timed transitions are unsupported. The controller can send a
combined brightness and power command to turn on processing.

## Music Assistant and automatic standby (experimental)

1. Open the source selector in the header and choose **Source settings…**. Select **Music** to stop video capture, **Auto** to prioritize music or **Hybrid** to modulate video lighting with music. **Video** disables Sendspin.
2. Enter the private IPv4 address of the Music Assistant host without a port. Use a trusted LAN only. This experimental client opens an unencrypted legacy WebSocket on port 8927, with no pairing or API token. Leave the server's security policy intact if it refuses legacy connections.
3. Choose **Smooth** for gradual color changes, **Spectrum** to map low to high frequencies from left to right, or **Pulse** for beat and peak accents. Pulse respects Flashes and can produce rapid flashes. Avoid Pulse if sensitive to flashing lights.
4. Enable **Automatic standby** if desired and click **Apply source**. Leave Processing on. In Music Assistant group **Lumo Room** with a playing Sendspin player. On WiiM Amp Ultra enable Squeezelite in WiiM Home and add Squeezelite player support in Music Assistant. Use playback through Music Assistant. Direct streaming to the amplifier can bypass the visualizer.
5. Check the header for Music, Hybrid or Standby. The 3D room and assigned outputs follow the same lighting engine. Configured hardware can respond immediately. Use an empty configuration to test virtual lights only.

Standby leaves the requested switch on and stops lighting ticks until eligible input returns. Manual Off disables wake. Silent samples and fresh black frames count as signals. A running test pattern keeps video available in Auto and Hybrid. See [input selection and limitations](docs/MUSIC.md). The normal service needs no Node probe. Only run one Lumo Room instance per server because this experiment uses a fixed client ID.

### Music Assistant experiments

Run the [standby model](tests/standby.rs) with a deterministic clock. It exercises the proposed policy separately from the service.

```sh
cargo test --locked --test standby
```

On a trusted LAN with Node.js 22.16 or later, substitute the Music Assistant host for the example private address. The optional duration is in seconds (1–180, default 10).

```sh
node scripts/sendspin-probe.mjs 192.168.1.42 90
```

For manual grouping, replace the duration with `--watch`. The probe waits up to 10 seconds for role negotiation, then stays connected and retries transport failures. Stop it with Ctrl+C before starting another instance.

```sh
node scripts/sendspin-probe.mjs 192.168.1.42 --watch
```

This temporary diagnostic uses an unencrypted Sendspin WebSocket on port 8927. It advertises Lumo Probe as a visualizer. Join it to an active Sendspin audio group in Music Assistant during the run. The script prints role negotiation, stream transitions and aggregate binary message counts. A successful handshake alone does not confirm playback. The probe does not control playback, render lights or synchronize clocks. It needs no API token. Leave server security settings unchanged if the server refuses this connection.

## Music Studio

Choose a **Preset**, click a color swatch and use **Apply scene**. **Change on each track** can vary the preset, colors or both. Leave it off for a fixed combination. Expand **Speakers** for placement and **Advanced** for individual layers.

Open [Music Studio](http://127.0.0.1:8080/#music). **Demo** previews two point lights, two 120-LED strips, a 16 × 12 matrix and nine panels. **Test** uses your room with a synthetic 120 BPM signal. Select a speaker, drag its XYZ handles or enter its position in metres. **Apply scene** saves the layers and your room's speakers and selects Studio as the music effect. Choose Music, Auto or Hybrid in Source settings and group Lumo Room in Music Assistant. **Live** shows the actual output. Previewing a draft leaves the active scene running. See [layers and speaker waves](docs/MUSIC.md#music-studio).

To check all presets against a local test instance with default lighting and no password, run the following command from the repository root. Replace 8080 with the active port. This does not save settings or send hardware commands.

```sh
node --experimental-strip-types scripts/studio-smoke.mjs 8080
```
