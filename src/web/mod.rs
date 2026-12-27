mod auth;
use crate::output::wled;
mod calibration;
mod screens;
pub use auth::{LanAccess, print_password_hash};

use std::{
    fs::File,
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    body::Body,
    extract::{
        DefaultBodyLimit, Path, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use rust_embed::RustEmbed;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{Mutex, watch};

use crate::{
    capture::{Capture, CaptureStatus},
    config::{self, Lighting, Settings, Source},
    lighting::{self, Output},
    vision::{SceneState, Vision},
};

#[derive(RustEmbed)]
#[folder = "frontend/dist"]
struct Assets;

use crate::smart_home::{self, Command, Controls};

#[derive(Clone)]
struct App(Arc<Inner>);

struct Inner {
    input: watch::Sender<crate::music::Command>,
    activity: watch::Receiver<lighting::music::Activity>,
    screens: watch::Receiver<Option<SocketAddr>>,
    hue: Arc<Mutex<crate::output::setup::Setup>>,
    path: PathBuf,
    config_lock: Arc<File>,
    address: SocketAddr,
    access: Option<LanAccess>,
    snapshot: watch::Sender<Snapshot>,
    controls: watch::Sender<smart_home::State>,
    shutdown: watch::Receiver<bool>,
    writer: Mutex<()>,
    target: calibration::Target,
    metrics: Arc<crate::performance::Metrics>,
    capture: Capture,
    vision: Vision,
    lights: watch::Receiver<Option<Arc<Output>>>,
    vision_settings: watch::Sender<Arc<Settings>>,
    identify: watch::Sender<Option<lighting::Identification>>,
    lighting_preview: watch::Sender<Option<lighting::Preview>>,
}

#[derive(Clone)]
struct Snapshot {
    settings: Arc<Settings>,
    desired_running: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    #[serde(flatten)]
    activity: lighting::music::Activity,
    flow_available: bool,
    desired_running: bool,
    state: &'static str,
    revision: u64,
    source: Source,
    fps: Option<f64>,
    latency_ms: Option<f64>,
    capture: CaptureStatus,
}

impl Snapshot {
    fn status(&self, capture: &CaptureStatus, activity: lighting::music::Activity) -> Status {
        Status {
            activity: if self.desired_running {
                activity
            } else {
                Default::default()
            },
            flow_available: cfg!(feature = "flow"),
            desired_running: self.desired_running,
            state: if self.desired_running {
                capture.state
            } else {
                "off"
            },
            source: self.settings.source.clone(),
            revision: self.settings.revision,
            fps: self.desired_running.then_some(capture.fps).flatten(),
            latency_ms: None,
            capture: capture.clone(),
        }
    }
}

// Ask the routing table for the outbound interface without sending a datagram.
fn lan_ip() -> Option<std::net::Ipv4Addr> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if ip.is_private() => Some(ip),
        _ => None,
    }
}

type LightFeed = watch::Receiver<Option<Arc<Output>>>;

