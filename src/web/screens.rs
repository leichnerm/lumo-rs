use std::{convert::Infallible, net::SocketAddr, time::Duration};

use axum::{
    Router,
    extract::{Path, State},
    http::StatusCode,
    response::{Html, IntoResponse, Response, Sse, sse::Event},
    routing::get,
};
use tokio::{net::TcpListener, sync::watch};

use crate::config::{DeviceTarget, Settings};
use crate::output::screens::{Colors, Screens};
use std::sync::Arc;

#[derive(Clone)]
struct Display {
    rooms: watch::Receiver<Arc<Settings>>,
    colors: watch::Sender<Colors>,
    shutdown: watch::Receiver<bool>,
}

impl Display {
    fn contains(&self, id: &str) -> bool {
        self.rooms
            .borrow()
            .devices
            .iter()
            .any(|device| device.id == id && device.target == DeviceTarget::Screen)
    }
}

pub(super) fn start(
    port: u16,
    rooms: watch::Receiver<Arc<Settings>>,
    shutdown: watch::Receiver<bool>,
) -> (Screens, watch::Receiver<Option<SocketAddr>>) {
    let (address, current) = watch::channel(None);
    let colors = watch::Sender::new(Colors::new());
    let display = Display {
        rooms: rooms.clone(),
        colors: colors.clone(),
        shutdown,
    };
    tokio::spawn(serve(port, display, address));
    (Screens(colors, rooms), current)
}

async fn serve(port: u16, display: Display, address: watch::Sender<Option<SocketAddr>>) {
    let mut shutdown = display.shutdown.clone();
    let mut check = tokio::time::interval(Duration::from_secs(3));
    loop {
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = check.tick() => {}
        }
        let Some(ip) = super::lan_ip() else {
            continue;
        };
        let listener = match TcpListener::bind((ip, port.saturating_add(1))).await {
            Ok(listener) => listener,
            Err(_) => match TcpListener::bind((ip, 0)).await {
                Ok(listener) => listener,
                Err(_) => continue,
            },
        };
        let Ok(bound) = listener.local_addr() else {
            continue;
        };
        address.send_replace(Some(bound));
        let router = routes(display.clone());
        let server = std::future::IntoFuture::into_future(axum::serve(listener, router));
        tokio::pin!(server);
        loop {
            tokio::select! {
                _ = shutdown.changed() => return,
                _ = &mut server => break,
                _ = check.tick() => if super::lan_ip() != Some(ip) { break; }
            }
        }
        address.send_replace(None);
    }
}

fn routes(display: Display) -> Router {
    Router::new()
        .route(
            "/hdr.mjs",
            get(|| async {
                (
                    [(axum::http::header::CONTENT_TYPE, "text/javascript")],
                    include_str!("hdr.mjs"),
                )
            }),
        )
        .route("/screen/{id}", get(page))
        .route("/screen/{id}/color", get(color))
        .with_state(display)
}

async fn page(State(display): State<Display>, Path(id): Path<String>) -> Response {
    if !display.contains(&id) {
        return StatusCode::NOT_FOUND.into_response();
    }
    Html(include_str!("screen.html")).into_response()
}

async fn color(State(display): State<Display>, Path(id): Path<String>) -> Response {
    if !display.contains(&id) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let stream = futures_util::stream::unfold(
        (display.colors.subscribe(), display.shutdown, id, None),
        |(mut colors, mut shutdown, id, previous)| async move {
            let rgb = |frame: &Colors| frame.get(&id).copied().unwrap_or_default();
            let current = tokio::select! {
                _ = shutdown.changed() => return None,
                frame = colors.wait_for(|frame| Some(rgb(frame)) != previous) => rgb(&*frame.ok()?),
            };
            let [r, g, b] = current;
            let event = Event::default().data(format!("#{r:02x}{g:02x}{b:02x}"));
            Some((
                Ok::<_, Infallible>(event),
                (colors, shutdown, id, Some(current)),
            ))
        },
    );
    Sse::new(stream)
        .keep_alive(Default::default())
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    #[tokio::test]
    async fn anonymous_listener_only_serves_configured_screens() {
        let settings = Settings::default()
            .apply(serde_json::json!({"devices":[
                {"id":"tablet","name":"Tablet","light":"left","target":{"provider":"screen"}}
            ]}))
            .unwrap();
        let id = String::from("tablet");
        let (_rooms, rooms) = watch::channel(Arc::new(settings));
        let (_stop, shutdown) = watch::channel(false);
        let colors = watch::Sender::new(Colors::from([(id.clone(), [1, 23, 255])]));
        let router = routes(Display {
            rooms,
            shutdown,
            colors,
        });
        for path in [
            "/",
            "/api/config",
            "/api/screens",
            "/api/preview/raw",
            "/screen/left",
            "/screen/unknown",
            "/screen/unknown/color",
        ] {
            let request = Request::get(path).body(Body::empty()).unwrap();
            assert_eq!(
                router.clone().oneshot(request).await.unwrap().status(),
                StatusCode::NOT_FOUND
            );
        }
        let request = Request::get(format!("/screen/{id}"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            router.clone().oneshot(request).await.unwrap().status(),
            StatusCode::OK
        );
        let request = Request::get(format!("/screen/{id}/color"))
            .body(Body::empty())
            .unwrap();
        let mut data = router
            .oneshot(request)
            .await
            .unwrap()
            .into_body()
            .into_data_stream();
        use futures_util::StreamExt;
        assert_eq!(data.next().await.unwrap().unwrap(), "data: #0117ff\n\n");
    }
}
