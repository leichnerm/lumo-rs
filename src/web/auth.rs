use std::{net::IpAddr, str::FromStr, sync::Arc, time::Duration};

use anyhow::{Context, Result, ensure};
use argon2::{Argon2, PasswordHasher, PasswordVerifier, password_hash::phc::PasswordHash};
use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderValue, Method, StatusCode, Uri, header, uri::Authority},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use subtle::ConstantTimeEq;
use tokio::sync::Semaphore;

use super::App;

const COOKIE: &str = "lumo_session";

pub struct LanAccess {
    hash: Arc<str>,
    token: String,
    attempts: Arc<Semaphore>,
}

impl LanAccess {
    pub fn new(hash: String) -> Result<Self> {
        let parsed = PasswordHash::new(&hash)
            .ok()
            .context("invalid LUMO_PASSWORD_HASH")?;
        ensure!(
            parsed.algorithm.as_str() == "argon2id"
                && parsed.salt.is_some()
                && parsed.hash.is_some(),
            "LUMO_PASSWORD_HASH must be a complete Argon2id hash"
        );
        let token = rand::random::<[u8; 32]>()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Ok(Self {
            hash: hash.into(),
            token,
            attempts: Arc::new(Semaphore::new(1)),
        })
    }
}

pub fn print_password_hash() -> Result<()> {
    let password = rpassword::prompt_password("LAN password: ")?;
    ensure!(
        (12..=256).contains(&password.len()),
        "password must contain 12–256 bytes"
    );
    let confirmation = rpassword::prompt_password("Confirm password: ")?;
    ensure!(password == confirmation, "passwords do not match");
    let hash = Argon2::default()
        .hash_password(password.as_bytes())
        .ok()
        .context("could not hash password")?;
    println!("{hash}");
    Ok(())
}

fn local_peer(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

pub(super) async fn check_host_and_origin(
    State(app): State<App>,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    // Only the socket peer is trusted. Forwarding headers are client-controlled.
    if !local_peer(peer.ip()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(host) = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Authority::from_str(value).ok())
    else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let address = app.0.address;
    let valid_host = host.host().eq_ignore_ascii_case("localhost")
        || host
            .host()
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|ip| {
                ip.is_loopback() && address.ip().is_loopback()
                    || ip == address.ip()
                    || address.ip().is_unspecified() && local_peer(ip)
            });
    if !valid_host || host.as_str().contains('@') || host.port_u16().unwrap_or(80) != address.port()
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let is_event = request.uri().path() == "/api/events";
    if (request.method() != Method::GET && request.method() != Method::HEAD || is_event)
        && let Some(origin) = request.headers().get(header::ORIGIN)
    {
        let same_origin = origin
            .to_str()
            .ok()
            .and_then(|value| value.parse::<Uri>().ok())
            .is_some_and(|uri| {
                uri.scheme_str() == Some("http")
                    && uri.path() == "/"
                    && uri.query().is_none()
                    && uri.authority().is_some_and(|authority| {
                        authority.as_str().eq_ignore_ascii_case(host.as_str())
                    })
            });
        if !same_origin {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    let api_request = request.uri().path().starts_with("/api/");
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(
        "default-src 'self'; media-src 'self' http:; connect-src 'self' ws:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
    ));
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if api_request { "no-store" } else { "no-cache" }),
    );
    response
}

pub(super) async fn require_session(
    State(app): State<App>,
    request: Request,
    next: Next,
) -> Response {
    if let Some(access) = &app.0.access {
        let valid = request
            .headers()
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(';'))
            .filter_map(|item| item.trim().split_once('='))
            .any(|(name, token)| {
                name == COOKIE && bool::from(token.as_bytes().ct_eq(access.token.as_bytes()))
            });
        if !valid {
            return StatusCode::UNAUTHORIZED.into_response();
        }
    }
    next.run(request).await
}

#[derive(Deserialize)]
pub(super) struct Login {
    password: String,
}

pub(super) async fn login(State(app): State<App>, Json(login): Json<Login>) -> Response {
    let Some(access) = &app.0.access else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if login.password.len() > 256 {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Ok(permit) = access.attempts.clone().try_acquire_owned() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    let hash = access.hash.clone();
    let verified = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let verified = Argon2::default()
            .verify_password(login.password.as_bytes(), hash.as_ref())
            .is_ok();
        if !verified {
            std::thread::sleep(Duration::from_millis(500));
        }
        verified
    })
    .await;
    if !matches!(verified, Ok(true)) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let cookie = format!(
        "{COOKIE}={}; Path=/api; HttpOnly; SameSite=Strict",
        access.token
    );
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response()
}
