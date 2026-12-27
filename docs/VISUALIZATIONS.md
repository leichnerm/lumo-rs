# Room lighting for movies and music

**Design proposal, December 2026.** The current controls and behavior are documented in [Music Assistant and standby](MUSIC.md) and [Lighting](LIGHTING.md). The experiments below ran in a separate copy. The working tree now preserves stillness until Vision resets history, holds moving highlights for 1.25 frame intervals up to 250 ms before fading, removes the Studio smoothing cap and simplifies Live. The findings below describe the original baseline. The first implementation includes separate movie and music style choices, a shared two-stop music palette, Halo, Flow, music Echo and a 1.2 s Auto gap hold. Live and Matter recall separate brightness and dynamics levels. Auto parks Vision during music. Music also supports Aurora, Stage and the basic Spectrum relief. Live includes [per-track selection](MUSIC.md#automatic-selection-in-live) with a 15-second window. Live also supports favorites, animated examples, movie Aurora and four Spectrum layouts. See [lighting](LIGHTING.md) and [music controls](MUSIC.md#favorites-and-movement) for the implemented behavior. The remaining changes below are proposals.

## Two independent activities

In the reference room, the viewer either watches a movie or listens to music. Lumo Streamer delivers TV images at **5–7 FPS most of the time, up to 10 FPS**. Movie sound reaches the audio system outside Music Assistant. Music Assistant supplies visualization features when the listener plays music on the WiiM Amp Ultra with Lumo Room in the group. No common clock or relationship between these two streams can be assumed.

**To use the current build**, select **Auto** in Source settings, configure the actual TV stream and Music Assistant, enable **Automatic standby** and leave Processing on. Follow the [grouping instructions](../README.md#music-assistant-and-automatic-standby-experimental). Auto already prioritizes active music. Select Video or Music explicitly if the room should ignore the other input. A continuously running demo will keep Auto awake. Hybrid is unnecessary here.

**Proposed default experience.** Configure the sources once. Remember a separate look for each activity. Return to that look automatically without changing the saved room, moving speakers or rewriting settings on each switch.

| Activity | Driver | Suggested starting look |
| --- | --- | --- |
| Movie | Screen colors, brightness, contrast and changes over time | Halo, Screen palette, low intensity, flashes off |
| Music | Timed Sendspin features from the selected group | Flow or automatic style, automatic palette, moderate intensity, flashes off |
| Idle | No eligible stream | Fade out and park processing |

Movies must look complete with Music Assistant disconnected. A bright explosion can produce a soft local expansion from the corresponding screen region. A sunset can fill the side walls with warm gradients. Dialogue and credits should stay calm. A visual change does not establish a soundtrack beat. Accurate reactions to a film score would require a separate synchronized source of audio features from the TV playback path. That is optional future work.

### Automatic selection and handoff

The [current coordinator](../src/lighting/music.rs) distinguishes requested power from effective processing. Preserve that boundary. Only one activity drives the room in Auto. Show the effective selection and a short reason in Live, such as “Music · grouped playback” or “Movie · TV stream”.

| Situation in Auto | Proposed response |
| --- | --- |
| Fresh TV frames and no active music | Use Movie, including on black or still frames |
| First due periodic music sample in the active group | Select Music even if the TV shows artwork, a menu or video |
| Music continues, TV starts or stops | Stay in Music. Ignore TV colors and changes |
| Short seek, reconnect or track gap | Clear invalid events, let the last music accents decay and hold the background briefly |
| Music resumes during the hold | Stay in Music without a visible excursion to Movie |
| Music ends and TV frames continue | After the short hold, take a fresh frame, restore Movie and fade from the displayed light |
| Last eligible input disappears | Follow automatic standby policy. Fade once and park |
| Manual Off | Cancel pending transitions, stop processing and block automatic wake until On |

Use due, advancing loudness or spectrum timestamps to establish music activity. A socket, metadata, beat, future sample or peak alone cannot claim the room. Periodic samples representing silence still count. Playback outside the grouped Music Assistant path can be invisible to Lumo.

Start by testing a **1–2 s handoff hold** when switching back to available video after a confirmed music interruption. Count existing stale-sample time toward that hold. Avoid stacking timeouts or delaying standby when both inputs are gone. Use a short crossfade from the last rendered colors to the new target. Drop old beats, motion tracks and queued effects at an activity change. Never apply a stale TV image, replay a beat or release and reacquire all devices during a direct handoff.

**Limit of automatic detection.** A TV that continues streaming a menu, screensaver or black frames looks active to Lumo. A long pause and the end of a listening session can also look identical. Preserve valid dark scenes. If this matters in practice, use a TV playback or power indication when available, or select Music explicitly for the session. A power indication alone cannot distinguish a menu from a film. Prefer an explicit user choice over guesses from pixel brightness.

### Processing while idle

Music-only mode stops video capture. The current Auto path keeps the network listener and lightweight stream freshness checks alive during Music, suspends unnecessary image analysis and resumes on a fresh current-generation frame. Processed previews also pause. Use Video mode for uninterrupted calibration. Keep the Sendspin connection ready during Movie without evaluating music effects.

Preserve [power semantics](MUSIC.md#power-and-signal-detection). The existing freshness window is 2 s and the final drain is 500 ms. In Standby stop the 60 Hz render timer, effect updates and idle analysis. Retain the minimum wake listeners and configured device release or refresh policies. Manual Off always wins. The browser never drives timing.

For backward compatibility, keep Hybrid available as an advanced option for installations with related sources. A future synchronized mix could use screen colors and baseline brightness, with audio shaping local texture, speed and accents. Avoid multiplying the brightness of the whole room by every audio peak. Exclude Hybrid from automatic selection in this room.

## What the current engine gets wrong

- [Temporal analysis](../src/vision/temporal.rs) breaks the still-image reference after 150 ms. At 5 and 6 FPS even a perfectly static frame repeatedly loses its reference. [Strip textures](../src/lighting/strip.rs) default to 0.3 each for noise, shimmer and waves when enabled.
- [Regional tracking](../src/vision/highlights.rs) accepts gaps of 120 ms, or 150 ms for isolated regions. Optional [optical flow](../src/vision/flow.rs) uses a 120 ms limit. [Vision history](../src/vision/mod.rs) resets after 250 ms. A dropped frame can exceed that at ordinary streamer rates.
- A [moving highlight](../src/lighting/effects.rs) fades to zero in 120 ms while still on screen. Every new observation can restart its brightness. The strongest candidate can also change abruptly. At low cadence, tracking may fail before an accent appears at all.
- Cinematic and Vibrant select a dominant palette entry with a small preference for the previous winner. Similar support for two colors can still cause a switch. Base color smoothing does not protect every additive accent or texture.
- [Studio](../src/lighting/mod.rs) caps the smoothing time constant at 55 ms for positive Dynamics. Many settings have identical output. Some [effects](../src/lighting/studio.rs) feed raw bass directly into spatial phase, so a change in energy can move an entire pattern instantly.
- The [ten recipes](../frontend/src/scenes.json) combine unrelated motions. Electronic combines a room wave, panel bloom, particles, radial spectrum and point pulses over a background. Selecting a genre gives little indication of what will move. The [initial track selector](../src/music/tracks.rs) bases the entire song on a three-second opening window.

## Evidence from synthetic experiments

These are software brightness measurements from isolated Rust tests on macOS with a simulated clock, default build features, no browser, network source or physical output. They measure image stability, not CPU performance, real device latency or perceived brightness. The temporary probes have yet to become regression tests.

### Still image

Feed identical 160 × 90 gray frames (all channels 160) for six seconds to a default room reduced to one 60-pixel addressable strip at 25 mm spacing. Render at 60 Hz. For each pixel take maximum minus minimum brightness over the final 180 ticks. Report the middle sorted range (index 30 of 60) in percentage points of full scale. The variable sequence cycles through gaps of 144, 167, 180, 155 and 200 ms. Change only the still-reference gap limit from 150 to 250 ms.

| Video cadence | Current range, pp | Trial range, pp |
| --- | ---: | ---: |
| 5 FPS | 12.436 | 0.002 |
| 6 FPS | 12.436 | 0.002 |
| 7 FPS | 0.002 | 0.002 |
| 10 FPS | 0.002 | 0.002 |
| Variable 5–7 FPS | 12.436 | 0.002 |

The worst pixel reached 21.969 pp at 5, 6 and variable FPS. The isolated threshold change restored stillness in this fixture. A fixed 250 ms threshold alone will still fail across longer gaps.

### Motion

With the 640 × 360 Comet fixture at 30 FPS, 60 Hz rendering and full Immersion, the right lamp passed through 40.00%, 35.24%, 40.24% and 35.48% over four ticks. A 50 ms hold gave 40.00%, 40.05%, 40.24% and 40.30%. This hold is too short for the reference TV.

At 5, 6 and variable 5–7 FPS the regional tracker detected no sustained rightward motion in the 1.6 s trial. Extending the isolated match window to 235 ms and holding highlights for 210 ms restored some matches, but the right lamp still showed four to five accent changes above 5 pp per run. Longer matching windows alone cannot recover the missing path.

### Music

Use a synthetic 120 BPM envelope sampled at 20 Hz with the same level in all 32 bands, explicit beats, the Glacier palette and a 60 Hz render clock. After two seconds of warmup, compare successive brightness values on the right point light over 600 ticks. At 10%, 50% and 80% Dynamics the original output was identical for each preset. These are maximum single-tick changes at 50% Dynamics with and without the 55 ms cap.

| Preset | Current step, pp | Uncapped trial, pp |
| --- | ---: | ---: |
| Electronic | 9.13 | 1.28 |
| Minimal | 10.78 | 2.06 |
| Piano | 9.17 | 1.68 |
| Aurora | 10.61 | 2.04 |

The trial shows why the control feels ineffective. Applying slow smoothing to everything could delay a beat. Measure onset timing separately.

## Proposed lighting model

### Interpreting sparse video

Maintain the existing separation of source analysis, room rendering and hardware output. Use monotonic time throughout.

1. Estimate frame cadence and jitter from recent valid frame timestamps. Bound the estimate, ignore duplicates and reset history on source or geometry changes. Distinguish a late frame from a new scene and from actual signal loss.
2. Extract a stable spatial color map, luminance, contrast, active picture, palette and cut confidence. Prefer broad gradients and smoothly weighted colors when candidates compete. Retain reliable hue in deep shadows. Preserve spatial, edge, ambient, custom and fixed mappings.
3. Give local color and brightness the highest priority. Estimate broad directional shifts only with consistent evidence. Reduce isolated object effects as cadence or confidence falls. Suppress false motion on pans, subtitles, exposure ripple and cuts.
4. At 60 Hz, move from the current displayed state toward each new target using elapsed time. At 5 FPS this gives about 12 lighting updates per observation. Do not wait for a future frame or invent missing object paths. On a cut, speed up the transition within a bounded brightness step.
5. Smooth hue, brightness and local accent envelopes separately. Hold a valid observation long enough to span typical frame gaps, then release gently as confidence falls. Fade texture in and out. Freeze decorative motion in a still movie. Keep a separate optional artistic mode for deliberate drift.
6. Apply master brightness once, respect fixed lights, floors, gain, flash suppression and output limits. Limit rapid reversals and large changes in the final composite. Preserve timing of intentional accents. Prevent overlapping waves from driving the entire room to white.

### Starting values for evaluation

These are proposals, independent of the measurements above. Tune against delays at the physical lamps.

| Control | Initial range |
| --- | --- |
| Lighting clock | Existing 60 Hz |
| Base color smoothing | 250–500 ms |
| Brightness attack | 120–250 ms |
| Brightness release | 350–700 ms |
| Observation hold | 1–1.5 estimated frame intervals with a bounded stale limit |
| Palette change | 3–8 s |
| Style change | 2–5 s |

### One room, one motion

Evaluate one continuous field of color and light in physical room coordinates. Use a stable background, one recognizable motion and a limited local accent. A speaker wave travels in meters across fixture boundaries. Preserve the existing coordinate conversion between TV-relative lights and room-relative speakers. Use physical LED positions independently of wiring order.

| Fixture | Interpretation |
| --- | --- |
| Point lamp or shared-color fixture | Spatial average over a broad area, slower envelope and limited accents |
| Addressable strip | Continuous gradients, passing fronts and long tails along the installed geometry |
| Matrix | Two-dimensional fields, ribbons, spectral contours and optional fine detail |
| Panel assembly | One coherent color per tile, adjacent propagation or sampling at tile centers |

Respect fixed tints and mappings. Keep provider cadence, color conversion and transport outside the engine. A 60 Hz software clock does not guarantee 60 physical updates per second.

## Styles by visible behavior

| Style | Source | Visual behavior |
| --- | --- | --- |
| Halo | Movie or Music | Extend screen edges into a quiet room wash. In Music follow longer phrases with restrained changes |
| Flow | Movie or Music | Move broad connected gradients across the room. Screen changes bias direction, musical energy changes speed smoothly |
| Echo | Music | Send a soft front with a long tail from each configured speaker on selected strong beats. Fall back to the TV center. Merge crossings and skip beats when crowded |
| Spectrum | Music | Draw a smoothed relief with decaying peaks. Offer classic, mirrored, radial and waterfall variants under one style. Lamps carry the background |
| Aurora | Movie or Music | Bend broad translucent ribbons across surfaces. Use picture gradients in Movie, bass for scale, mids for motion and highs for detail in Music |
| Stage | Music | Alternate sides, spread from the center, sweep front to back or rotate around the room. Change choreography over several bars with reliable timing. Flashes default off |

Motion must remain recognizable when changing palettes or removing a fixture type. Speaker positions belong to Room and are shared across styles. Separate soft beat waves from high-contrast flash permission. Preserve existing explicit flash restrictions during migration.

## Color independent of style

Offer Auto, Screen, Album, Palette and Custom. In Movie, Auto follows the picture. In Music, prefer usable track colors when available, otherwise choose a favorite palette consistent with the music. Hide unavailable sources or explain the fallback. Never color a movie from stale album metadata.

The [Sendspin color role, section 20](https://www.sendspin-audio.com/spec/1.0.0-rc2/) can provide primary and accent colors. Verify support on the target server before relying on it. Use 4–6 coordinated stops per palette including shadows, body colors and highlights. Interpolate perceptually in Oklab or Oklch with gamut handling. Keep brightness independent and crossfade palette changes.

| Palette | Direction |
| --- | --- |
| Ember | Deep red, orange and gold |
| Lagoon | Blue, turquoise and sea green |
| Aurora | Green, cyan and violet |
| Neon | Violet, pink and electric blue |
| Sunset | Purple, coral and orange |
| Arctic | Blue, ice and soft white |
| Forest | Pine, moss and yellow-green |
| Velvet | Plum, rose and crimson |
| Candle | Warm brown, amber and cream |
| Mono | One chosen hue across several lightness levels |

## Automatic music selection

Keep the four track-change choices **Off**, **Style only**, **Colors only** and **Both**. Respect favorites and manual locks. Use the existing local track fingerprint and scheduled presentation time. Preserve the choice across seek, pause and repeated metadata. Without usable titles, fall back to stream starts and disclose that gapless songs may share a look.

Analyze relative energy, bass share, spectral balance, onset density, rhythmic regularity, dynamics and tempo confidence. Normalize against recent history and account for the logarithmic Sendspin level scale. Start immediately with a saved or calm look. Evaluate a proposed 15–30 s window of useful material, then settle on one style. Avoid repeated selection changes during a quiet intro. Choose an alternate within the allowed set when appropriate. Keep the result explainable in Live.

| Musical evidence | First choice | Alternative |
| --- | --- | --- |
| Quiet, weak rhythm | Halo | Aurora |
| Sustained melodic texture | Aurora | Flow |
| Moderate, regular rhythm | Flow | Echo |
| Strong, steady bass | Echo | Spectrum |
| High activity and reliable beat | Stage | Spectrum |
| Low confidence | Flow | Halo |

[Sendspin section 19](https://www.sendspin-audio.com/spec/1.0.0-rc2/) distinguishes rhythmic beats from transient peaks. Earlier local playback produced peaks without explicit beats. Prefer confirmed beats, otherwise estimate regularity from bass onsets. Use isolated peaks for subtle detail. Suppress rhythmic choreography when confidence is low. Change continuous motion speed without jumping its phase.

Within one Echo track, a quiet intro can carry a slow gradient, early percussion can introduce narrow waves, a buildup can widen them, a strong section can reach the rear wall and a break can return to the background. Keep the selected style through the song.

## Daily controls

Put everyday operation on Live. Keep source setup, calibration and fixture placement out of the daily workflow.

- **Source** offers Auto, Movie and Music. Movie maps to the existing Video input. Show the effective activity while Auto is selected.
- **Style** offers a small animated preview of compatible choices. Auto in Music selects by track. In Movie use Halo as the initial look.
- **Color** shows the current palette and swatches. Keep style and color independently lockable.
- **Brightness** sets the master level. **Intensity** controls motion, contrast and detail within that level. Lower intensity should remain visibly calmer across the whole range.
- **Automatic standby** remains independent of source selection. Keep the requested power switch distinct from Standby.
- **Advanced** holds smoothing, saturation, floor, flash permission, favorites, per-track behavior and per-device overrides. Keep the layer editor available as Expert Studio for existing custom scenes.

Preserve existing saved configurations, device assignments, speaker coordinates, Matter controls and API semantics. Introduce the new profiles explicitly. Never silently replace a saved custom layer stack. Test previews must stay virtual and leave live devices alone.

## Reference designs

- [Philips Hue Sync](https://www.philips-hue.com/en-us/explore-hue/works-with/spotify) separates style, intensity and palette choice.
- [Music Assistant Hue Lights Sync](https://www.music-assistant.io/plugins/hue-entertainment/) offers a small style set and adapts to available beat information.
- [LedFx](https://docs.ledfx.app/en/latest/developer/melbanks.html) filters frequency bands and separates continuous signals from events.
- [WLED Audio Reactive](https://kno.wled.ge/advanced/audio-reactive/) illustrates palette reuse across effects.
- [HyperHDR](https://github.com/awawa-dev/HyperHDR) emphasizes smoothing, precision and flicker suppression.

## Delivery and verification

1. **Stability.** Turn the experiments into deterministic regression tests. Cover 5, 6, 7, 10 and 30 FPS, variable gaps, a dropped frame, still gray, slow pans, a moving highlight, subtitles, rapid cuts and dark scenes. Track per-pixel range, maximum step, reversals, color change and response delay. Compare quiet and intentional movement separately.
2. **Room rendering and source selection.** Implement Halo, Flow and Echo, independent palettes and clean handoff. Test with simulated time, including a TV that keeps sending frames, music gaps, stale events, manual overrides, explicit Off, standby and wake. Verify that unnecessary processing stops with the browser closed.
3. **Live controls.** Validate separate remembered looks, preview isolation, migration, phone and desktop layouts and shared controls.
4. **Additional styles and automation.** Add Spectrum, Aurora and Stage. Check track boundaries, quiet intros, missing beats, absent metadata, color fallback and favorites.

**Pending physical checks on NixOS** include Lumo Streamer at its observed cadence, Music Assistant and WiiM Amp Ultra. Verify actual TV behavior at standby, menu and playback, switching during track changes, output timing on lamps and addressable devices, dark-scene stability, idle CPU and wake latency. For performance changes compare release builds on the same input and record host, source, client load, sample count, latency percentiles and drops. Keep frames, credentials and track details out of logs.
