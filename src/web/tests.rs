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
    let address = if access.is_some() {
        "0.0.0.0:8080"
    } else {
        "127.0.0.1:8080"
    };
    let setup = crate::output::setup::Setup::new(path.with_added_extension("hue"), false)?;
    Ok(router(
        path,
        lock,
        Settings::default(),
        address.parse()?,
        access,
        setup,
    )
    .0)
}

fn request(method: Method, path: &str) -> axum::http::request::Builder {
    Request::builder()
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