pub fn router(
    path: PathBuf,
    config_lock: File,
    settings: Settings,
    address: SocketAddr,
    access: Option<LanAccess>,
    setup: crate::output::setup::Setup,
) -> (
    Router,
    watch::Sender<bool>,
    LightFeed,
    Vec<Box<dyn crate::output::Provider>>,
    impl Controls,
) {
    let (shutdown, shutdown_rx) = watch::channel(false);
    let metrics = Arc::new(crate::performance::Metrics::default());
    let (input, command) = watch::channel(crate::music::Command::new(
        settings.input,
        true,
        Default::default(),
    ));
    let audio = crate::music::start(command.clone(), shutdown_rx.clone());
    let (status, activity) = watch::channel(lighting::music::Activity::default());
    let capture = Capture::start(
        settings.source.clone(),
        settings.input.mode != config::InputMode::Music,
        metrics.clone(),
    );
    let settings = Arc::new(settings);
    let (vision_settings, vision_rx) = watch::channel(settings.clone());
    let vision = Vision::start(
        capture.frames(),
        vision_rx.clone(),
        shutdown_rx.clone(),
        metrics.clone(),
    );
    let (lighting_preview, preview_rx) = watch::channel(None);
    let (identify, identify_rx) = watch::channel(None);
    let light_output = lighting::start(
        vision.clone(),
        vision_rx.clone(),
        preview_rx,
        identify_rx,
        lighting::music::Inputs {
            command,
            audio,
            capture: capture.status.subscribe(),
            status,
        },
        shutdown_rx.clone(),
        metrics.clone(),
    );
    let (snapshot, _) = watch::channel(Snapshot {
        settings,
        desired_running: true,
    });
    let (provider, screens) =
        screens::start(address.port(), vision_rx.clone(), shutdown_rx.clone());
    let mut managed: Vec<Box<dyn crate::output::Provider>> = vec![Box::new(provider)];
    let (yeelight, connections) = crate::output::yeelight::Yeelight::new(vision_rx.clone());
    managed.push(Box::new(yeelight));
    let (controller, tests, status) = wled::Controller::new(vision_rx.clone());
    managed.push(Box::new(controller));
    managed.extend(setup.provider(vision_rx));
    let controls = watch::channel(snapshot.borrow().controls(false)).0;
    let app = App(Arc::new(Inner {
        input,
        activity,
        screens,
        hue: Arc::new(Mutex::new(setup)),
        path,
        config_lock: config_lock.into(),
        address,
        access,
        controls,
        snapshot,
        shutdown: shutdown_rx,
        writer: Mutex::new(()),
        target: calibration::Target::default(),
        metrics,
        capture,
        vision,
        lights: light_output.clone(),
        vision_settings,
        lighting_preview,
        identify,
    }));

    // Matter subscribers must see the selected levels even when Auto changes
    // activity without a configuration write.
    let weak = Arc::downgrade(&app.0);
    let mut changes = app.0.activity.clone();
    tokio::spawn(async move {
        while changes.changed().await.is_ok() {
            let Some(inner) = weak.upgrade() else { break };
            let app = App(inner);
            app.publish_controls(&app.0.snapshot.borrow());
        }
    });

    let api = Router::new()
        .route("/config", get(get_config).patch(patch_config))
        .route(
            "/lighting/preview",
            put(put_lighting_preview).delete(clear_lighting_preview),
        )
        .route("/status", get(get_status))
        .route("/matter", get(matter_status).post(matter_command))
        .route("/hue", post(hue))
        .route(
            "/yeelight",
            get(move || async move { Json(connections.borrow().clone()) }),
        )
        .route(
            "/wled",
            get(move || async move { Json(status.borrow().clone()) }),
        )
        .route(
            "/wled/test",
            post(move |Json(test): Json<wled::Test>| async move {
                match tests.try_send(test) {
                    Ok(()) => StatusCode::NO_CONTENT,
                    Err(_) => StatusCode::SERVICE_UNAVAILABLE,
                }
            }),
        )
        .route("/wled/discover", post(discover_wled))
        .route("/wled/info", post(wled_info))
        .route("/yeelight/discover", post(discover_yeelight))
        .route(
            "/screens",
            get(|State(app): State<App>| async move {
                Json(
                    app.0
                        .screens
                        .borrow()
                        .map(|addr| format!("http://{addr}/screen/")),
                )
            }),
        )
        .route(
            "/performance",
            get(|State(app): State<App>| async move { Json(app.0.metrics.report()) }),
        )
        .route("/running", put(put_running))
        .route("/events", get(events))
        .route("/preview/{stage}", get(preview))
        .route("/preview/corrected.jpg", get(corrected_jpeg))
        .route("/scene", get(scene))
        .route("/lights", get(lights))
        .route("/studio/preview", post(studio_preview))
        .route("/lights/{id}/identify", post(identify_light))
        .route(
            "/lights/{id}/weights",
            get(light_weights).post(draft_light_weights),
        )
        .route("/camera/devices", get(devices))
        .route("/calibration/target.mjpeg", get(calibration::stream))
        .route("/calibration/airplay", post(calibration::airplay))
        .route("/calibration/stage", get(calibration::stage_events))
        .route("/calibration/run", post(calibration::run))
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(middleware::from_fn_with_state(
            app.clone(),
            auth::require_session,
        ))
        .route("/session", post(auth::login))
        .layer(DefaultBodyLimit::max(64 * 1024));

    let router = Router::new()
        .nest("/api", api)
        .route("/", get(index))
        .route("/calibration.mp4", get(calibration::video))
        .route("/assets/{*path}", get(asset))
        .layer(middleware::from_fn_with_state(
            app.clone(),
            auth::check_host_and_origin,
        ))
        .with_state(app.clone());
    (router, shutdown, light_output, managed, app)
}

