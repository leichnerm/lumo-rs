# Lighting engine

The engine transforms a [SceneState](VISION.md), room geometry, settings and elapsed time into desired light states. Browser rendering and device capabilities are downstream. The virtual room supports RGB points, straight LED strips and addressable RGB matrices.

## Room coordinates

Use meters with the origin at the TV center. Looking at the TV, +X points right, +Y up, +Z toward the room. Keep wall and floor offsets explicit so a lamp behind the screen can have negative Z. Store the TV center relative to the room for boundary validation. Derive screen width W and height H from diagonal d in inches and aspect a = 16/9.

```text
H = 0.0254 * d / sqrt(1 + a²)
W = a * H
u = clamp(0.5 + x / W, 0, 1)
v = clamp(0.5 - y / H, 0, 1)
```

The upper left screen corner maps to (0,0). Z changes the sampling footprint. It does not change screen orientation. The editor camera never changes the mapping.

## ColorMapping

| Strategy | Proposed normalized weights |
| --- | --- |
| Spatial | Gaussian centered on (u,v). Increase radius with distance from the TV plane. |
| Edge | Project to the nearest screen edge, then sample a narrow band around that point. Use a deterministic tie break. |
| Ambient | Weight all active cells by represented area. |
| Custom | Use overlap with a user-drawn normalized rectangle. Reject empty regions. |
| Fixed | Use a selected constant sRGB color independent of scene and flashes. Honor brightness controls and service off. |

For Spatial, an initial model in meters is radius = baseRadius + spread × abs(z). For each cell center compute squared distance D² using W and H. Set raw weight to exp(−D² / (2 × radius²)). Enforce a positive minimum radius. Normalize weights to sum to one. Fall back to the nearest cell if the sum underflows. Cache maps until grid, TV, strategy, footprint or light position changes.

Blend the normalized local map with the ambient map using the configured ambient fraction. A proposed depth adjustment increases this fraction gradually for distant lights while retaining side bias. Allow a per-light override. Inspector visualizes the same effective weights the engine uses. Fixed has no sampling map.

## From samples to light

1. Resolve global controls and explicit light overrides. Clearing an override resumes inheritance. Separate RGB chromaticity from intensity to avoid applying brightness twice.
2. **Natural** computes a weighted linear RGB mean. **Cinematic** ranks palette colors by weighted local support and favors the previous winner near ties. Use local luminance for intensity. **Vibrant** increases chroma from the Cinematic result while fitting the output gamut.
3. Apply saturation and channel correction. Use Oklab for perceptual interpolation. Reduce out-of-gamut chroma before final clipping. Convert to sRGB at display boundaries.
4. Calculate intensity from weighted scene luminance. Proposed base output is master brightness × lamp gain × max(floor, scene intensity), clamped to [0,1]. Zero master brightness stays dark. At low signal retain the last reliable hue. Use neutral white before the first reliable sample.
5. Smooth the base target, then apply a separately timed flash envelope. Respect the configured peak limit. Manual off and lost input take priority over the floor and effects.

## Timing

Use monotonic elapsed seconds dt. For a time constant tau, interpolate with alpha = 1 − exp(−dt / tau). For tau = 0 snap to target. Choose separate attack and release constants based on intensity direction. Interpolate the color in Oklab. The same transition should yield equivalent results at 30 and 60 Hz.

Proposed initial response curve, with interpolation between anchors

| Dynamics | Base time constant | Intent |
| --- | --- | --- |
| 0% | 2 s | Slow washes |
| 25% | 800 ms | Relaxed |
| 50% | 300 ms | Smooth |
| 75% | 90 ms | Responsive |
| 100% | 0 ms | Follow the latest sample |

Expose attack, release, cut response and flash sensitivity as advanced overrides. A cut may shorten the base transition without triggering a flash. Use event IDs to avoid retriggering on repeated engine ticks. Combine global and spatially weighted local scores by maximum so the same pulse is counted once. Apply configurable attack, decay, sensitivity and peak gain. Disabling flashes clears the envelope immediately. The base path continues to track the picture.

## Boundaries and checks

The virtual sink receives stable light ID, display color, brightness, event intensity, scene ID and timestamp. Device adapters project the same output to physical channels. Hue multiplies each display RGB component by brightness before quantizing to unsigned 16-bit values. Yeelight sends packed 24-bit RGB and rounded brightness percent including device gain. Zero brightness or black sends a power-off command. A point has one sample location. Each LED on a strip or matrix has its own sample location.

Test mirrored lamps on a split image, a light beyond each screen edge, a negative-Z lamp, a distant light, a fixed light through a flash, a zero-brightness master and overrides reset to global. Assert finite bounded output, normalized weights, independent per-light histories and no stale pulse after reconnect. Compare predicted weights with the editor heatmap.

