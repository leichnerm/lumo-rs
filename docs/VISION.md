# Vision pipeline

Vision describes the image independently of the room. All spatial data uses the active picture with origin at the upper left, u increasing right and v increasing down. Use monotonic capture timestamps for temporal comparisons.

## Capture and calibration

Implement VideoSource for USB camera, paced local files with optional looping and deterministic synthetic frames. Enumerate supported modes and read back actual format, FPS and controls. Probe macOS camera access and Brio controls early. Mark unavailable controls explicitly. Never claim a manual lock unless the device accepted it.

1. Present a full uncropped frame. Freeze only the calibration preview. Save corners in normalized source coordinates ordered top left, top right, bottom right, bottom left.
2. Reject crossed edges, nonconvex or degenerate quadrilaterals and out-of-frame points. Keep the last valid transform during edits. Warn when the source or aspect changes and require review before reusing calibration.
3. Compute a homography into a 16:9 output, including the user inset in corrected coordinates. Cache it until geometry changes. Warp directly to 320 × 180 by default. Avoid allocating a rectified 4K intermediate. For an identity transform at the same size, copy the owned preview without resampling. With OpenCV 5, use affine sampling when the last matrix row is exactly [0, 0, 1]. Keep perspective sampling for other matrices and for OpenCV 4. Both samplers use inverse coordinates, linear interpolation and replicated borders.
4. Normalize channel order explicitly. Proposed correction order is black-level subtraction, white balance and RGB gains, contrast, gamma and saturation. Make neutral settings an identity. Clamp invalid ranges and guard zero gamma. Keep a preview before and after correction.
5. Detect sustained near-black edge bands. Map the remaining active rectangle to the full grid. Report the crop in rectified coordinates for Inspector.

## Automatic TV calibration

The local target stream shows a white rectangle with four dark inset markers and a fifth at top center. OpenCV finds a convex quadrilateral covering at least 4% of the camera frame, checks marker positions after projection and returns normalized corners. The TV needs a visible boundary and an upright image. A bright adjoining wall or overscan can defeat detection.

Each chart gets 650 ms to settle and a six-second total deadline. Average five consecutive matching rectified frames over central regions of each stripe. Start with the full gray scale. If it times out, try a darker range (0–128) and then a brighter range (96–255). Use the actual reference values of the first usable chart. The MP4 offsets are 20, 80 and 100 seconds respectively.

Require increasing raw stripe means with a minimum gap of 1.5 byte levels after averaging. Search five candidate black offsets, gamma from 0.5 to 2.5 and independent RGB gains from 0.26 to 4 using the live correction curve. Minimize squared error subject to at least 0.025 separation between adjacent corrected luminances. Repeat the fit with the five color patches included. Reject RMS error above 0.12 in normalized display values. This estimates the combined camera and display response under current lighting. A narrower chart cannot establish detail outside the sampled range.

The color stage also samples five shadow levels (0, 12, 24, 40, 64) above the original stripes and cyan, magenta, yellow, orange and purple below. A full ramp with all channels separated supports per-channel piecewise linear interpolation. Add interior shadow points only where every channel increases by at least 1.5 byte levels on both sides. Fit residual RGB errors on the two color differences R−G and B−G with ridge regularization. This keeps equal channels neutral. Apply the curves before manual channel controls and the mixing coefficients before saturation. Attenuate small channel differences near black. The mixing and attenuation constants are provisional.

Compare the detailed profile with the original fit on the same 20 rounded camera means using live pixel processing. Keep the lower RMS result within the 0.12 limit. Narrow ramps or inadequate channel separation retain the standard fit. An unrecognized mixed row falls back to the original ten samples. The response includes reference, measured and corrected RGB triples for the selected mode. This is an in-sample diagnostic. The lighting engine still retains the previous hue below its dark signal threshold.

With `useLut: true` in the calibration request, the selected camera mode gets one additional stage after motion. At 120 seconds the player shows a shuffled 16 × 9 grid. Sample the center 10 × 10 pixels of each rectified cell across five consecutive frames with normalized RGB RMS error at most 0.16 after standard correction. A timeout aborts the transaction.

The residual 5 × 5 × 5 LUT uses levels 0, 64, 128, 192 and 255 with red varying fastest. Store target minus corrected camera RGB at each reference node, limited to ±48 byte levels per channel. This approximates the inverse for modest residual errors. Keep all five diagonal offsets zero. Tetrahedral interpolation after standard correction preserves the neutral axis. Enable the LUT only when RMS error decreases on the 19 held-out colors and does not increase across the 125 nodes. These checks share the same chart and exposure. The limits are provisional and physical validation remains pending.

The moving square advances at 25 steps per second. Feed corrected frames at least 55 ms apart to the highlight tracker and require at least three rightward detections near the center line over at least two seconds. Compare the current camera request with the fastest advertised mode up to 60 FPS, breaking ties by proximity to 1080p. Score successful trials by adding detection fraction, sampled rate relative to 60 FPS and width relative to 1920, each capped at one. Recheck the original mode when switching back. Select High Detail at 1280 pixels wide or more and at least 24 sampled FPS, otherwise Quality. These thresholds and weights are provisional. Physical camera trials remain pending.