async fn matter_status(
    axum::Extension(manager): axum::Extension<crate::matter::Manager>,
) -> impl IntoResponse {
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(manager.status()),
    )
}
async fn matter_command(
    axum::Extension(manager): axum::Extension<crate::matter::Manager>,
    Json(action): Json<crate::matter::Action>,
) -> Result<impl IntoResponse, ApiError> {
    let result = manager
        .update(action)
        .await
        .map_err(|message| ApiError(StatusCode::CONFLICT, message.into()))?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(result)))
}

async fn discover_wled() -> Response {
    match tokio::task::spawn_blocking(wled::discover).await {
        Ok(Ok(found)) => Json(found).into_response(),
        _ => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}

async fn wled_info(Json(ip): Json<std::net::Ipv4Addr>) -> Response {
    match tokio::task::spawn_blocking(move || wled::info(ip)).await {
        Ok(Ok(info)) => Json(info).into_response(),
        _ => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"Cannot read WLED info. Check the private IPv4 address and HTTP access."})),
        ).into_response(),
    }
}

async fn discover_yeelight() -> Response {
    match crate::output::yeelight::discover().await {
        Ok(lamps) => Json(lamps).into_response(),
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"error":"Could not search the LAN. Enter a lamp address manually."})),
        )
            .into_response(),
    }
}

async fn hue(
    State(app): State<App>,
    Json(command): Json<crate::output::setup::Command>,
) -> Response {
    let Ok(mut setup) = app.0.hue.clone().try_lock_owned() else {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error":"Hue setup is busy. Try again."})),
        )
            .into_response();
    };
    match tokio::task::spawn_blocking(move || setup.execute(command)).await {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":e.to_string()})),
        )
            .into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn get_config(State(app): State<App>) -> Json<Arc<Settings>> {
    Json(app.0.snapshot.borrow().settings.clone())
}

