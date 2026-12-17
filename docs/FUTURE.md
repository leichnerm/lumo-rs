# Deferred work

These items are outside the first release. Preserve the listed boundaries without building unused implementations.

| Direction | Extension point and first validation |
| --- | --- |
| Additional streaming providers | Evaluate Govee DreamView through the output provider interface. Measure physical response separately. |
| TV power | Use Home Assistant state to request start and stop. Decide how manual control takes priority. No darkness-based standby in MVP. |
| White, CCT, RGBW, RGBWW | Convert desired color and intensity using device capability ranges. Test brightness-only fallback and temperature limits. |
| Strip extensions | Add bends to virtual straight strips and validate physical controller support separately. |
| Spot and area lights | Add direction, beam angle and emitting surface to geometry independently of RGB support. |
| Physical simulation | Use room dimensions, emitter orientation, material response and reflections. Validate against measurements before presenting quantitative predictions. |
| Linux and Raspberry Pi class ARM64 | Verify capture backend, OpenCV packaging and sustained CPU use. Benchmark reduced grid and analysis rates with rendering on a remote browser. |
| Other inputs | Add RTSP, HDMI capture or desktop sources behind VideoSource. Test timing, disconnects and frame ownership. |
| Calibration | Serve local test colors on the TV and estimate a correction profile from paired observations. |
| Feedback and overlays | Study reflected lamp light, masks, subtitle suppression and static logos on controlled clips. MVP detects black bars only. |
| Room features | Revisit furniture, viewer-aware sampling, saved layouts, profiles and import/export after the single configuration is stable. |
| Distribution | Consider installers, tray integration, containers, localization and optional accelerators after measuring deployment needs. |

The initial service remains local. Keep real device credentials and physical commands out of synthetic tests.