## Analysis methods

The current algorithms use the thresholds below. Tune them using the fixtures and record changes with measured effects.

**Black bars.** Scan inward from opposite edges for contiguous rows or columns of pixels whose three corrected channels are at most 20 out of 255. Require a brighter interior and persistence over multiple frames. Use hysteresis when removing a crop. A full black image supplies no new crop evidence. Preserve the last valid rectangle and avoid zero-area crops. Reset temporal comparisons when the active rectangle changes. The opposing bands must be nearly symmetric. The entering and release windows are 150 ms and 300 ms of supporting frames, respectively. No subtitle filtering or masks.

**Spatial map.** Decode corrected sRGB to linear RGB. For each cell in the effective grid (32 × 18 by default), accumulate mean linear RGB and luminance Y = 0.2126R + 0.7152G + 0.0722B. Partition with integer boundaries so every active pixel contributes exactly once. Compute area-weighted global brightness and a saturation summary. Use float32 internally.

**Palette.** Cluster representative samples in Oklab with deterministic initialization and bounded iterations. Target 3–5 weighted colors. Merge indistinguishable clusters and allow fewer colors for uniform scenes. Cluster grid-cell means with pixel-area weights. Reuse the Oklab samples for change detection. During initialization, update each cell’s nearest distance against only the newest center. Stop refinement when centers are unchanged or after five iterations. Match nearby colors across frames to stabilize ordering. Each cell stores a byte indexing a shared one-hot weight vector. Scene JSON exposes all five weights as before.

**Temporal events.** Compare cell luminance with a recent time-based baseline. Track positive change, affected area, persistence and recovery. Report both a local intensity grid and a global score. Compare color distribution and sustained brightness changes to detect cuts. A bright first frame is never a flash. A pulse begins when at least 2.5% of the picture rises by 0.18 in linear luminance. Recovery within 180 ms confirms a transient. A pulse covering at least 55% of the image is global. A sustained global rise is marked as a cut after the confirmation window. A broad non-brightening color discontinuity can be marked immediately.

A flash and a permanent cut can begin identically. Proposed compromise for the MVP is to let base lighting react immediately and confirm a transient before applying extra flash gain. A sustained step updates the baseline without an extra pulse. Measure the effect delay separately. Clear history on seek, loop, calibration changes and source replacement. A skipped frame cannot be reconstructed.

## SceneState contract

| Field group | Representation |
| --- | --- |
| Identity | Source generation, sequence, receipt time, settings revision |
| Geometry | Rectified size, active rectangle, grid dimensions |
| Color | Row-major linear RGB cells, weighted palette, per-cell palette affinity |
| Summary | Brightness and saturation in [0,1] |
| Events | Signed cell luminance deltas, local and global flash scores in [0,1], event IDs, cut flag and last confirmed flash for the current continuity interval |
| Diagnostics | Stage timings, capture overwrites and skipped input sequences. JPEG parts carry generation and sequence headers, plus the settings revision for processed previews |

## Reproducible inputs

Generate frames from explicit dimensions, seed, frame index and time. Tests control time without sleeping. Use identical source adapters in the demo and end-to-end tests.

| Pattern | Expected observation |
| --- | --- |
| Solid Color | Uniform grid, no invented palette colors or repeated flashes |
| Color Bars | Correct RGB order, distinct left and right sampling |
| Gradient | Monotonic spatial response without seams |
| Moving Object | Peak influence follows the object across cells |
| Color Cycle | Smooth hue transitions including wraparound |
| Lightning | A local pulse stays local, a full pulse reaches all eligible lights |
| Scene Cuts | Sustained dark-to-light cut has no extra flash |
| Letterbox | Crop stabilizes, survives dark shots and clears after bars disappear |

Also exercise a skewed test chart with known corners, a completely black frame, a non-divisible grid size and discontinuous timestamps. The Rust tests allow a one-byte error at skewed chart corners, require brightness error below 0.000001 for the non-divisible pixel partition, and require the detected letterbox boundary within two pixels of the reference. Fixture timing uses 33 ms frame intervals and no sleeps. Compare outputs through [Lighting](LIGHTING.md) once the light engine is available.

## Experimental motion tracking

The CPU tracker samples the strongest corrected channel on a grid of up to 64 × 36 points inside the active picture. It estimates the background at the 90th percentile and the peak from the brightest 0.1%. The proposed mask threshold adds 60/255 of peak to the background, bounded to 225/255–245/255 of peak. It then requires at least eight levels above background and a minimum of 80, capped at 255. This keeps the core of a bright object separate from its dim trail. The experimental Metal benchmark still uses a fixed mask at 225.

A sparkle requires a new small region with a mean channel of at least 225 and two consistent displacements. Above 12 regions the tracker suppresses new sparkles, drops fragments below the larger of 10 pixels and 1/16000 of active area, and requires five consistent displacements instead of three for motion. Matches tolerate up to a threefold area change. The regional tracker allows 150 ms between observations when both frames contain a single region, so it can bridge four frame intervals at 30 FPS. Other matches and search radius growth retain the 120 ms limit. These are provisional tuning values. Slow motion, low contrast and dense particle effects may be missed.