## Configuration and output

Stage 4 uses measured scene luminance with a square-root curve for base intensity. Normalized sRGB is published separately from brightness. Spatial and Edge default to a depth-dependent ambient blend. Custom uses a rectangle in full rectified screen coordinates and falls back to ambient when the selected rectangle lies entirely within cropped bars. Its bounds use `[left, top, right, bottom]` in the range [0,1].

A point light can be edited by replacing the `room.lights` array through the revisioned config endpoint. For example, an entry could be:

```json
{
  "id": "tv-left",
  "name": "TV left",
  "position": [-0.65, 0.1, -0.05],
  "mapping": { "kind": "custom", "rect": [0, 0, 0.4, 1] },
  "overrides": { "dynamics": 0.85, "gain": 0.8 }
}
```

The other mapping kinds are `spatial`, `edge`, `ambient`, and `fixed`. Fixed takes `rgb` as three 8-bit sRGB channels. Supported overrides are `mode`, `gain`, `dynamics`, `saturation`, `floor`, `ambient`, `radius`, `rgbGains`, `flashSensitivity` and `flashes`. The radius sets the base sample radius in meters for Spatial and Edge before depth spread. RGB gains apply to linear channels. Omit a field or set it to `null` to inherit. The defaults apply to previously saved point lights. Global `lighting.response` holds optional base attack and release durations, cut response and flash sensitivity, attack, decay, gain and peak limit. Durations use seconds.

The engine skips missed 60 Hz ticks and retains one output snapshot. `GET /api/lights` includes the settings revision, Vision revision, source generation and sequence, service uptime, tick compute time and frame age. `GET /api/lights/{id}/weights` publishes row-major weights for the same scene coordinates, including the active crop and rectified size. During a drag, the editor posts a revision and a draft TV-relative position to the same route to obtain weights and the unsmoothed target. This changes neither settings nor lighting histories. The browser polls for visual feedback independently of the engine clock.

Explicit off clears the output and flash state on the next tick. A valid final video frame remains usable at EOF. Capture errors, reconnecting and stale streaming input fade the base with a 280 ms time constant and clear flash envelopes. A confirmed event is eligible for 250 ms, and a retained event from before loss is ignored on recovery.

## Experimental spatial effects

Select Confetti, Comet, Diagonal comet or Panorama in Camera, enable Flashes in Live, set Immersion above zero and save. Existing configurations default to zero. In Inspector, select Motion tracks to see bright regions, motion arrows, dashed exits and the background shift. The same detector processes every source.

