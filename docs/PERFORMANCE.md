# Spatial effects performance check

2026-12-14, Apple M1 Pro, 16 GiB, macOS 27 arm64, release builds with OpenCV 5.1.0. Baseline is the working tree after two-axis tracking on top of 40e2d8e. Cadence changes only the Vision deadline. Final also includes warm pulse and flicker detection and the updated embedded UI.

[Measurement command](../README.md#short-release-measurement) with local H.264 testsrc2 files at 60 FPS, 25 s for 1080p and 21 s for 4K. Same file across builds per resolution. Full-frame 320 × 180 analysis at 60 FPS, 32 × 18 grid, 16 lamps repeating the four default positions, maximum dynamics and immersion. One 15 s sample after 3 s warmup per condition. A Node client polls lights with 5 ms pauses and scenes with 25 ms pauses. Browser rows add one headless WebKit page at 1440 × 980 opened before warmup, with the corrected TV preview on Live or image stages on Inspector.

Rates use sequence differences over wall time. Slight overshoot at the sample boundaries is possible. Skips and overwrites are deltas of separate counters that can describe the same frame. Output FPS counts unique source sequences seen in the lights API. Independent clocks and polling can miss short-lived states.

| Build and client | Input | Frames | Skips / overwrites | Capture FPS | Vision FPS | Observed output FPS |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Baseline | 1080p | 900 | 70 / 70 | 59.95 | 55.28 | 54.68 |
| Cadence | 1080p | 902 | 2 / 2 | 60.08 | 59.94 | 56.15 |
| Final | 1080p | 902 | 2 / 2 | 60.02 | 59.89 | 59.49 |
| Final | 4K | 899 | 0 / 0 | 59.88 | 59.88 | 58.95 |
| Final + Live | 1080p | 903 | 1 / 1 | 60.09 | 60.02 | 53.90 |
| Final + Inspector | 1080p | 901 | 0 / 0 | 60.04 | 60.04 | 59.04 |
| Baseline | 4K | 896 | 79 / 79 | 59.65 | 54.39 | 53.53 |

Durations in ms show median / P95 / maximum. Sample counts correspond to the next three columns in order. Receipt to output uses input age at the first observed distinct output plus its tick time. It excludes decoding before receipt, camera exposure, display, effect confirmation and deliberate response delays.

| Run | Samples | Vision | Lighting | Receipt to output estimate |
| --- | --- | --- | --- | --- |
| Baseline 1080p | 538 / 899 / 821 | 1.148 / 2.739 / 9.566 | 0.095 / 0.165 / 1.515 | 14.201 / 30.965 / 41.731 |
| Cadence 1080p | 536 / 900 / 843 | 1.304 / 2.556 / 5.740 | 0.103 / 0.258 / 8.328 | 17.625 / 20.484 / 27.497 |
| Final 1080p | 545 / 900 / 894 | 1.202 / 2.275 / 6.460 | 0.107 / 0.251 / 2.370 | 17.628 / 25.042 / 49.011 |
| Final 4K | 542 / 900 / 885 | 0.445 / 1.799 / 3.950 | 0.109 / 0.212 / 3.630 | 14.787 / 19.287 / 39.769 |
| Final Live 1080p | 558 / 899 / 810 | 0.410 / 1.616 / 4.349 | 0.041 / 0.109 / 5.901 | 3.903 / 7.724 / 31.587 |
| Final Inspector 1080p | 551 / 901 / 886 | 0.531 / 2.144 / 6.173 | 0.049 / 0.157 / 2.444 | 14.809 / 17.119 / 37.166 |
| Baseline 4K | 533 / 900 / 804 | 0.631 / 2.943 / 8.793 | 0.042 / 0.163 / 4.665 | 18.149 / 31.307 / 47.586 |

The cadence-only comparison supports avoiding cumulative timer slip. Final Vision and lighting P95 fit the 10 and 2 ms budgets, though individual lighting ticks exceeded 2 ms. The combined highlights stage including the new detector took 0.280 ms at P95 in the final 1080p run without a browser. Keep CPU processing for now. Investigate tick scheduling and instrument first publication directly before evaluating GPU offload. Clock phase, CPU scheduling and input content vary across runs. Lower measurements with a browser or higher resolution do not establish a speedup.

The generated pattern exercises the pipeline with the detectors enabled. It cannot characterize all event densities. Repeat with representative footage, the physical camera and longer runs including memory sampling before release. See the [full protocol](ROADMAP.md#performance-protocol).

## Small-board preparation on the development Mac

Same M1 Pro, 16 GiB, macOS 27 arm64. Release comparison against the saved wave and flicker build, before capture reuse and runtime profiles. Generated H.264 testsrc2, 1920 × 1080 at 60 or 30 FPS, 23 seconds each, identical files within each pair. The [measurement script](../scripts/measure.mjs) used fresh temporary settings, 16 lamps, full dynamics and immersion, 3 seconds of warmup and a 15 second window. No browser or preview. One local observer polled scene and light APIs with 25 and 5 ms pauses and sampled process resources about once a second when available.

### Comparable polling measurements

Times are median / P95 / maximum in milliseconds. Samples give distinct observed scenes / lighting ticks / output sequences. Both skip counters can refer to the same sequence. Capture and Vision rates use sequence and skip deltas. First seen is a polling estimate for comparison with the older binary.

| Build and FPS | Input frames | Skips / overwrites | Capture / Vision FPS | Samples | Vision | Tick | First seen |
| --- | ---: | ---: | ---: | ---: | --- | --- | --- |
| Before 60 | 901 | 2 / 2 | 59.97 / 59.84 | 531 / 901 / 836 | 1.316 / 2.459 / 12.975 | 0.107 / 0.313 / 4.565 | 15.124 / 18.537 / 32.100 |
| Initial Quality 60 | 902 | 1 / 1 | 60.00 / 59.94 | 540 / 900 / 896 | 1.132 / 2.497 / 6.207 | 0.082 / 0.139 / 0.839 | 13.081 / 15.705 / 31.461 |
| Before 30 | 450 | 0 / 0 | 29.95 / 29.95 | 432 / 895 / 451 | 1.467 / 3.599 / 10.849 | 0.056 / 0.203 / 3.994 | 15.258 / 18.749 / 52.770 |
| Initial Balanced 30 | 450 | 0 / 0 | 29.99 / 29.99 | 447 / 899 / 450 | 0.95 / 2.142 / 10.933 | 0.035 / 0.13 / 5.162 | 28.349 / 31.353 / 49.469 |
| Initial Eco 30 | 451 | 1 / 1 | 30.01 / 29.95 | 449 / 898 / 450 | 0.513 / 1.437 / 5.202 | 0.036 / 0.104 / 4.249 | 28.7 / 32.84 / 61.96 |
| Balanced 30 | 451 | 0 / 0 | 30.02 / 30.02 | 444 / 901 / 451 | 0.835 / 2.123 / 6.721 | 0.035 / 0.16 / 3.669 | 12.13 / 15.693 / 31.227 |
| Eco 30 | 450 | 0 / 0 | 29.99 / 29.99 | 443 / 898 / 450 | 0.484 / 1.336 / 5.174 | 0.04 / 0.108 / 12.424 | 14.381 / 17.57 / 30.965 |
| Trial Quality 60 | 902 | 0 / 0 | 60.01 / 60.01 | 531 / 900 / 718 | 1.21 / 3.207 / 9.647 | 0.072 / 0.174 / 3.435 | 5.914 / 18.92 / 28.922 |
| Quality 60 | 901 | 2 / 2 | 59.97 / 59.84 | 526 / 900 / 875 | 1.338 / 2.817 / 6.584 | 0.086 / 0.234 / 6.221 | 9.925 / 19.032 / 32.072 |
| Balanced 60 | 902 | 451 / 451 | 60.06 / 30.03 | 447 / 899 / 451 | 0.829 / 2.273 / 4.598 | 0.035 / 0.116 / 3.392 | 27.169 / 31.224 / 60.529 |

### Direct service measurements

Each duration cell reports count · median / P95 / maximum in milliseconds. CPU gives median process usage with sample count, where 100% is one logical core. Memory shows initial / highest sampled / last resident MiB. The rolling service window and polling boundaries differ slightly. Initial rows precede the jitter adjustment. All monitored native reads in these windows used the supplied buffer. The initial format discovery copy occurred before sampling.

| Profile and input FPS | OpenCV read | Vision | Tick | First publication | CPU | RSS |
| --- | --- | --- | --- | --- | --- | --- |
| Initial Quality 60 | 900 · 1.354 / 3.909 / 13.098 | 899 · 1.142 / 2.486 / 6.207 | 900 · 0.082 / 0.139 / 0.839 | 895 · 13.095 / 15.685 / 31.465 | 45.9% (15) | 149.3 / 152.0 / 150.0 |
| Initial Balanced 30 | 450 · 1.557 / 4.214 / 23.319 | 450 · 0.950 / 2.310 / 33.069 | 900 · 0.034 / 0.129 / 5.162 | 449 · 28.375 / 31.343 / 48.154 | 33.1% (14) | 138.9 / 141.3 / 127.5 |
| Initial Eco 30 | 450 · 1.517 / 4.171 / 13.147 | 449 · 0.513 / 1.437 / 5.202 | 898 · 0.036 / 0.104 / 4.249 | 449 · 28.704 / 32.767 / 61.962 | 33.4% (14) | 140.5 / 140.5 / 134.8 |
| Balanced 30 | 450 · 1.487 / 4.752 / 12.613 | 450 · 0.835 / 2.127 / 9.271 | 900 · 0.035 / 0.160 / 3.669 | 450 · 12.130 / 15.639 / 26.491 | 24.5% (14) | 138.4 / 140.9 / 138.9 |
| Eco 30 | 450 · 1.568 / 4.477 / 17.327 | 450 · 0.483 / 1.379 / 5.174 | 900 · 0.040 / 0.107 / 12.424 | 450 · 14.384 / 17.574 / 23.983 | 23.3% (14) | 138.9 / 141.3 / 139.4 |
| Trial Quality 60 | 899 · 1.275 / 4.176 / 18.132 | 899 · 1.288 / 3.457 / 11.852 | 900 · 0.072 / 0.174 / 3.435 | 716 · 5.970 / 18.923 / 28.924 | 41.3% (15) | 149.2 / 149.8 / 149.8 |
| Quality 60 | 900 · 1.442 / 3.746 / 18.437 | 898 · 1.345 / 2.910 / 6.584 | 900 · 0.086 / 0.234 / 6.221 | 875 · 9.942 / 19.055 / 32.079 | 42.2% (14) | 149.2 / 149.8 / 149.8 |
| Balanced 60 | 899 · 1.454 / 4.476 / 15.581 | 450 · 0.829 / 2.322 / 14.788 | 900 · 0.035 / 0.114 / 3.392 | 450 · 27.155 / 31.181 / 60.533 | 39.9% (14) | 148.6 / 155.2 / 155.2 |

Balanced 30 and Eco 30 used the same scheduling policy as the shipped 30 FPS path. Their P95 time to first publication fell after allowing a small amount of input jitter. The trial that extended this policy to Quality produced only 716 distinct output frames across 900 ticks. Keeping the original cadence above 30 FPS yielded 875 distinct frames in the follow-up. At 60 FPS the independent lighting and analysis clocks can still skip scenes. Individual tick times also exceeded 2 ms. Repeated, longer tests are needed to separate scheduling phase from sustained changes.

The Balanced 60 run intentionally analyzed every other frame. Its process CPU median was 39.9% of a core versus 24.5% for Balanced 30. Reducing the source rate should be tested before sacrificing effects. Use Balanced 1080p30 as a first device trial. The Mac results do not establish Raspberry Pi throughput. Collect the same metrics on Linux with V4L2, real camera modes and sustained cooling conditions before deciding on NEON kernels, hardware decoding or GPU compute.

## Higher-resolution analysis profiles

2026-12-14, Apple M1 Pro, 16 GiB, macOS 27.0.1 arm64, OpenCV 5.1.0. Compared release builds before and after the preset change on the same generated 1920 × 1080 H.264 testsrc2 file at 60 FPS. The [measurement script](../scripts/measure.mjs) used 16 virtual lights, maximum dynamics and immersion, and a 15 s sample after 3 s of warmup for each profile. One local Node client polled lights and scenes with 5 ms and 25 ms pauses, respectively, and sampled performance about once per second. No browser or preview clients.

Each timing cell gives the service sample count followed by median / P95 / maximum in milliseconds. Skip and overwrite deltas can describe the same frame.

| Profile and build | Capture frames | Skips / overwrites | Capture / Vision FPS | Vision | Lighting tick | First publication |
| --- | ---: | ---: | ---: | --- | --- | --- |
| Quality, before | 900 | 2 / 2 | 59.97 / 59.84 | 897 · 1.146 / 3.072 / 21.265 | 899 · 0.107 / 0.201 / 21.431 | 885 · 13.964 / 21.502 / 35.147 |
| Quality, after | 902 | 0 / 0 | 60.02 / 60.02 | 900 · 0.956 / 2.846 / 12.595 | 900 · 0.035 / 0.147 / 1.466 | 688 · 4.234 / 18.447 / 26.486 |
| Detail | 900 | 5 / 5 | 59.91 / 59.57 | 893 · 1.056 / 7.102 / 16.870 | 898 · 0.060 / 0.298 / 9.805 | 779 · 10.564 / 22.301 / 47.896 |
| High Detail | 902 | 2 / 2 | 60.03 / 59.89 | 897 · 1.283 / 8.091 / 18.756 | 900 · 0.102 / 0.504 / 4.943 | 871 · 13.906 / 17.840 / 32.436 |

Both new profiles sustained more than 59 analyzed FPS in these runs. Vision P95 rose as resolution increased. First-publication counts vary with the phase of the independent lighting and analysis clocks. Repeat with representative footage, the USB camera and active previews to measure sensitivity and sustained workload.

## Motion and depth probe

Run the [local probe](../README.md#motion-and-depth-probe) separately from lighting. On 2026-12-14 an Apple M1 Pro ran a debug Lumo camera source at 1920 × 1080 nominal 30 FPS with one existing loopback connection and one temporary corrected MJPEG reader. The probe buffered 150 frames at 320 × 180 in RAM, then closed the reader. OpenCV used one thread. Core ML ran five warmups before measurement. Each variant reused the same matches on identical frames. No buffered frames were dropped during replay. Source and preview skips were unmeasured. These are isolated Python probe timings. No release service performance comparison or physical lamp test was performed.

Pyramidal Lucas–Kanade flow checks forward and backward consistency, subtracts median translation and ranks points by nearby agreeing tracks. The five output columns for active counts and hits are:

1. Flow with at least four supporting points.
2. Flow weighted by proximity from a per-frame percentile-normalized FP16 Depth Anything V2 Small map.
3. Flow restricted to candidates whose normalized depth changed by less than 0.18.
4. Flow requiring three points whose mean-centered 7 × 7 patches match better along the track than along the background translation.
5. The same check with four points.

The patch margin is 2% of mean gray clamped to 0.4–1.5 levels plus a 20% relative improvement. All thresholds are experimental. Shift counts compare the last four variants to flow for selected points more than 24 pixels away. Depth change is the mean absolute difference of successive normalized maps without motion compensation. Model input is resized to 518 × 392, which changes aspect ratio.

For each control, eight stills from the live sample provided backgrounds for 12-frame pans at two pixels per step. The bright tests add exposure variation and 55 randomly placed white dots per frame. The dim test scales channels to 27% and adds noise. A hit means the selected point fell inside a pasted 40 × 40 texture moving 13 pixels per step. Each control has 88 within-shot transitions. A pan has no target, so any selection is a false alarm. Live footage lacks labels. The controls measure localization and cannot establish whether a model recognizes a real foreground object.

| Sample and measure | Flow | Proximity | Stable depth | Patch 3 | Patch 4 |
|---|---:|---:|---:|---:|---:|
| A live selections / 149 | 60 | 60 | 60 | 58 | 56 |
| A pan false alarms / 88 | 2 | 2 | 2 | 1 | 0 |
| A bright hits / 88 | 87 | 86 | 81 | 87 | 87 |
| A dim hits / 88 | 88 | 86 | 80 | 88 | 88 |
| B live selections / 149 | 85 | 85 | 85 | 84 | 77 |
| B pan false alarms / 88 | 2 | 2 | 2 | 0 | 0 |
| B bright hits / 88 | 66 | 66 | 64 | 65 | 62 |
| B dim hits / 88 | 87 | 87 | 84 | 87 | 87 |

Live replay timings in milliseconds include grayscale conversion and both patch tests in flow, and input conversion, inference and normalization in depth. Combined times exclude final ranking. The preview median interval was 82.26 ms for A and 82.22 ms for B.

| Sample | Stage | P50 | P95 | P99 |
|---|---|---:|---:|---:|
| A | Flow | 2.35 | 2.79 | 3.12 |
| A | Depth | 31.29 | 31.71 | 32.03 |
| A | Combined | 33.59 | 34.22 | 34.57 |
| B | Flow | 2.74 | 3.30 | 3.98 |
| B | Depth | 31.45 | 32.34 | 33.17 |
| B | Combined | 34.20 | 35.25 | 36.80 |

Patch 3 removed three of four pan errors and lost one bright hit across both samples. Neither depth heuristic improved total hits. Keep depth outside the service. Validate flow on naturally dim footage, cuts, zooms and full-rate input before tuning lighting. At 30 FPS the same object travels fewer pixels per frame than in this preview.

## Paired optical flow

2026-12-14, Apple M1 Pro, OpenCV 5.1.0. Two [release test runs](../README.md#experimental-optical-flow) replayed 120 corrected 640 × 360 MJPEG frames each from the running debug service at 1080p30 camera settings. One existing loopback connection plus one temporary preview reader. The test alternated evaluation order on identical inputs. Zero buffered frames dropped. Camera and preview skips were not measured. Live replay assumes 82 ms spacing. Each control uses six 20-frame shots at 33 ms spacing with explicit cuts and backgrounds drawn from the corresponding sample.

Each pan shifts a still by four pixels per frame. Bright controls double channel values, add 60 and scatter 55 white specks. Dim controls scale channels to 27%. The target is an 80 × 80 patch of the same image moving ten pixels per frame. A hit requires a current observation inside the target. Each 120-frame control includes 18 frames of initial confirmation across six shots. The regional tracker produced zero selections on all controls.

| Sample | Pan false alarms | Bright fresh hits | Dim fresh hits | Live regional / flow selections | Live regional / flow starts |
|---|---:|---:|---:|---:|---:|
| A | 0 | 76 | 70 | 8 / 8 | 1 / 2 |
| B | 0 | 67 | 91 | 14 / 4 | 6 / 2 |

Selections count frames with velocity or an onset marker, including retained tracks. A start follows a frame without a selection or begins the sequence. These counts do not measure lamp brightness or flicker. The two live samples lack labels. Flow retained a previous observation for two live frames in A and one in B. On the controls it also made fresh selections outside the target on six bright and thirteen dim frames across both runs.

| Live tracker time in ms | P50 | P95 | P99 |
|---|---:|---:|---:|
| A regional | 0.563 | 0.624 | 1.012 |
| A with flow | 2.389 | 3.440 | 7.421 |
| B regional | 0.565 | 0.642 | 1.795 |
| B with flow | 2.210 | 3.198 | 6.189 |

The timings include the regional fallback in the flow build. The test bypasses capture timing, cut detection, other Vision stages and lighting. Validate naturally dim footage at camera cadence and actual lamp output separately.

## Motion tracking in Inspector

Open **Inspector → Performance → Motion tracking**. A build with `--features flow` measures Regional before Flow processes the same frames. Flow includes the regional pass, retained tracks and any regional fallback. The fallback count indicates how often the columns shared the same result. Only the final result drives lighting. Freeze holds the displayed comparison while analysis continues. Resume returns to the current 15-second window. The API returns aggregate counts and timing distributions under `/api/performance` → `motion`.

- Fresh motion counts frames with a current velocity measurement. Dim motion restricts that fraction to mean linear luminance below 5%.
- Bright activity and pan activity include motion, fading tracks and active sparkle envelopes. Denominators are frames at or above 40% mean linear luminance and frames with a nonzero regional background shift respectively. Both modes use the same subsets. A dash means no eligible frames.
- Short bursts count complete activity runs under 150 ms. Motion gaps count complete breaks in fresh motion under 150 ms. Both exclude incomplete runs across cuts, sample gaps over 120 ms and window boundaries. They describe the entire frame, so switching between subjects may go unnoticed.
- Tracker P95 measures elapsed processing time per analyzed frame. It excludes other Vision stages and lamp delivery.

The brightness and duration thresholds are experimental. Compare dim motion while an object actually moves, bright activity while the scene is still, and pan activity during a uniform camera move. Fewer bursts alone could mean weaker tracking. These signals exclude independent flash and radiance effects. Use visual checks for physical lamp flicker and labeled targets for localization accuracy.

## Slow motion and track continuity

Two paired release replays on Apple M1 Pro, macOS arm64, using one local FFmpeg client for the corrected 640 × 360 camera preview. Each run fed both versions the same 120 frames in memory, reversing version order on the second run. Each version processed all 1,440 frames across live and five controls with zero replay drops. Upstream capture drops and other clients were unmeasured. Live timing assumed 82 ms between frames. Controls used 33 ms and the [paired replay](#paired-optical-flow) setup. The slow target moved two source pixels per frame on a stationary dim background. The dim pan moved the background alone.

| Control across both runs | Previous Flow | Updated Flow |
| --- | ---: | ---: |
| Slow dim target hits | 0 | 136 |
| Dim target hits during pan | 157 | 157 |
| Bright target hits during pan with glints | 92 | 102 |
| Selections on bright and dim pans without target | 0 / 480 | 0 / 480 |

Each target had 204 opportunities after excluding three initialization frames per shot. Slow dim hits covered eight of twelve shots. The four remaining shots had no selections. Regional recorded zero slow hits and 25 bright pan selections. On unlabeled live frames, Flow selections rose from 19 to 24, including two and four held frames respectively. Both versions recorded six starts.

| Live tracker time in ms | P50 | P95 | P99 |
| --- | ---: | ---: | ---: |
| A previous | 1.959 | 2.804 | 3.085 |
| A updated | 1.945 | 2.743 | 3.335 |
| B previous | 2.046 | 2.892 | 3.131 |
| B updated | 2.093 | 2.650 | 2.930 |

The synthetic regression checks two frames of competing motion, absence of fresh observations during the hold, immediate recovery and reset on cut. Physical flicker and accuracy on naturally dark footage remain unmeasured.

## Light stability

Open **Inspector → Performance → Light stability**. Pause the video while keeping capture running. Wait for **Still picture** and let transitions settle. Freeze the panel after a full 15-second window and switch lights to inspect the same interval. The light menu flags reversals on still pictures. Freeze affects the display only.

The service samples the active virtual output at lighting cadence before hardware delivery. The rolling report is available under `stability` in `GET /api/performance`. All includes picture changes. Still includes only adjacent ticks inside the same [still interval](VISION.md#still-picture-detection). Duration sums eligible intervals. Missing measurements appear as a dash. Gaps over 100 ms break continuity. Source generation changes, settings revisions, preview edits, identification and missing or stale input over 250 ms restart the output series.

- Reversals/s divides the count of brightness direction changes by eligible seconds. A change must traverse one percentage point from the previous extreme within 250 ms. A steady fade alone produces zero reversals. A regular oscillation has two reversals per cycle. The rate cannot measure physical lamp PWM.
- Jumps count single-tick brightness changes of at least five percentage points. Max step also reveals smaller changes. The API uses fractions for brightness and counts for reversals.
- Color Δ measures Euclidean distance in Oklab multiplied by 100 between consecutive nonzero-brightness sRGB commands, with brightness kept separate. P95 describes frequent changes. Max catches isolated shifts.
- Accent and flash peaks report the largest brightness contributions from immersion and the flash envelope. A peak can coincide with an unrelated jump.

These thresholds are provisional. Slow transitions may continue after stillness begins. If output stays steady while the device flickers, check the adapter and physical light separately.

## Runtime algorithm comparison

Apple M1 Pro, macOS arm64, release Flow build, repeated synthetic Panorama at 30 FPS, Quality analysis, default four lights. One loopback client sampled scene and performance counters with no browser or hardware outputs. Each configuration ran for about 8.35 seconds. Overwrite and skipped sequence deltas were zero over the final eight seconds of each run.

| Configuration | Analyzed frames | Vision median ms | Vision P95 ms | CPU % of one core |
| --- | ---: | ---: | ---: | ---: |
| All detectors | 251 | 7.57 | 11.45 | 48.3 |
| Optical flow off | 252 | 1.88 | 3.77 | 22.2 |
| Motion, radiance and flash detection off | 252 | 1.09 | 2.96 | 22.9 |

These are single sequential runs. The largest observed CPU reduction came from disabling Flow. A separate color bars trial during other work showed variable CPU with no consistent reduction. Repeat with the intended camera and client load before estimating power savings.

## Shared color calculations and compact palettes

2026-12-15, Apple M1 Pro, 16 GiB, macOS 27.0.1 arm64, Rust 1.99.0. Both default-feature binaries used `cargo build --release --locked`. The baseline includes the local changes on f333d31 present before this pass, including the optional GPU and Metal experiments. Neither accelerator ran.

Used the [short release measurement](../README.md#short-release-measurement) with the same 25 s 1080p60 H.264 testsrc2 file, `highDetail` (640 × 360, 64 × 36 grid), 16 virtual points, maximum immersion and dynamics. A temporary copy of `scripts/measure.mjs` added `calibration: { correction: { gamma: 1.2, saturation: 0.85 } }` to the configuration patch. One Node client polled lights, scenes and performance without a browser or MJPEG. Each run used 3 s warmup and 15 s sampling. Skips and overwrites can refer to the same input.

Service distributions show median / P95 / maximum in ms over the rolling window. Counts follow the order Vision / Lighting / first publication. Only the first publication of a distinct input contributes to receipt latency.

| Build | Samples | Vision | Lighting | Receipt to first publication |
| --- | --- | --- | --- | --- |
| Before | 900 / 900 / 852 | 3.427 / 4.442 / 8.683 | 0.157 / 0.233 / 2.174 | 17.123 / 19.976 / 21.390 |
| After | 900 / 900 / 900 | 3.281 / 4.180 / 13.492 | 0.115 / 0.166 / 0.318 | 14.620 / 16.773 / 17.861 |

The script sampled individual stages through the scene API. Stage timings below use the same units and percentile order. Timing for the shared cell conversion falls under palette in this configuration.

| Build | Input frames | Skips / overwrites | Vision / observed output FPS | Sampled scenes | Palette | Temporal |
| --- | ---: | --- | --- | ---: | --- | --- |
| Before | 901 | 0 / 0 | 59.99 / 56.79 | 494 | 0.469 / 0.583 / 1.003 | 0.089 / 0.112 / 0.165 |
| After | 902 | 0 / 0 | 60.02 / 59.96 | 492 | 0.398 / 0.527 / 1.088 | 0.015 / 0.036 / 0.079 |

The affinity payload fell from 46,080 to 2,304 bytes per grid plus a shared 100-byte table. This calculation excludes allocator overhead and other buffers. The scene API still sends five weights per cell. The service reported 163.0 and 161.0 MiB RSS at the end of the respective runs.

The final pair showed lower P95 times but a higher Vision maximum. Earlier neutral-correction trials with direct indexed accumulation showed variable tick costs and first-publication P95 up to 20.62 ms. The final implementation uses independent sums over shared vectors. Two direct-write correction variants and a cached correction table increased median correction time to 1.27–2.31 ms versus 0.70 ms. Retaining the original correction loop gave 0.705 ms in the final run. Independent capture and lighting clock phases affect first publication. Repeat with sustained client load and physical input before drawing conclusions about device latency.

## Long Vision P99 comparison

2026-12-15, Apple M1 Pro, 16 GiB, macOS 27.0.1 arm64, Rust 1.99.0. Used temporary source copies of the [two variants above](#shared-color-calculations-and-compact-palettes), reconstructing the baseline from f333d31 with the pre-existing GPU and Metal changes. Both used default features and `cargo build --release --locked`. Same High Detail profile, correction, 16 lights, maximum dynamics and immersion, one Node client polling lights, scene and performance, no browser or previews.

The same generated 110 s H.264 testsrc2 file (1920 × 1080 at 60 FPS, 6,600 frames) played in order before, after, after, before. Both copies buffered existing per-stage times and counters after Vision completed each frame, writing them once after the measurement interval. Excluded 10 s of warmup and measured sequences 600 through 5999 inclusive. All four 90 s intervals contained 5,400 distinct analyzed frames at 60 FPS with zero skips and overwrites. Percentiles use nearest rank on all recorded Vision durations in ms. Pooled rows combine frames across runs.

| Build | Frames | Median | P95 | P99 | P99.9 | Max | Over 10 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Before 1 | 5,400 | 3.410 | 4.219 | 4.515 | 6.836 | 8.199 | 0 |
| After 1 | 5,400 | 3.282 | 4.183 | 6.568 | 10.350 | 15.934 | 8 |
| After 2 | 5,400 | 3.297 | 4.118 | 5.248 | 8.397 | 11.576 | 2 |
| Before 2 | 5,400 | 3.421 | 4.293 | 6.355 | 10.910 | 13.688 | 7 |
| Before pooled | 10,800 | 3.416 | 4.250 | 5.538 | 8.199 | 13.688 | 7 |
| After pooled | 10,800 | 3.290 | 4.143 | 6.023 | 9.856 | 15.934 | 10 |

Pooled P99 rose 8.8%, with opposite directions in the two pairs. Warp P99 rose from 1.533 to 2.153 ms. Warp was the longest stage in 79 of the 108 slowest frames selected separately per optimized run (54 each), compared with 61 before. The slowest optimized frame spent 8.132 ms in warp and 3.512 ms in correction. Palette P99 fell from 0.650 to 0.598 ms and temporal P99 from 0.136 to 0.055 ms. Stage percentiles cannot be added. The timings locate the stalls but do not distinguish scheduling delays from CPU work. Two runs per variant are insufficient to attribute the higher pooled P99 to the code change.

## Warp sampling comparison

2026-12-15, Apple M1 Pro, 16 GiB, macOS 27.0.1 arm64, OpenCV 5.1.0, Rust 1.99.0 release. Used the same 110 s generated 1080p60 H.264 file and [per-frame protocol](#long-vision-p99-comparison), 10 s warmup, 90 s measured, High Detail 640 × 360, full frame, gamma 1.2, saturation 0.85, 16 virtual points, one Node polling client, no previews or browser. Both binaries include the earlier color optimizations. Compared perspective sampling with automatic selection of affine sampling. Run order was perspective, affine, separate two-thread experiment, affine, perspective. No compilation ran during the paired samples.

| Path | Frames | Skips / overwrites | Vision FPS | Warp P99 ms | Vision P99 ms |
| --- | ---: | --- | ---: | ---: | ---: |
| Perspective 1 | 5,400 | 0 / 0 | 60.00 | 1.899 | 5.658 |
| Affine 1 | 5,399 | 1 / 1 | 59.99 | 1.821 | 5.939 |
| Affine 2 | 5,400 | 0 / 0 | 60.00 | 1.670 | 5.472 |
| Perspective 2 | 5,400 | 0 / 0 | 60.00 | 1.712 | 5.803 |

Pooled nearest-rank timings in ms across each pair of runs.

| Stage | Samples | Median | P95 | P99 | P99.9 | Max |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Warp, perspective | 10,800 | 0.398 | 0.745 | 1.810 | 3.654 | 4.563 |
| Warp, affine | 10,799 | 0.379 | 0.670 | 1.759 | 4.038 | 4.817 |
| Vision, perspective | 10,800 | 3.292 | 4.118 | 5.719 | 7.858 | 9.477 |
| Vision, affine | 10,799 | 3.267 | 4.082 | 5.753 | 8.346 | 19.759 |

Warp P99 fell in both pairs, with higher pooled P99.9. Vision exceeded 10 ms in four affine samples and zero paired baseline samples. The slowest affine frame spent 13.015 ms in spatial analysis and 4.817 ms in warp. A preliminary unpaired baseline overlapping other work had 5,398 samples, two skips and two overwrites, warp P99 2.738 ms and Vision P99 6.753 ms. The tests do not establish an improvement in overall tail latency.

Limiting OpenCV to two threads in a separate affine build gave 5,400 samples, zero skips or overwrites, warp median / P95 / P99 / max of 0.853 / 1.099 / 1.814 / 6.537 ms and Vision 3.728 / 4.596 / 6.126 / 9.785 ms. Kept default threading. Fixed-point remapping differed by up to six byte levels on a high-frequency fixture. The retained paths matched the perspective reference byte for byte across 32 fixture combinations on this Mac. Skewed camera throughput and other OpenCV builds remain unverified.

## CPU fusion experiment

2026-12-15 on Apple M1 Pro, 16 GiB, macOS 27.0.1 arm64, OpenCV 5.1.0, Rust 1.99.0 release. Reused the [long Vision protocol](#long-vision-p99-comparison) and verified the clip hash. Each run used the same 110 s generated 1080p60 H.264 file, High Detail 640 × 360, 64 × 36 grid, full frame, gamma 1.2, saturation 0.85, 16 virtual points, one Node polling client, no previews or browser. Measured sequences 600 through 5999 after 10 s warmup. Rows follow run order. Both baselines used the existing OpenCV affine path. Each prototype ran once per scheduling policy.

The full prototype sampled four input neighbors per output pixel with precomputed axis coordinates, rounded to BGR8, corrected color and accumulated linear RGB and chroma immediately. The partial prototype kept the whole-frame OpenCV warp and fused correction with accumulation. The tiled prototype called OpenCV separately for each strip before the combined color loop. All three divided the output into six 60-row strips, using either six new scoped threads per frame or six tasks on the macOS dispatch pool. All retained both preview buffers and bar detection. A cropped active rectangle would require recomputing the grid in these prototypes.

Preparation covers warp through spatial analysis, including bar detection, summed per frame before computing percentiles. All times are nearest-rank milliseconds. CPU is the median of 100 service samples from the broader client polling interval. The service measures process use across cores.

| Run | Frames | Skips / overwrites | CPU % | Prep P99 | Vision median | P95 | P99 | P99.9 | Max | >10 ms |
| --- | ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Baseline 1 | 5,400 | 0 / 0 | 84.7 | 3.563 | 3.276 | 4.101 | 5.145 | 7.399 | 10.942 | 2 |
| Full, threads | 5,400 | 0 / 0 | 109.5 | 7.070 | 3.719 | 4.939 | 8.497 | 10.874 | 13.742 | 15 |
| Partial, threads | 5,400 | 0 / 0 | 117.4 | 8.679 | 3.471 | 7.203 | 10.214 | 13.314 | 15.632 | 64 |
| Tiled, threads | 5,398 | 2 / 2 | 108.5 | 7.250 | 3.482 | 4.828 | 8.733 | 12.335 | 16.170 | 29 |
| Partial, pool | 5,400 | 0 / 0 | 109.0 | 6.597 | 3.272 | 4.474 | 8.117 | 13.021 | 19.451 | 18 |
| Full, pool | 5,399 | 1 / 1 | 107.7 | 7.380 | 3.610 | 5.171 | 8.836 | 12.845 | 14.233 | 25 |
| Baseline 2 | 5,399 | 1 / 1 | 92.9 | 5.333 | 3.360 | 4.494 | 7.072 | 10.540 | 14.849 | 7 |

A seeded 1080p noise fixture exposed differences that averages hide. Full fusion changed 1,709 of 691,200 rectified bytes by one level, 1,620 corrected bytes by up to two levels and 1,053 of 2,304 cell colors. Maximum absolute linear channel error was 0.000159 rounded up. Tiling changed 657 rectified bytes and 457 cell colors. Partial fusion matched both buffers, cell RGB, weights, brightness and saturation exactly on this fixture.

A separate release test interleaved four kernels on that same in-memory frame without capture or clients, 60 warmups then 600 samples each. It used the same six scoped threads per frame. With identical custom bilinear sampling and identical outputs, two passes (sample first, then correct and accumulate) took 0.701 / 0.728 / 0.933 ms median / P95 / P99, compared with 0.797 / 0.825 / 0.986 ms for one pass. With whole-frame OpenCV sampling, separate correction and accumulation took 0.744 / 0.995 / 1.122 ms versus 0.733 / 1.013 / 1.096 ms combined. These tight-loop timings exclude downstream analysis and frame pacing.

Kept the current path. Both baseline runs had lower Vision P99 and CPU use than every prototype. Baseline P99 varied substantially between runs, so the exact penalty is uncertain. This comparison covers axis-aligned scaling with correction enabled. Skewed camera input, other profiles, disabled correction and live previews remain unmeasured.

## AArch64 NEON

2026-12-15, Apple M1 Pro, 16 GiB, macOS 27.0.1 arm64, Rust 1.99.0, OpenCV 5.1.0. The comparison uses the affine warp path in both builds. The original Rust correction loop already compiled to some vector instructions. The new implementation looks up the same float tables, corrects eight BGR triples per store and computes four saturation fractions together. It preserves the order of per-channel additions and uses the original loops for incomplete blocks. No new threads, full-frame buffers or approximate reciprocals. Default correction still bypasses the entire stage.

Single-threaded optimized Rust harness, one deterministic pseudo-random BGR frame per size, no clients or capture, zero replay drops. Alternated order for 60 warmup and 600 measured pairs per size. Correction includes cloning the input with gamma 1.2 and saturation 0.85. Spatial uses the original full frame independently. Checked identical output bytes, grid RGB and saturation. Times in **microseconds**, median / P95 / P99.

| Profile | Correction original | Correction NEON | Spatial original | Spatial NEON |
| --- | ---: | ---: | ---: | ---: |
| Balanced 240 × 135 | 43 / 43 / 47 | 35 / 36 / 39 | 47 / 48 / 52 | 33 / 35 / 36 |
| Quality 320 × 180 | 72 / 75 / 85 | 59 / 61 / 65 | 83 / 86 / 101 | 59 / 62 / 67 |
| High Detail 640 × 360 | 273 / 278 / 295 | 219 / 225 / 237 | 334 / 339 / 362 | 237 / 242 / 256 |

Release service runs used the [long Vision protocol](#long-vision-p99-comparison), the same hash-verified 110 s generated 1080p60 H.264 file, High Detail, 64 × 36 grid, same correction, 16 virtual points, one Node polling client, no previews or browser. Original first, then NEON, 10 s warmup followed by 90 s measured per build. Times in **milliseconds**, median / P95 / P99 / maximum.

| Stage | Original | NEON |
| --- | ---: | ---: |
| Correction | 0.704 / 0.882 / 1.194 / 7.466 | 0.578 / 0.742 / 1.216 / 6.752 |
| Spatial | 0.835 / 1.056 / 1.402 / 6.896 | 0.597 / 0.767 / 1.059 / 3.759 |
| Vision | 3.251 / 4.099 / 6.187 / 12.317 | 2.949 / 3.779 / 6.267 / 15.583 |

Both intervals covered 5,400 frames each, zero skips or overwrites. The per-frame sum of Correction and Spatial fell from 1.540 to 1.181 ms median and from 2.556 to 2.234 ms P99. Vision P99 rose 0.080 ms. Warp took 12.496 ms on the slowest NEON frame. The count above 10 ms fell from six to five. Neither run exceeded 16.67 ms. Over the broader polling window, 100 valid samples per run gave median process CPU of 84.55% and 85.75% of one core and RSS of 165.5 and 161.4 MiB respectively. One pair does not establish a process CPU saving or a tail latency improvement.

The optimized path is selected at compile time for AArch64 with NEON. Other targets including 32-bit ARM retain the portable loops. Repeat on the intended Linux board with sustained capture, monitoring clocks, thermals and drops. Start with Balanced at 1080p30. These Mac measurements cannot predict board performance.

## Vision tail profiling

2026-12-15, Apple M1 Pro, 16 GiB, macOS 27.0.1 arm64, Rust 1.99 release, OpenCV 5.1 with TBB. Same [NEON setup](#aarch64-neon), hash-verified generated 110 s H.264 1080p60 file, High Detail, 16 virtual points, one Node polling client, no previews or browser. Two consecutive 90 s intervals after 10 s warmup. The temporary profiler measured elapsed time inside cv::warpAffine and calling-thread CPU time at every Vision boundary. Vision starts inside the blocking task and excludes dispatch and capture. CPU percentages are process medians over the broader polling window, relative to one core.

| OpenCV thread setting | Frames | Skips / overwrites | CPU | Vision P50 / P95 / P99 / max, ms | Warp P50 / P95 / P99 / max, ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| Default 8 | 5400 | 0 / 0 | 84.5% | 2.924 / 3.769 / 5.867 / 13.439 | 0.386 / 0.758 / 2.327 / 8.809 |
| Global limit 1 | 5399 | 1 / 1 | 39.7% | 3.513 / 4.822 / 6.580 / 16.322 | 1.339 / 1.878 / 3.022 / 7.450 |

Rank the 54 slowest frames by the stage with the largest excess over its own run median. At default settings warp led on 46, spatial on four, correction on three and highlights on one. Warp contributed 61.8% of the combined excess over the sum of stage medians. Among the 46, median time inside cv::warpAffine was 2.791 ms versus 0.337 ms across the run. The rest of the warp stage took 0.099 ms median on those 46. The earlier uninstrumented NEON run had 47 warp-led frames and zero shared frame numbers in the two slowest sets. This argues against a repeatable scene trigger.

Across the default slowest 54, elapsed time exceeded calling-thread CPU by 124.3 ms in aggregate, including 85.6 ms during warp. The gap exceeded 1 ms on 38 frames. On frame 1454 warp took 8.809 ms with 1.007 ms of calling-thread CPU. The worst Vision frame (1467) instead accumulated 8.997 ms of gaps across stages. A separate 15 s macOS sample at 1 ms intervals confirmed the warpAffine to parallel_for_ to TBB path, including task execution and backoff. Samples were independent of the ranked frames. Other threads can do useful work while the caller waits. The clock difference cannot distinguish preemption from synchronization.

With one OpenCV thread, warp led on 27 frames and the total gap exceeded 1 ms on 50. The global setting affects other OpenCV operations too. Parallel scheduling alone does not explain the spikes. Keep the current setting pending a board-specific test with Linux scheduler traces, core frequency and thermal data.

## Auto during music playback

2026-12-28, macOS arm64 development Mac, release build, default features. A temporary variant of [the Auto integration test](../src/lighting/music.rs) toggled only Vision suspension in the same optimized executable. No browser, preview clients, physical outputs or external server. Four virtual points, Auto with Halo music brightness set to zero to distinguish profiles, synthetic MovingObject 640 × 360 at 30 FPS, 320 × 180 analysis. The initial movie frame had to produce light. After switching to synthetic music and settling for 300 ms, each run injected 80 level samples 50 ms apart and then cleared the feed.

| Run | Vision during music | Frames captured / analyzed | Capture overwrites | Process CPU | Tick samples | Tick P50 / P95 (ms) | Return to movie (s) |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| A1 | Running | 124 / 124 | 0 | 18.48% | 268 | 0.0185 / 0.0458 | 1.161 |
| B1 | Suspended | 124 / 0 | 0 | 4.04% | 269 | 0.0121 / 0.0428 | 1.182 |
| B2 | Suspended | 124 / 0 | 0 | 4.83% | 268 | 0.0179 / 0.0460 | 1.176 |
| A2 | Running | 124 / 124 | 0 | 17.40% | 268 | 0.0180 / 0.0543 | 1.159 |

CPU and frame counts cover the sample injection interval. Tick timings include startup through the end of injection and measure engine work only. Return time runs from feed clear to the first nonzero current video output, including the 1.2 s hold measured from the last music sample. All four runs resumed. These short trials isolate the cost of processing unused frames. They do not predict savings at 5–7 FPS, physical latency or CPU on NixOS.

## Lumo UDP standby

2026-12-28 on Apple M1 Pro, macOS arm64, Darwin 27.0.0. Three release builds on the same host with the same test input. Auto with the Music Assistant endpoint set to loopback and no server running, movie Aurora, four default virtual points, no browser, previews or hardware. One local Node client changed the configuration and sampled status and performance at measurement boundaries. CPU is process time as a percentage of one core. Each no-input condition settled for 16 seconds and was measured for six seconds. One run per build, so small differences may be noise.

| Receive timeout | No signal, standby disabled | No signal, standby enabled | Standby Vision / lighting samples |
| --- | ---: | ---: | ---: |
| Fixed 5 ms | 1.28% | 1.17% | 0 / 0 |
| 100 ms between frames | 1.42% | 0.67% | 0 / 0 |
| 100 ms after 250 ms idle, 5 ms while streaming | 1.24% | 0.95% | 0 / 0 |

All three reported processing inactive and an unchanged output timestamp in standby. With standby still enabled, the client replayed the 240 × 136 [synthetic LUM1 fixture](../src/capture/lumo_udp/lumo.udp) with increasing sequence numbers over loopback, 41 packets per frame. Sixty frames used repeating intervals of 200, 143, 167, 155 and 190 ms. Each run returned to standby after input loss and was active again at the check 120 ms after one new frame.

| Receive timeout | Sent / analyzed / first outputs | Missing outputs | Vision P50 / P95 (ms) | Lighting samples | Tick P50 / P95 (ms) | Receipt to first output P50 / P95 / max (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Fixed 5 ms | 60 / 60 / 60 | 0 | 0.959 / 1.645 | 616 | 0.0153 / 0.0408 | 10.196 / 17.959 / 18.703 |
| 100 ms between frames | 60 / 60 / 60 | 0 | 0.977 / 1.843 | 611 | 0.0146 / 0.0337 | 10.453 / 22.070 / 25.239 |
| 100 ms after 250 ms idle | 60 / 60 / 60 | 0 | 0.932 / 1.499 | 616 | 0.0141 / 0.0370 | 10.305 / 17.174 / 25.446 |

The final implementation changes the timeout only when entering or leaving idle. The socket wakes immediately on a datagram. An idle cancellation can wait up to the longer timeout plus scheduling delay. Latency ends at virtual output and excludes packet assembly, the remainder of the intentional lighting transition and physical transmission. These results do not measure Wi-Fi, NixOS or a real TV.