The tracker samples luma at 160 points in the active picture. It searches for a common translation within 5% of each dimension, capped at 16 horizontal and 10 vertical analysis pixels per frame. A candidate must more than halve the clipped absolute error against the stationary baseline. The scene exposes panDelta in fractions of the active picture per frame. Weak texture and rotation can make translation ambiguous.

Tracks must move consistently both on screen and relative to the background to become lighting accents. The motion overlay uses screen velocity, expressed in active widths per second by velocity and active heights per second by velocityY. Positive values point right and down. An exit requires outward motion near an edge. Diagonal comet alternates between upward and downward passes. Panorama moves a textured background and bright markers together to check false triggers.

### Warm pulses and flicker

The experimental detector reuses active grid cells. During a pending flash it retains the strongest compact increase in warm linear RGB cells, weighted by luminance change. Only confirmation of a local flash starts a wave. A global flash or a cut clears the detector. A detected pan clears pending candidates and flicker history. Camera discontinuities and crop changes clear all history.

For flicker, each warm cell counts reversals of luminance direction above a small noise threshold with exponential decay over 450 ms. Repeated changes contribute their current brightness and color to four horizontal zones. A static warm patch goes quiet. The scene API exposes sources with normalized position, linear RGB, strength and a wave flag. This is a color and timing heuristic. Warm signs can trigger it, separated flames within one zone can merge, and cold or prolonged explosions can be missed.

## Small-board runtime

Analysis profiles are defined in [the setup guide](../README.md#analysis-profiles-and-on-device-measurements). Detail and High Detail are fixed higher-resolution choices. Auto starts at Balanced and uses Eco, Balanced and Quality. For each processed frame above the proposed budget (10 ms for Quality or 15 ms otherwise), the overload score rises by one. Other frames reduce it by two. At 15 it selects the next lower preset. Frames below 30% of budget add one recovery point and other frames remove five. At 300 the next higher preset is selected. Scores reset on a transition. A geometry change resets image histories. The selected profile stays Auto in storage.

OpenCV receives a Rust-owned BGR8 buffer matching the last decoded size. On first read, resolution change or backend replacement, it returns an owned Mat that remains valid until the next read. Rust copies that fallback frame. Only frames without outstanding readers are eligible for reuse. Rectification samples the original input directly at the effective analysis dimensions. With identity correction the two preview stages share one pixel buffer.

At analysis limits of 30 FPS and below, the Vision scheduler allows up to one frame of timing jitter, capped at 33 ms. A late first read therefore does not permanently shift analysis away from the arrival time of a source running at the cap. A faster source can briefly deliver two frames close together. The long-term limit is unchanged. The scheduler discards accumulated idle time after a stall.

### Optional optical flow

The `flow` build feature adds a second tracker inside Vision. On a 320 × 180 grayscale active crop, pyramidal Lucas–Kanade tracks up to 400 corners in both directions. Reject round-trip errors of one pixel or more. At least 12 matches spread over five of twelve tiles enable the flow path. Otherwise use the regional tracker. Cuts, geometry changes and intervals over 120 ms invalidate flow history.

Subtract the median translation to reject pans. Compare mean-centered 7 × 7 patches against both the local motion and the background shift. Require a 20% improvement plus a margin of 0.4–1.5 gray levels. Score groups of at least three agreeing matches by size. Double the score within 0.09 normalized units of the confirmed track prediction. A competing group must confirm independently before taking over a held track. Three consecutive compatible displacements confirm the track. Average color over 5 × 5 pixels and smooth position, velocity and color. A missed measurement can retain a confirmed track for under 100 ms using its original observation time so the lighting envelope decays. These thresholds are provisional.

For slow motion, require mean previous grayscale below 60/255 and background translation below half a pixel on the flow grid. Under those conditions, accept individual residual and screen displacements down to 0.8 pixels. Groups below the usual 1.5 pixel residual or 1.25 pixel screen displacement need five matches and normalized speed of at least 0.075 per second. The usual speed floor is 0.10. This grayscale gate differs from Inspector's linear luminance bucket.

With sufficient coverage, flow replaces regional motion and sparkle accents with one tracked object. It does not extrapolate exits into the room. Independent flashes and radiance effects continue to use their existing inputs. This estimates translation only. Zooms, rotation, textureless scenes, multiple subjects and a foreground filling most of the view need further work.

### Still picture detection

Compare each grid cell in Oklab with a fixed reference to catch accumulated drift. Start a new reference on a gap over 150 ms, a cell distance above 0.06 or root mean square distance of at least 0.016. After 500 ms within these provisional bounds, mark the interval as still. This estimates picture stability independently of the player's pause state. Small local motion can go undetected and camera noise can interrupt detection. During stillness, clear firelight reversal history and pending bursts while allowing already launched waves to finish.