async fn get_status(State(app): State<App>) -> Json<Status> {
    Json(
        app.0
            .snapshot
            .borrow()
            .status(&app.0.capture.status.borrow(), *app.0.activity.borrow()),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Edit {
    expected_revision: u64,
    changes: Value,
}

async fn patch_config(
    State(app): State<App>,
    Json(edit): Json<Edit>,
) -> Result<Json<Arc<Settings>>, ApiError> {
    commit(app, edit, None).await
}

async fn commit(
    app: App,
    edit: Edit,
    measured_generation: Option<u64>,
) -> Result<Json<Arc<Settings>>, ApiError> {
    save_change(app, Change::Edit(edit), measured_generation)
        .await
        .map(Json)
}

enum Change {
    Edit(Edit),
    Level(&'static str, f64),
}

async fn save_change(
    app: App,
    change: Change,
    measured_generation: Option<u64>,
) -> Result<Arc<Settings>, ApiError> {
    // Own the commit in a task so a disconnected client cannot interrupt publication after a save.
    tokio::spawn(async move {
        let _writer = app.0.writer.lock().await;
        let current = app.0.snapshot.borrow().settings.clone();
        let edit = match change {
            Change::Edit(edit) => edit,
            Change::Level(key, value) => {
                let music = current
                    .input
                    .uses_music_levels(app.0.activity.borrow().music_active);
                let mut patch = json!({(key):value});
                if matches!(key, "brightness" | "dynamics") {
                    let mut levels = json!(current.lighting.levels(true));
                    if music {
                        levels[key] = json!(value);
                        patch = json!({});
                    }
                    patch["musicLevels"] = levels;
                }
                Edit {
                    expected_revision: current.revision,
                    changes: json!({"lighting":patch}),
                }
            }
        };
        if edit.expected_revision != current.revision {
            return Err(ApiError(
                StatusCode::CONFLICT,
                "Settings changed. Reload and retry.".into(),
            ));
        }
        let binds_geometry = edit
            .changes
            .get("calibration")
            .is_some_and(|value| value.get("corners").is_some() || value.get("inset").is_some());
        let mut next = current
            .apply(edit.changes)
            .map_err(|error| ApiError(StatusCode::UNPROCESSABLE_ENTITY, error.to_string()))?;
        if binds_geometry {
            let status = app.0.capture.status.borrow();
            if let Some(generation) = measured_generation
                && (status.generation != generation || status.state != "streaming")
            {
                return Err(ApiError(
                    StatusCode::CONFLICT,
                    "Camera changed during calibration.".into(),
                ));
            }
            next.calibration.reference = match (status.width, status.height) {
                (Some(width), Some(height))
                    if (current.source == next.source || measured_generation.is_some())
                        && matches!(status.state, "streaming" | "ended") =>
                {
                    Some(config::CalibrationReference {
                        source: next.source.clone(),
                        size: [width, height],
                    })
                }
                _ => None,
            };
        }
        let path = app.0.path.clone();
        let next = Arc::new(next);
        let to_save = next.clone();
        let config_lock = app.0.config_lock.clone();
        tokio::task::spawn_blocking(move || {
            let _lock = config_lock;
            config::save(&path, &to_save)
        })
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
        app.0.snapshot.send_modify(|snapshot| {
            app.configure_inputs(&next, snapshot.desired_running);
            snapshot.settings = next.clone();
            app.0
                .vision_settings
                .send_replace(snapshot.settings.clone());
            app.publish_controls(snapshot);
        });
        Ok(next)
    })
    .await
    .map_err(ApiError::internal)?
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LightingPreview {
    owner: [u32; 4],
    expected_revision: u64,
    lighting: Lighting,
}

async fn put_lighting_preview(
    State(app): State<App>,
    Json(edit): Json<LightingPreview>,
) -> Result<StatusCode, ApiError> {
    let _writer = app.0.writer.lock().await;
    let current = app.0.snapshot.borrow().settings.clone();
    if edit.expected_revision != current.revision {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "Settings changed. Reload and retry.".into(),
        ));
    }
    edit.lighting
        .validate()
        .map_err(|error| ApiError(StatusCode::UNPROCESSABLE_ENTITY, error.to_string()))?;
    let now = Instant::now();
    let published = app.0.lighting_preview.send_if_modified(|preview| {
        if preview.as_ref().is_some_and(|active| {
            active.settings.revision == current.revision
                && active.expires > now
                && active.owner != edit.owner
        }) {
            return false;
        }
        *preview = Some(lighting::Preview {
            owner: edit.owner,
            settings: Arc::new(Settings {
                lighting: edit.lighting,
                ..(*current).clone()
            }),
            expires: now + Duration::from_secs(2),
        });
        true
    });
    if !published {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "Another client is previewing lighting.".into(),
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PreviewOwner {
    owner: [u32; 4],
}

async fn clear_lighting_preview(
    State(app): State<App>,
    Json(edit): Json<PreviewOwner>,
) -> StatusCode {
    app.0.lighting_preview.send_if_modified(|preview| {
        if preview
            .as_ref()
            .is_some_and(|preview| preview.owner == edit.owner)
        {
            *preview = None;
            true
        } else {
            false
        }
    });
    StatusCode::NO_CONTENT
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Running {
    running: bool,
}

impl Snapshot {
    fn controls(&self, playing: bool) -> smart_home::State {
        let lighting = &self.settings.lighting;
        let levels = lighting.levels(self.settings.input.uses_music_levels(playing));
        smart_home::State {
            processing: self.desired_running,
            brightness: levels.brightness,
            dynamics: levels.dynamics,
            immersion: lighting.immersion,
        }
    }
}

impl App {
    // Called under the snapshot lock to preserve publication order.
    fn publish_controls(&self, snapshot: &Snapshot) {
        let next = snapshot.controls(self.0.activity.borrow().music_active);
        self.0.controls.send_if_modified(|state| {
            let changed = *state != next;
            *state = next;
            changed
        });
    }

    fn configure_inputs(&self, settings: &Settings, running: bool) {
        self.0.capture.configure(
            &settings.source,
            running && settings.input.mode != config::InputMode::Music,
        );
        self.0.input.send_if_modified(|cmd| {
            let next = crate::music::Command::new(settings.input, running, *cmd);
            let changed = *cmd != next;
            *cmd = next;
            changed
        });
    }

    fn set_running(&self, running: bool) {
        self.0.snapshot.send_if_modified(|snapshot| {
            let changed = snapshot.desired_running != running;
            self.configure_inputs(&snapshot.settings, running);
            if !running {
                self.0.identify.send_replace(None);
            }
            snapshot.desired_running = running;
            self.publish_controls(snapshot);
            changed
        });
    }
}

impl Controls for App {
    fn subscribe(&self) -> watch::Receiver<smart_home::State> {
        self.0.controls.subscribe()
    }

    async fn apply(&self, command: Command) -> anyhow::Result<smart_home::State> {
        let (key, value) = match command {
            Command::Processing(running) => {
                self.set_running(running);
                return Ok(*self.0.controls.borrow());
            }
            Command::Brightness(value) => ("brightness", value),
            Command::Dynamics(value) => ("dynamics", value),
            Command::Immersion(value) => ("immersion", value),
        };
        anyhow::ensure!(
            (0.0..=1.0).contains(&value),
            "Level must be between 0 and 1"
        );
        save_change(self.clone(), Change::Level(key, value), None)
            .await
            .map_err(|error| anyhow::anyhow!(error.1))?;
        Ok(*self.0.controls.borrow())
    }
}

async fn put_running(State(app): State<App>, Json(request): Json<Running>) -> Json<Status> {
    app.set_running(request.running);
    Json(
        app.0
            .snapshot
            .borrow()
            .status(&app.0.capture.status.borrow(), *app.0.activity.borrow()),
    )
}

async fn events(State(app): State<App>, upgrade: WebSocketUpgrade) -> Response {
    upgrade
        .max_message_size(1024)
        .max_frame_size(1024)
        .on_upgrade(move |socket| {
            stream(
                socket,
                app.0.snapshot.subscribe(),
                app.0.capture.status.subscribe(),
                app.0.activity.clone(),
                app.0.shutdown.clone(),
            )
        })
}

async fn stream(
    mut socket: WebSocket,
    mut updates: watch::Receiver<Snapshot>,
    mut capture: watch::Receiver<CaptureStatus>,
    mut activity: watch::Receiver<lighting::music::Activity>,
    mut shutdown: watch::Receiver<bool>,
) {
    loop {
        if *shutdown.borrow() {
            break;
        }
        let status = updates
            .borrow_and_update()
            .status(&capture.borrow_and_update(), *activity.borrow_and_update());
        let payload = json!({ "version": 1, "type": "snapshot", "status": status }).to_string();
        let send = socket.send(Message::Text(payload.into()));
        tokio::select! {
            biased;
            _ = shutdown.changed() => break,
            result = tokio::time::timeout(Duration::from_secs(3), send) => {
                if !matches!(result, Ok(Ok(()))) { break; }
            }
        }
        loop {
            tokio::select! {
                biased;
                _ = shutdown.changed() => return,
                update = updates.changed() => {
                    if update.is_err() { return; }
                    break;
                }
                update = activity.changed() => { if update.is_err(){return;} break; }
                update = capture.changed() => {
                    if update.is_err() { return; }
                    break;
                }
                message = socket.recv() => {
                    if !matches!(message, Some(Ok(Message::Ping(_) | Message::Pong(_)))) { return; }
                }
            }
        }
    }
}

async fn devices() -> Json<Vec<crate::capture::Device>> {
    Json(
        tokio::task::spawn_blocking(crate::capture::devices)
            .await
            .unwrap_or_default(),
    )
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SceneResponse<'a> {
    #[serde(flatten)]
    scene: &'a SceneState,
    age_ms: f64,
}

async fn scene(State(app): State<App>) -> impl IntoResponse {
    let snapshot = app.0.snapshot.borrow();
    let response = match app.0.vision.current(snapshot.settings.revision) {
        Some(scene) => Json(SceneResponse {
            age_ms: scene.age_ms(),
            scene: &scene,
        })
        .into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    };
    ([(header::CACHE_CONTROL, "no-store")], response)
}

async fn lights(State(app): State<App>) -> impl IntoResponse {
    let response = match app.0.lights.borrow().clone() {
        Some(output) => Json(output).into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    };
    ([(header::CACHE_CONTROL, "no-store")], response)
}

async fn identify_light(
    State(app): State<App>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let snapshot = app.0.snapshot.borrow();
    if !snapshot
        .settings
        .room
        .lights
        .iter()
        .any(|light| light.id == id)
    {
        return Err(ApiError(StatusCode::NOT_FOUND, "Light not found.".into()));
    }
    if !snapshot.desired_running
        || snapshot.settings.input.automatic_standby && !app.0.activity.borrow().processing_active
    {
        return Err(ApiError(StatusCode::CONFLICT, "Processing is off.".into()));
    }
    app.0.identify.send_replace(Some(lighting::Identification {
        id,
        started: Instant::now(),
    }));
    Ok(StatusCode::NO_CONTENT)
}

async fn light_weights(State(app): State<App>, Path(id): Path<String>) -> impl IntoResponse {
    let output = app.0.lights.borrow().clone();
    let response = match output.as_ref().and_then(|output| output.weights(&id)) {
        Some(weights) => Json(weights).into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    };
    ([(header::CACHE_CONTROL, "no-store")], response)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DraftLight {
    expected_revision: u64,
    strip: Option<crate::config::Strip>,
    position: [f64; 3],
}

async fn draft_light_weights(
    State(app): State<App>,
    Path(id): Path<String>,
    Json(draft): Json<DraftLight>,
) -> Result<impl IntoResponse, ApiError> {
    let settings = app.0.snapshot.borrow().settings.clone();
    if draft.expected_revision != settings.revision {
        return Err(ApiError(StatusCode::CONFLICT, "Settings changed.".into()));
    }
    let room = &settings.room;
    let mut light = room
        .lights
        .iter()
        .find(|light| light.id == id)
        .cloned()
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "Light not found.".into()))?;
    light.position = draft.position;
    if let Some(strip) = draft.strip {
        if light.strip.is_none() || !strip.valid() {
            return Err(ApiError(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Invalid strip preview.".into(),
            ));
        }
        light.strip = Some(strip);
    }
    if !light.fits(room) {
        return Err(ApiError(
            StatusCode::UNPROCESSABLE_ENTITY,
            "The light must be inside the room.".into(),
        ));
    }
    let response = match app
        .0
        .vision
        .current(settings.revision)
        .and_then(|scene| lighting::draft_sample(&scene, &settings, &light))
    {
        Some(sample) => Json(sample).into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    };
    Ok(([(header::CACHE_CONTROL, "no-store")], response))
}

async fn corrected_jpeg(State(app): State<App>) -> impl IntoResponse {
    let mut frames = app.0.vision.corrected_jpeg();
    let mut shutdown = app.0.shutdown.clone();
    let frame = tokio::time::timeout(Duration::from_millis(300), async {
        loop {
            let frame = frames.borrow_and_update().clone();
            let revision = app.0.snapshot.borrow().settings.revision;
            if let Some(frame) = frame
                && frame.revision == revision
                && app
                    .0
                    .vision
                    .current(revision)
                    .is_some_and(|scene| scene.generation == frame.generation)
            {
                return Some(frame);
            }
            if *shutdown.borrow() {
                return None;
            }
            tokio::select! {
                _ = shutdown.changed() => return None,
                updated = frames.changed() => updated.ok()?,
            }
        }
    })
    .await
    .ok()
    .flatten();

    let response = match frame {
        Some(frame) => ([(header::CONTENT_TYPE, "image/jpeg")], frame.bytes).into_response(),
        None => StatusCode::NO_CONTENT.into_response(),
    };
    ([(header::CACHE_CONTROL, "no-store")], response)
}

async fn preview(State(app): State<App>, Path(stage): Path<String>) -> Response {
    let frames = match stage.as_str() {
        "raw" => app.0.capture.preview(),
        "rectified" => app.0.vision.preview(false),
        "corrected" => app.0.vision.preview(true),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let stream = futures_util::stream::unfold(
        (frames, app.0.shutdown.clone(), true),
        |(mut frames, mut shutdown, mut initial)| async move {
            loop {
                if *shutdown.borrow() {
                    return None;
                }
                if !initial {
                    tokio::select! {
                        biased;
                        _ = shutdown.changed() => return None,
                        changed = frames.changed() => changed.ok()?,
                    }
                }
                initial = false;
                let frame = frames.borrow_and_update().clone();
                if let Some(frame) = frame {
                    return Some((
                        Ok::<_, std::convert::Infallible>(frame),
                        (frames, shutdown, false),
                    ));
                }
            }
        },
    );
    (
        [
            (
                header::CONTENT_TYPE,
                "multipart/x-mixed-replace; boundary=lumo",
            ),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Body::from_stream(stream),
    )
        .into_response()
}

async fn index() -> Response {
    embedded("index.html")
}

async fn asset(Path(path): Path<String>) -> Response {
    embedded(&format!("assets/{path}"))
}

fn embedded(path: &str) -> Response {
    let Some(asset) = Assets::get(path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        [(
            header::CONTENT_TYPE,
            mime_guess::from_path(path)
                .first_or_octet_stream()
                .essence_str()
                .to_owned(),
        )],
        asset.data,
    )
        .into_response()
}

struct ApiError(StatusCode, String);

impl ApiError {
    fn internal(error: impl std::fmt::Display) -> Self {
        tracing::error!(%error, "settings commit failed");
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Settings could not be saved.".into(),
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

#[cfg(test)]
mod tests;

#[derive(Deserialize)]
struct StudioPreview {
    room: config::Room,
    studio: config::studio::Studio,
    time: f32,
}
async fn studio_preview(
    State(app): State<App>,
    Json(request): Json<StudioPreview>,
) -> Result<Json<lighting::Output>, ApiError> {
    let mut settings = Settings {
        room: request.room,
        studio: request.studio,
        lighting: app.0.snapshot.borrow().settings.lighting.clone(),
        ..Default::default()
    };
    settings.input.effect = config::MusicEffect::Studio;
    let levels = settings.lighting.levels(true);
    settings.lighting.brightness = levels.brightness;
    settings.lighting.dynamics = levels.dynamics;
    settings
        .validate()
        .map_err(|e| ApiError(StatusCode::UNPROCESSABLE_ENTITY, e.to_string()))?;
    Ok(Json(lighting::studio::preview(
        &settings,
        request.time.clamp(0., 86400.),
    )))
}
