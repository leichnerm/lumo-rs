# Product contract

Lumo follows where colors appear on a TV, how bright the scene is and how quickly it changes. A user can choose a slow wash of color or a close response to brief flashes. No object recognition is required.

This document defines release scope. Algorithm constants, wire formats and implementation details described as proposals in the technical chapters are starting points for validation. [Roadmap](ROADMAP.md) tracks actual completion.

## First release

One local macOS service owns one active source, one TV, one saved room and one set of lighting controls. The reference setup is Apple Silicon with a static USB Logitech Brio 4K. Virtual RGB point lights are the default. The room also supports virtual RGB panel assemblies, addressable RGB matrices and straight LED strips with addressable RGB, shared RGB or fixed tint. Optional local WLED controllers mirror one addressable RGB strip or matrix each. Optional local Hue Entertainment and Yeelight Music Mode adapters mirror mapped points to physical lamps. The engine continues while the browser is closed. No cloud services, external assets at runtime or physical lamp commands are required.

| Setting | Initial behavior |
| --- | --- |
| First launch | Running synthetic demo, Cinematic, four lights |
| Room | 5 m wide, 4 m deep, 2.7 m high, 65-inch 16:9 screen |
| Camera default | 1280 × 720 at 30 FPS if available |
| Performance reference | 1920 × 1080 at 60 FPS |
| Service input ceiling | 3840 × 2160 at 60 FPS, subject to source and host |
| Analysis default | 320 × 180 rectified image, 32 × 18 color cells, up to 60 FPS. Optional fixed profiles up to 640 × 360 and 64 × 36 |
| Dark scenes | Retain last reliable hue, dim toward a configurable 5% floor, allow zero |
| Access | Controls on private LAN and loopback port 8080 with optional password. Separate read-only device screens always available on private IPv4 LAN |

The [Brio specification](https://secure.logitech.com/content/dam/logitech/en_eu/video-collaboration/pdf/brio-datasheet.pdf#page=2) lists 4K at 30 FPS and 1080p at 60 FPS. Offer only modes negotiated with the source within the service ceiling. Do not infer 4K60 support from the camera name.

## Experimental extension

[Music Assistant and automatic standby](MUSIC.md) adds an optional music input and signal-driven processing for video, music or both. Manual Off blocks automatic wake.

## Acceptance journeys

1. **Explore without hardware.** Start with no config or camera. A moving test scene appears on the TV. Moving a lamp changes its sampled region and output. Switching to Fixed isolates the selected lamp.
2. **Calibrate.** Choose a camera, freeze the preview and align corners. Check perspective and color against the original. Resume live preview. Restart and verify the same calibration on the same source.
3. **Tune.** Play a repeatable clip. Compare Natural, Cinematic and Vibrant. Change global dynamics and override one light. Check local and global flashes separately. Disable flashes and verify the base colors still follow the scene.
4. **Control.** Turn processing off explicitly, then back on. A black frame is valid input and never turns processing off. Close the browser while running and reconnect to current output.
5. **Recover.** Disconnect the camera, observe a warning and fade, then reconnect. Confirm recovery without restarting or losing edits. Verify a missing camera can be replaced with a file or demo.
6. **Inspect.** Use a split-color pattern to explain each light from its sampling map, palette, output and timing. Verify preview load does not create an accumulating backlog.

See [UI](UI.md) for interaction details, [Roadmap](ROADMAP.md) for release gates and [Future](FUTURE.md) for exclusions.
