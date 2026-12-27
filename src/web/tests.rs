use super::*;
use anyhow::{Context, Result};
use argon2::{Argon2, PasswordHasher};
use axum::{
    body::{Body, to_bytes},
    http::{Method, Request},
};
use tower::ServiceExt;

fn test_router(path: PathBuf, access: Option<LanAccess>) -> Result<Router> {
    let lock = config::lock(&path)?;
    let address = std::net::SocketAddr::new(Settings::default().server.bind, 8080);
    let setup = crate::output::setup::Setup::new(path.with_added_extension("hue"), false)?;
    Ok(router(path, lock, Settings::default(), address, access, setup).0)
}

fn request(method: Method, path: &str) -> axum::http::request::Builder {
    Request::builder()
        .extension(axum::extract::ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            1234,
        ))))
        .method(method)
        .uri(path)
        .header(header::HOST, "127.0.0.1:8080")
}

#[tokio::test]
async fn lan_credentials_gate_api_upgrade_and_preview() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let hash = Argon2::default()
        .hash_password(b"test password only")
        .ok()
        .context("test hash")?;
    let app = test_router(
        directory.path().join("config.json"),
        Some(LanAccess::new(hash.to_string())?),
    )?;
    for path in [
        "/api/status",
        "/api/performance",
        "/api/config",
        "/api/events",
        "/api/preview/raw",
        "/api/calibration/target.mjpeg",
        "/api/preview/corrected.jpg",
        "/api/lights",
        "/api/screens",
        "/api/lights/tv-left/weights",
    ] {
        let response = app
            .clone()
            .oneshot(request(Method::GET, path).body(Body::empty())?)
            .await?;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
    }

    for method in [Method::PUT, Method::DELETE] {
        let response = app
            .clone()
            .oneshot(request(method, "/api/lighting/preview").body(Body::empty())?)
            .await?;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    let response = app
        .clone()
        .oneshot(
            request(Method::POST, "/api/session")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::ORIGIN, "http://127.0.0.1:8080")
                .body(Body::from(r#"{"password":"test password only"}"#))?,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .context("session cookie")?
        .to_str()?
        .split(';')
        .next()
        .context("cookie pair")?
        .to_owned();

    let response = app
        .clone()
        .oneshot(
            request(Method::GET, "/api/status")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);

    let response = app
        .oneshot(
            request(Method::GET, "/api/events")
                .header(header::COOKIE, &cookie)
                .header(header::ORIGIN, "http://other.example:8080")
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    Ok(())
}

#[tokio::test]
async fn one_of_two_concurrent_edits_commits() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("config.json");
    let app = test_router(path.clone(), None)?;
    let patch =
        |brightness| {
            request(Method::PATCH, "/api/config")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({
            "expectedRevision": 0, "changes": { "lighting": { "brightness": brightness } }
        }).to_string()))
        };
    let (a, b) = tokio::join!(
        app.clone().oneshot(patch(0.1)?),
        app.clone().oneshot(patch(0.2)?)
    );
    let [a, b] = [a?, b?];
    let (success, conflict) = if a.status().is_success() {
        (a, b)
    } else {
        (b, a)
    };
    assert_eq!(success.status(), StatusCode::OK);
    assert_eq!(conflict.status(), StatusCode::CONFLICT);
    let saved: Settings = serde_json::from_slice(&to_bytes(success.into_body(), 64 * 1024).await?)?;
    assert_eq!(saved.revision, 1);
    let on_disk = config::load(&path)?;
    assert_eq!(on_disk.revision, 1);
    assert_eq!(saved.lighting.brightness, on_disk.lighting.brightness);
    Ok(())
}

#[tokio::test]
async fn identification_requires_a_known_light_and_running_engine() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let app = test_router(directory.path().join("config.json"), None)?;
    for (id, status) in [
        ("missing", StatusCode::NOT_FOUND),
        ("left", StatusCode::NO_CONTENT),
    ] {
        let response = app
            .clone()
            .oneshot(
                request(Method::POST, &format!("/api/lights/{id}/identify")).body(Body::empty())?,
            )
            .await?;
        assert_eq!(response.status(), status);
    }
    let off = request(Method::PUT, "/api/running")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(r#"{"running":false}"#))?;
    assert_eq!(app.clone().oneshot(off).await?.status(), StatusCode::OK);
    let response = app
        .oneshot(request(Method::POST, "/api/lights/left/identify").body(Body::empty())?)
        .await?;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    Ok(())
}

#[tokio::test]
async fn default_controls_accept_private_peers_only() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let app = test_router(directory.path().join("config.json"), None)?;
    for (peer, host, expected) in [
        ("192.168.1.9", "192.168.1.2", StatusCode::OK),
        ("203.0.113.8", "192.168.1.2", StatusCode::FORBIDDEN),
        ("::ffff:203.0.113.8", "localhost", StatusCode::FORBIDDEN),
        ("192.168.1.9", "other.example", StatusCode::FORBIDDEN),
    ] {
        let peer = std::net::SocketAddr::new(peer.parse()?, 1234);
        let req = Request::builder()
            .uri("/api/status")
            .extension(axum::extract::ConnectInfo(peer))
            .header(header::HOST, format!("{host}:8080"))
            .header("X-Forwarded-For", "127.0.0.1")
            .body(Body::empty())?;
        assert_eq!(app.clone().oneshot(req).await?.status(), expected);
    }
    Ok(())
}

