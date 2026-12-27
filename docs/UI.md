# Web experience

Build a locally served React application with TypeScript, Vite, Tailwind CSS, shadcn/ui and Zustand. Use React Three Fiber with Three.js for the room. Use English copy, compact controls, graphite surfaces, thin dividers and restrained animation. Scene colors provide the main accents. Embed fonts and assets locally.

## Shared shell

The sticky header groups navigation, active source, capture status and the accessible processing switch. Choose a test pattern directly from the source selector. Use Source settings for camera, local video and capture mode configuration. Selecting another test pattern saves the source without leaving the current view. The telemetry link shows measured capture FPS and processing latency while streaming and opens Inspector. On compact layouts the Inspector link remains available in the navigation. Distinguish requested On from unavailable hardware. Off is an explicit user action. A black picture never toggles it.

### Automatic standby controls

The header switch tracks requested power. **Standby** leaves wake armed and the room shows **Standby · Processing off**. Manual Off disarms wake. The header shows Music or Hybrid when the visualizer drives lighting.

Use **Source settings** for [input mode](MUSIC.md#choosing-the-input), Automatic standby, the Music Assistant IPv4 address, connection status and effect. Choosing a test pattern directly from the header switches to Video. A running demo or continuously streaming camera keeps video present.

See the [interface system](../.interface-design/system.md) for color, typography and spacing decisions.

Load effective configuration and status before applying edits. Show live feedback during a gesture and persist after it ends. Surface saving, unsaved, connection loss and recovery states. Allow individual resets. Confirm full reset before restoring demo defaults. Reconnect to current state without replaying stale edits. Keep controls keyboard accessible with names, visible focus, values and units.

## Workspace

The main navigation opens Workspace, Devices, Camera or Inspector. Workspace pairs one 3D viewport with a Lighting, Room or Inspector panel. Existing `#live` and `#room` links select those panels. Switching between them preserves the camera view, lamp selection, room undo history and any unsaved lighting values. Only Room enables editing and subscribes to the selected light's sampling map.

### Lighting

The room occupies most of the viewport. Put the current palette below it. Show brightness, dynamics, saturation, mode and flash enablement on the right. Expand advanced settings for floor, attack, release, cut response, flash sensitivity, intensity and timing. Show inherited values clearly on selected lights.

The virtual lamps respond to slider movement during the gesture. Save once on pointer release or after a short pause in keyboard input. Save color mode and flash changes immediately. Commit advanced numeric values on Enter or blur. Show save status beside the Lighting title and offer a retry after a failed write. If the underlying revision changes, offer to load current settings. A disconnected browser leaves the pending edit available for review when it reconnects.

On phones keep the room visible above the main controls. Make power, brightness and dynamics usable by touch without horizontal scrolling. Camera calibration, Room editing and Inspector target large displays.

### Room editing

Edit a single room in meters, TV diagonal in inches and TV position. Render walls, floor, ceiling, adjustable background light and the corrected TV preview as a texture. Hide obstructing walls. Use point lighting and soft bloom. Treat surface brightness as a qualitative preview. Rendering does not feed back into scene analysis.

Clear **TV preview** in the Lighting or Room toolbar to stop requesting corrected frames and blank the virtual TV. This also works in fullscreen. Light updates, the sampling map and source processing continue independently. The switch defaults to on and is stored in this browser when local storage is available.

Choose **Add strip** in Room. Count, spacing, mode, angles and XYZ center share a preview. **Apply strip** saves all fields together. **Reset** discards the preview. Moving or rotating with the 3D tool, selecting another light or saving another light property also saves valid strip edits. Use **Undo** to restore the previous layout.

Use **Above**, **Below**, **Left** or **Right** to place a strip 6 cm beyond the TV edge. Orientation presets keep the current center where possible. **Reverse LEDs** swaps the two ends. Drag the angle sliders or use the **Rotate** rings in the viewport for 1° increments. **Move** restores the XYZ handles. When a strip would cross a wall, the editor shifts its center to fit and shows the resulting coordinates. An oversized strip shows the required and available distances along the affected axis. The wireframe marker indicates LED 1. The live color bar follows strip order. All three modes use the same luminous pixels and transparent gaps as matrices in the 3D view. Up to five point lights per strip approximate surface illumination within the shared 16-light preview budget.

Choose **Add matrix** for a virtual addressable RGB grid. The default is 8 × 8 with 40 mm spacing, reduced to fit the room or remaining LED budget. Set columns, rows, spacing and wiring, then choose **Apply matrix**. The live grid shows the panel in its original orientation with LED 1 at the top left. The 3D view shows the installed orientation. Each LED appears as a small colored square with a soft halo and open space between pixels. Click anywhere in the grid to select it. The preview boosts dim colors and reduces wall spill for visibility. These adjustments affect only the 3D view. Use Yaw, Roll and Tilt or the rotation rings to turn the panel. TV presets reset the angles and allow 6 cm between the TV and the nearest LED centers when space permits. Matrices share strip editing, undo and preview limits.

Choose **Add panel** in Room. Set the first shape, then choose **Attach shape** and click a + on the diagram. Select any numbered panel to branch from it. Only free edges with space for the chosen shape appear. **Remove last** reverses the latest attachment. **Side (mm)** resizes all panels together. Use **Apply panels** to save. Move, rotate, duplicate and undo operate on the whole assembly.

Select a single 3D point light to assign or detach devices. The chooser shows the current light for each device. Confirm moving an assigned device to another light. Undoing light deletion restores its assignments for devices that are still unassigned.

Provide orbit, top, front and side views plus a clean fullscreen preview. No viewer-position model. Support add, name, drag, XYZ gizmo, numeric entry, grid and surface snapping, duplicate, delete, multi-select and undo/redo. Group each drag into one undo action. Preserve stable IDs across history changes and allocate fresh IDs on duplication.

Double-tap or double-click the same 3D marker within 400 ms to identify the light. The engine alternates white and black every 250 ms for three cycles while the underlying scene continues. The gesture works across workspace modes and in fullscreen.

Selecting a lamp shows its effective heatmap on the TV, local color, ambient color, output, brightness and flash intensity. Update as the lamp moves. Offer [five mappings](LIGHTING.md#colormapping), a region editor for Custom and a color picker for Fixed. Expose sampling radius, ambient blend, RGB correction and overrides for intensity, saturation, dynamics and flash sensitivity. Show mixed values during multi-select.

## Devices

Under Integrations select Matter to open its editor. Turning it on does not
open commissioning. Choose the optional lights before pairing. The pairing
view displays the QR code, manual code, countdown and Cancel pairing.
Paired networks display fabric labels or vendor IDs. Reset pairings requires
confirmation and clears Matter credentials while preserving lighting settings.

Devices (`#devices`) lists named outputs and their assigned lights. Add a screen, select a Yeelight RGB lamp by discovery or private IPv4 address, or pair a Philips Hue bridge and add individual channels from the saved Entertainment area. Edit the device name, brightness, Yeelight address or Hue channel here. Assigned Yeelight lamps show connection status in the editor. Each saved screen has a local QR code and direct link. The screen fills the viewport with its assigned color and offers SDR and optional HDR PNG at 1× to 4× gain. The mode selector and translucent fullscreen button disappear in fullscreen.

## Camera

Camera opens with the source frame and corner controls. Freeze holds only the raw frame in a local canvas. Focus or drag a handle to see a magnified crop. Each arrow press moves the handle by one source pixel. Rectified and corrected previews use the saved calibration. Apply calibration before returning to Room. Source settings and automatic calibration follow the preview.

1. Select Camera, Video File or Test Pattern. Offer local clips with looping and all eight [fixtures](VISION.md#reproducible-inputs). Display requested and negotiated mode separately.
2. For a camera expose available exposure, white balance, focus, gain, anti-flicker, brightness and contrast controls. Offer auto-to-manual locking when supported. Explain unavailable controls inline.
3. Display raw and rectified previews together. Freeze a preview to adjust four ordered handles. Show a magnifier and support arrow-key nudging. Convert displayed pixels to source coordinates accounting for preview padding. Reject invalid geometry with an inline explanation.
4. Adjust inset and compare before and after correction. Expose gamma, saturation, contrast, black level, RGB gains and white balance. Distinguish software correction from device controls.
5. Show the detected black bars. If a camera is unavailable, retain the configuration and offer a source switch. Do not silently substitute synthetic input during a live session.

## Inspector

The header telemetry link opens Performance (`#inspector`). Performance polls the service once per second while open. Scene (`#inspector/scene`) shares the palette's scene data and shows the spatial map and counters. Frames (`#inspector/frames`) opens three MJPEG streams. Leaving Frames or entering fullscreen stops all three. Browser history restores the selected section.

Arrange raw, rectified and corrected images alongside grid, palette, luminance changes, flash map and crop boundaries. Show frame IDs, actual capture and processing rates, drop counters, frame age, per-stage timings and receipt-to-output latency. Label intentional smoothing separately. Subscribe only to visible preview stages. Release streams on navigation.

The Performance panel saves the analysis profile on selection. Show the rectified size and frame rate cap for fixed profiles, including Detail and High Detail. Capture mode is selected in Camera.

## Review scenarios

Check the hardware-free demo, keyboard calibration, conflict between two tabs, phone Live controls, loss and restoration of the backend, unsupported camera controls, room editing with 16 lights and a fullscreen preview without editor overlays. Verify the [product journeys](PRODUCT.md#acceptance-journeys) before release.

## Music Studio

The Music Studio tab at `#music` combines the room viewport, spectrum meter, estimated tempo and [layer editor](MUSIC.md#music-studio). Live reflects backend output. Test edits speaker positions with the translation gizmo. Demo offers an isolated mixed fixture scene. Apply scene commits the draft with revision checking. Reload discards a stale draft when another client edits settings.