Vision finds up to 48 connected bright regions in the corrected active picture, matches them by predicted position and color and estimates horizontal and vertical speed. A small bright region can trigger a sparkle after two consistent movements in a sparse scene. Dense texture requires longer motion confirmation and cannot start sparkles. See [motion tracking](VISION.md#experimental-motion-tracking). A consistent track can travel beyond any edge for up to 650 ms. Cuts and input discontinuities reset tracking. These are experimental heuristics. Dense bright backgrounds, fast pans, zoom and automatic exposure can cause missed events or false tracks.

Lighting projects sparkles by horizontal position and maps higher particles deeper into the room. A moving highlight crosses the front wall and continues along a side wall, ceiling or floor at an artistic speed. The strongest accent per light contributes color and brightness within the remaining flash limit. Fixed lights ignore accents. The lights API reports the added brightness as accent. The base sampling map describes the base layer only.

### Explosion and Firelight

Choose either pattern under Camera, then enable Flashes and raise Immersion in Live. Save settings. Explosion alternates sides. After a confirmed warm pulse, each lamp receives the wave according to its 3D distance from the origin projected onto the front wall at TV depth. The experimental speed is 8 m/s with a 40 ms rise, a 130 ms decay constant and distance attenuation. Waves expire one second after confirmation, so distant lights in large rooms may see no wave. The ordinary flash response can precede the wave.

Firelight uses changing warm regions to produce a softer local accent. Two flames in the demo vary out of phase. The input determines the rhythm. Fixed lights, custom bounds, brightness, flash sensitivity, Immersion and the flash limit apply to both effects. Inspector's Motion tracks map uses circles for wave origins and squares for flickering regions. Marker size represents strength.

### Still pictures

For Halo, Flow and Aurora, estimate cadence from successive distinct frame timestamps. Give each new interval 25% weight and reset on a source, analysis revision or picture geometry change or a gap above 250 ms. At estimated intervals of at least 80 ms, spread the expected exponential change of base brightness and Oklab color evenly across that interval. Start on the current tick. For a constant target this reaches the same endpoint as ordinary smoothing, then continues exponentially if the next frame is late. Cuts bypass the ramp. Classic, fixed lights and music keep their existing timing.

Movie Aurora follows each emitter’s natural sample and a second tint derived from the screen palette weighted by area. A shared, curved field in room coordinates blends the two tints and varies brightness above the floor. The field stops on still frames. Fixed lights bypass it. Movie Aurora requires no music input.

Hold base color and intensity targets within a [still interval](VISION.md#still-picture-detection). The engine continues smoothing toward those targets. A picture change, new settings or live lighting adjustment permits resampling immediately. Motion accents and flash envelopes remain independent. Inspect the active virtual output using [Light stability](PERFORMANCE.md#light-stability).

## Scene-driven texture

Addressable strips, matrices and panel assemblies with multiple emitters combine traveling waves, drifting patches, interpolated noise and brief glints. Local coordinates keep patterns independent of wiring order. A single hue varies in brightness above the floor. When the sampling region supports another palette color, the wave blends that color into the base target before smoothing. Flash and immersion contributions retain their own envelopes and take priority over added brightness.

Dynamics sets speed and contrast, including per-light overrides. The engine estimates scene activity from weighted frame-to-frame color changes and elapsed capture time, independently of flash detection. Activity rises quickly and decays gradually. Still picture stabilization returns the group to its ordinary base on a detected pause. Fixed lights, shared-color strips and points bypass texture.

Select an addressable device in Room and adjust **Pixel effects**. Noise, Shimmer and Color waves each default to 30%. Release a slider to save its value for the selection. Each 0% level skips that calculation. With all three at zero the device skips the texture clock and sampling. At 100% the stronger contrast can drive individual pixels to the brightness floor or the available brightness ceiling. The settings API accepts independent `overrides.noise`, `overrides.shimmer` and `overrides.waves` values from 0 to 1. Omitted or null levels use the defaults.

Texture requires Base colors, Firelight and waves and Flashes. Set Dynamics to zero to suppress texture on a single light. Immersion controls the separate scene accents. Texture tuning is provisional pending device review.

## Virtual LED strips

An optional `strip` object on a room light defines a straight line centered at `position`. Existing points omit it. Example settings for a 1.18 m span follow.

```json
{"mode":"addressable","count":60,"spacingMm":20,"yaw":0,"pitch":0,"tint":[255,255,255]}
```

Spacing is center to center in millimeters (0.1–1000). The room accepts up to 1024 LEDs total and 128 light objects. Yaw rotates from +X toward +Z (±180 degrees), pitch tilts toward +Y (±90 degrees). Both ends must fit. Index i starts at zero and lies (i − (count − 1)/2) spacings along this direction from the center.

Each LED runs the point mapping and effects with the same overrides and independent smoothing. The heatmap averages normalized maps. The light summary uses mean brightness and brightness-weighted linear RGB. In `addressable` mode the lights API also includes ordered `pixels` with per-LED sRGB and brightness. In `uniform` mode the whole strip uses the summary. In `monochrome` mode the strip uses the configured 8-bit sRGB tint and mean brightness. Stability metrics describe the summary.

## Virtual LED matrices

Add a `matrix` layout to a light's `strip` object to arrange the same independent RGB emitters in a rectangular grid. For example, a 5 × 3 panel with alternating row direction uses this configuration.

```json
{"mode":"addressable","count":15,"spacingMm":40,"yaw":0,"pitch":0,"matrix":{"columns":5,"rows":3,"serpentine":true,"tilt":0}}
```

Both dimensions must be positive integers and their product must equal `count`. Matrices require addressable mode and share the 1024 LED room limit with strips. The grid uses the same center spacing on both axes. With zero angles, pixel zero is at the top left, columns advance along +X and rows descend along −Y. The `pixels` array follows wiring order. With `serpentine` enabled, every second row runs right to left. The default is left to right on every row.

The center is the light position. Rotate local coordinates around Z by `pitch` (shown as Roll, ±180°), then X by `matrix.tilt` (±90°), then Y by negative `yaw` (±180°). Tilt defaults to zero. All four corners must fit inside the room. Summary color, brightness, heatmap and per-pixel effects follow the addressable strip rules. No hardware controller is required.

## Virtual RGB panels

An addressable light can specify `strip.panels` with `tilt` and an ordered `tiles` array instead of a matrix. Each tile is a regular triangle, square, pentagon or hexagon. The shared side length is `spacingMm` (100 mm by default). Each tile has `sides`, center coordinates `x` and `y` in side lengths, and `angle` in radians from local +X to the first outward edge normal, counterclockwise. The first center is (0, 0). Every later tile shares a complete edge with an earlier one. Interiors cannot overlap.

The assembly rotates about the first center in the same order as a matrix. All vertices must fit inside the room. Each tile samples its center independently and contributes one RGB pixel in attachment order. The tile count must match `count`, with 1–64 panels per assembly and the shared room limit of 1024 emitters. Output is virtual only.
