# Music Assistant and automatic standby

Experimental implementation. See [setup](../README.md#music-assistant-and-automatic-standby-experimental). Both are opt-in. Existing installations keep Video, manual processing control and the current startup behavior. Automatic standby also works with video alone.

## Choosing the input

For a TV whose movie audio bypasses Music Assistant, use **Auto** with **Automatic standby** to switch between independent video and grouped music playback. See the [movie and music lighting proposal](VISUALIZATIONS.md) for separate looks and planned handoff improvements.

Keep one configured video source and follow at most one Sendspin group. Select the input mode independently of **Automatic standby**. The table shows what drives lighting when processing is requested and automatic standby is enabled.

| Mode | Video only | Music only | Both present | Neither |
| --- | --- | --- | --- | --- |
| Video | Video | Standby | Video | Standby |
| Music | Standby | Music | Music | Standby |
| Auto | Video | Music | Music | Standby |
| Hybrid | Video | Music | Video colors with musical accents | Standby |

Auto gives music priority. When a music feed clears on a connected session while valid video remains, Auto keeps the last periodic features for up to 1.2 seconds from their sample timestamp. This bridges brief track gaps without injecting old beat or peak events. A missing video signal, manual Off, disconnect or a changed session cancels the hold. The normal two-second freshness timeout still applies to stalled streams. See [Live styles](../README.md#movie-and-music-styles). Hybrid uses music colors when video disappears. Switch directly between eligible inputs without releasing devices or toggling power. Music stops video capture. Hybrid keeps both pipelines running. Auto keeps capture active and checks the latest frame generation and age while music is playing. It suspends image analysis, clears the analyzed scene and stops producing processed previews. When music releases the room, Vision starts with clean temporal history and the latest available frame. Normal freshness checks apply. Raw video capture and explicitly requested raw previews can still consume resources. Use Video mode for calibration. Ignore disabled inputs entirely. With automatic standby disabled, preserve manual control and normal input loss handling.

## Remembered levels

Live and Matter use the same profile. Music mode always uses music levels. Auto selects them while music owns the room, including a short handoff hold. Video, Hybrid and idle Auto use the movie levels. The heading in Live follows the edited profile. A slider gesture keeps its original destination until saved. Music Studio test renders also use music levels.

The API keeps `lighting.brightness` and `lighting.dynamics` as movie values. Optional `lighting.musicLevels` contains both `brightness` and `dynamics` in the range 0–1. Missing or null means inherit the movie values. The first level edit in Live or Matter saves a complete music pair, preserving the inactive profile. A source change publishes current levels to smart home subscribers without writing settings. Individual lamp overrides and flash permissions still apply.

## Power and signal detection

Keep the user's running request separate from effective processing. A backend coordinator owns transitions and monotonic deadlines. It listens to input events, configuration, shutdown and power commands independently of the browser. The lighting task waits on changes while parked.

| State | Requested | Processing | Behavior |
| --- | --- | --- | --- |
| Off | No | Off | Stop input monitoring and rendering. Only an explicit On can rearm this session. |
| Standby | Yes | Off | Wait for fresh eligible input. Start here when armed without a signal. |
| Active | Yes | On | Process the selected inputs and publish lighting. |
| Draining | Yes | On | Fade after the last input is lost, then enter Standby. |

Manual Off from the UI, API or Matter wins in every state, cancels deadlines and clears pending events immediately. On reapplies the saved policy. Keep `PUT /api/running` and Matter power tied to requested state. Never write configuration or send a manual Off command on idle. Expose `processingActive`, `powerState`, `musicConnection`, `musicActive` and `videoActive` in status and WebSocket snapshots.

Initial timing settings are provisional.

- **Video** wakes on the first analyzed frame of the current source generation. Expire after 2 seconds without a new frame, or immediately on confirmed disconnect or non-looping EOF. Keep the existing final-frame hold when automation is disabled. A looping clip or running test pattern stays active. Black and unchanged frames count. An open socket, registration, duplicate packet or cached preview does not.
- **Music** wakes at the first due periodic visualizer sample during playback. Expire on pause, stream end, group departure, disconnect or 2 seconds without advancing periodic samples. Silent samples count. Missing beats, album colors, future buffered samples and connection keepalives cannot determine activity. On seek, discard invalidated samples and reset event history.
- **Last input lost** starts a 500 ms fade to zero including Fixed lights, bypassing brightness floors. If a valid input returns during the fade, resume from the current level. Never extend the deadline on repeated loss notifications. A remaining eligible input takes over immediately.

Treat these deadlines as power policy only. Existing stale-frame and flash safeguards still apply during the grace period. Reject late events from previous sessions after Off, source replacement or reconnect.

## Idle resource use

Publish one terminal off snapshot, black out device screens and apply the existing provider stop policies. Release Hue and close Yeelight sessions. WLED Restore releases streaming. Hold and Blackout can still require network refreshes independent of the engine. Physical lamps may retain or restore a previous state.

Park the 60 Hz lighting timer. Vision and preview encoders remain driven by frames and settings changes. Clear stale frames, pulses and pending presentation deadlines. Keep controls, status and configured wake paths available. Browser subscriptions never wake processing.

| Input | Wake mechanism while armed |
| --- | --- |
| Lumo UDP | Incoming packets wake the receiver immediately. After 250 ms without a new frame and no pending assembly, poll for cancellation every 100 ms. During a stream use 5 ms timeouts and retain the 30 ms repair deadline. |
| HyperHDR TCP | The listener accepts and validates incoming frames. |
| Camera | Retry an unavailable device with bounded backoff. A camera delivering fresh frames remains active even when the TV is off. |
| File and demo | Start on explicit selection or replay. At EOF wait for replay or source change. |
| Sendspin | Maintain the session and clock sync, retry after five seconds and schedule the next due sample. |

This detects stream availability. A TV that keeps sending black frames needs a separate power indication to distinguish standby from a dark scene. No image or sound threshold is assumed.

## Music Assistant integration

Follow the [Hue Lights Sync reference](https://www.music-assistant.io/plugins/hue-entertainment/) with a native [Sendspin visualizer](https://www.sendspin-audio.com/spec/1.0.0-rc2/). Join the Lumo visualizer to a compatible audio player or group in Music Assistant. Lumo owns the hardware sessions. Avoid running another Hue sync client against the same bridge.

The Rust client uses tokio-tungstenite in legacy mode. It requests 32 logarithmic spectrum bins, loudness, beat and peak at up to 20 Hz for periodic data. It decodes big-endian samples, uses a local palette and maps server timestamps to the monotonic clock using a midpoint estimate refreshed every two seconds. This is an experimental clock estimate. Drift filtering, pairing, multiple rooms, album colors and physical output delay calibration remain open.

The client advertises 4096 bytes of buffering. It queues up to 256 samples within five seconds of the playhead, rejects samples over 250 ms late and clears invalidated data on seek. Only due periodic samples wake processing. Pulse uses a decaying envelope from beat or peak events. Spectrum maps frequency by horizontal room position. Hybrid changes brightness while retaining video colors. Fixed mappings retain their color.

## Verification

Use a fake clock and synthetic frames and features. Cover every table cell, exact expiry boundaries, short gaps, simultaneous loss, recovery mid-fade, stale events, manual Off during wake and reconnect with the browser closed. Assert that Vision, preview encode and lighting tick counters stop advancing in Standby. Verify a fresh signal restarts only the required workers without replaying old colors.

Separately test real MA grouping, pause, seek and restart, TV standby and wake, camera unplug and provider release. Measure idle CPU, wake latency and physical audio-to-light timing before tuning deadlines.

## Music Studio

**Preset** changes motion while retaining the first layer’s colors. The ten named swatches recolor all layers together. **Change on each track** defaults to Off. Preset only uses the first saved layer’s palette, Colors only keeps the exact layer stack, and Preset and colors replaces both at runtime. The saved scene and speaker coordinates remain intact. Test and Demo preview the starting scene. Live reports the current selection.

Lumo requests the optional [Sendspin metadata role](https://www.sendspin-audio.com/spec/1.0.0-rc2/). On presentation of each sample it checks for a due metadata change. Only a session-local fingerprint of title, artist, album and track number is retained. Identical metadata across seeks, pause and repeat counts as one song. Without a title, detection falls back to stream starts. Continuous playback without track metadata can therefore keep one look across songs. Reconnection starts a new analysis.

The Studio heuristic averages energy and the lowest eight and highest eleven spectrum bins over a three-second window from the first non-silent sample. The previous choice stays visible during analysis. A loud bass-heavy opening favors Electronic with Ember, a soft bright opening favors Piano with Frost. Each category has an alternate to avoid consecutive repeats. The choice holds for the rest of the track and works with the browser closed. Thresholds are provisional. A quiet intro may determine the entire scene.

Studio is an optional music effect. The Rust engine evaluates layers at the lighting tick using the latest due Sendspin features. It exposes the 32 bands, normalized energy, recent beat ages in seconds and a nullable tempo estimate in the music field of the lights response. No audio recording or microphone is required.

### Placing sound sources

In **Test**, select a cabinet in the 3D view or use the speaker list. Drag the handles or enter XYZ in metres from the front left floor corner, with Y pointing up and Z into the room. Positions are independent of TV placement. Move speakers inside the new bounds before shrinking the room. Save up to eight named speakers using **Apply scene**. These are geometric origins, with no network identity or playback controls.

**Shockwave** emits a spherical front from each speaker on the same beat. With no speakers it uses the TV centre. Each pixel receives a contribution after its Euclidean distance divided by the speed. Overlapping contributions use the strongest current envelope. A speed of 1× means 3 m/s for visual effect. Decay is the exponential time constant after arrival. Studio shows guide rings for the first enabled Shockwave layer. The lights show the actual composition. The visualizer supplies one group signal, so left and right cabinets do not get independent audio channels.

Sendspin beats, rising low-band energy and strong peaks are candidate hits. A provisional 240 ms lockout suppresses duplicates. Tempo is the median of recent intervals when at least three agree within 12%. Silence can still carry a valid stream. The player retains at most 32 hits from the last 12 seconds and 96 spectrum samples. Very slow fronts may expire before reaching distant fixtures. The lighting engine drops this history when music becomes inactive. These are visual tuning defaults, not acoustic measurements.

### Layers and previews

Start with Electronic, Aurora, Nightclub, Cyberpunk, Fireplace, Deep Ocean, Live Stage, Minimal, Disco or Piano. A preset replaces draft layers. Applying persists one editable composition with up to 16 layers. Each layer has a two-color gradient, targeting by fixture family or selected light IDs, intensity, sensitivity and a blend mode. Add saturates the sum, Screen combines remaining headroom, Max keeps the strongest channels and Normal overlays the current color. Layers run from top to bottom. Speed, decay and sweep angle are effect-specific. Fixed mappings retain their saved colors. Hybrid with video uses the composition to modulate video brightness. Disable Flashes to suppress beat-driven pulses and wave fronts. Other moving patterns can still change brightness quickly.

| Geometry | Effects |
| --- | --- |
| Room | Background, Pulse, Shockwave, Orbit, Frequency Space, Music Rain, Directional Sweep |
| Strip | Bass Runner, Spectrum, Center Pulse, Particles, Liquid, Dual VU |
| Matrix | Equalizer, Ripple, Plasma, Galaxy, Waterfall, Fire, Radial Spectrum |
| Panels | Propagation, Lightning, Bloom, Frequency Map, Chase |

Strip effects use wiring order. Matrix effects account for serpentine rows. Propagation, Lightning and Bloom use shortest paths from the first tile across shared edges. Chase follows assembly order or the entered sequence of one-based tile numbers. Shared RGB and monochrome strips continue to aggregate per-pixel results.

**Live** follows the saved scene. **Test** and **Demo** explicitly request isolated synthetic frames from POST /api/studio/preview. They use the saved lighting controls and do not update power, playback, camera, hardware or the saved room. They approximate a frame without replaying the full smoothing and peak history. Demo uses temporary speakers and fixtures. Selection targets refer to the saved room. Use Test to check those bindings. Leaving Studio discards unapplied changes.

## Automatic selection in Live

The six room styles use a separate setting from Music Studio. Keep the saved look, vary only style, vary only colors or vary both. Lumo starts with the saved look and keeps the previous selection during subsequent analysis. Returning to manual control restores the saved settings. The local track fingerprint and stream-start fallback are shared with Studio.

Live accumulates 15 seconds of non-silent input, skipping duplicate samples and gaps longer than 250 ms. It weights energy and three frequency ranges by elapsed sample time. Explicit beats take priority when enough intervals are available. Otherwise the classifier estimates regularity from rising bass energy. Isolated peak messages cannot establish a rhythm. Regular bass favors Echo, fast energetic rhythms favor Stage and sustained sounds favor Aurora. Quiet or uncertain material favors Halo or Flow. A similar next track can use an alternate, including Spectrum. When flashes are disabled, automatic Echo falls back to Flow. Palette selection follows energy and spectral balance.

The decision holds until the next recognized track. The renderer blends outgoing and incoming colors and intensities over two seconds. Thresholds are provisional. A long quiet introduction can influence the whole song. Short tracks may finish before a choice is made.

### Favorites and movement

In Live, **Favorites** restricts each automatic choice separately. A single favorite pins that choice. With several favorites, Lumo prefers the suggested style or palette when available and rotates among allowed alternatives to avoid the previous selection. Empty lists accept all recommendations. Disabling flashes excludes Echo. Flow covers an Echo-only list while waves are unavailable. The stored manual choices and Studio layers stay intact.

The configuration keys are `lighting.favoriteStyles` (unique room effect IDs), `lighting.favoritePalettes` (unique names from the [catalog](../frontend/src/scenes.json)) and `lighting.spectrumLayout` (bars, mirror, radial or waterfall). Live Spectrum uses the ID `relief`. The ID `spectrum` retains Spectrum Classic. The gallery shows animated illustrations using the starting colors and respects reduced motion. Opening it does not change settings. Selecting a style applies it immediately.

A short energy envelope and a seven-second average adjust the strength of spatial detail as the track builds or quiets. This is continuous level tracking. It does not identify song sections. Spectrum samples the local matrix plane after serpentine correction. Panel positions are normalized across the assembly, independent of tile order. A line of panels behaves like a strip. Mirrored puts bass at the center. Radial uses angle for frequency and radius for height on surfaces. Waterfall moves recent spectrum history across a surface or recent mean band energy along a line. Point lamps carry the background.