#[tokio::test]
async fn smart_home_and_web_share_committed_controls() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("settings.json");
    let (api, shutdown, _, _providers, controls) = router(
        path.clone(),
        config::lock(&path)?,
        Settings::default(),
        "127.0.0.1:8080".parse()?,
        None,
        crate::output::setup::Setup::new(dir.path().join("hue"), false)?,
    );
    let mut updates = controls.subscribe();
    assert!(updates.borrow_and_update().processing);
    let response = api
        .oneshot(
            request(Method::PATCH, "/api/config")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"expectedRevision":0,"changes":{"lighting":{"brightness":0.42}}})
                        .to_string(),
                ))?,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(updates.has_changed()?);
    assert_eq!(updates.borrow_and_update().brightness, 0.42);
    controls.apply(Command::Processing(false)).await?;
    let second = controls.clone();
    tokio::try_join!(
        controls.apply(Command::Dynamics(0.23)),
        second.apply(Command::Immersion(0.81)),
    )?;
    let state = controls.apply(Command::Brightness(0.0)).await?;
    assert_eq!(
        state,
        smart_home::State {
            processing: false,
            brightness: 0.,
            dynamics: 0.23,
            immersion: 0.81
        }
    );
    assert_eq!(*updates.borrow_and_update(), state);
    for value in [-0.01, 1.01, f64::NAN] {
        assert!(controls.apply(Command::Brightness(value)).await.is_err());
    }
    assert!(!updates.has_changed()?);
    let saved = config::load(&path)?;
    assert_eq!(saved.revision, 4);
    assert_eq!(saved.lighting.immersion, 0.81);
    assert_eq!(saved.lighting.dynamics, 0.23);
    assert_eq!(saved.lighting.brightness, 0.);
    shutdown.send_replace(true);
    Ok(())
}

#[tokio::test]
async fn video_standby_wakes_on_frames_and_respects_manual_off() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("config.json");
    let settings=Settings::default().apply(json!({"input":{"automaticStandby":true},"source":{"kind":"file","path":directory.path().join("missing.mp4"),"looping":false}}))?;
    let lock = config::lock(&path)?;
    let setup = crate::output::setup::Setup::new(path.with_added_extension("hue"), false)?;
    let (app, shutdown, mut output, _, controls) =
        router(path, lock, settings, "127.0.0.1:8080".parse()?, None, setup);
    tokio::time::timeout(Duration::from_secs(5), async {
        output.wait_for(|o|o.as_ref().is_some_and(|o|o.off)).await?;
        let edit=request(Method::PATCH,"/api/config").header(header::CONTENT_TYPE,"application/json")
          .body(Body::from(json!({"expectedRevision":1,"changes":{"source":{"kind":"synthetic","pattern":"solidColor"}}}).to_string()))?;
        assert_eq!(app.clone().oneshot(edit).await?.status(),StatusCode::OK);
        output.wait_for(|o|o.as_ref().is_some_and(|o|!o.off && o.lights.iter().any(|l|l.brightness>0.))).await?;
        controls.apply(Command::Processing(false)).await?;
        output.wait_for(|o|o.as_ref().is_some_and(|o|o.off)).await?;
        assert!(tokio::time::timeout(Duration::from_millis(100),output.changed()).await.is_err());
        controls.apply(Command::Processing(true)).await?;
        output.wait_for(|o|o.as_ref().is_some_and(|o|!o.off)).await?;
        shutdown.send_replace(true);
        Ok::<(),anyhow::Error>(())
    }).await??;
    Ok(())
}

#[tokio::test]
async fn smart_home_edits_music_without_dimming_movies() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("settings.json");
    let settings = Settings::default().apply(json!({
        "input":{"mode":"music","server":"127.0.0.1"},
        "lighting":{"musicLevels":{"brightness":0.41,"dynamics":0.24}}
    }))?;
    let movie = settings.lighting.levels(false);
    let (_api, shutdown, _, _providers, controls) = router(
        path.clone(),
        config::lock(&path)?,
        settings,
        "127.0.0.1:8080".parse()?,
        None,
        crate::output::setup::Setup::new(dir.path().join("hue"), false)?,
    );
    let updates = controls.subscribe();
    assert_eq!(updates.borrow().brightness, 0.41);
    let state = controls.apply(Command::Brightness(0.13)).await?;
    assert_eq!(state.brightness, 0.13);
    assert_eq!(state.dynamics, 0.24);
    let saved: Settings = serde_json::from_slice(&std::fs::read(path)?)?;
    assert_eq!(saved.lighting.levels(false), movie);
    assert_eq!(saved.lighting.levels(true).brightness, 0.13);
    shutdown.send_replace(true);
    Ok(())
}
