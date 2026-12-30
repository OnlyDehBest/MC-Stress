mod access;
mod behaviour;
mod bot;
mod breaking;
mod browser;
mod entities;
mod limits;
mod model;
mod modules;
mod pathfind;
mod physics;
mod protocol;
mod reconnect;
mod slp;
mod stats;
mod swarm;
mod text;
mod versions;
mod world;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::{header, StatusCode};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::MissedTickBehavior;

use swarm::{BotSwarm, StartRequest};

#[derive(Clone)]
struct AppState {
    swarm: Arc<BotSwarm>,
}

#[tokio::main]
async fn main() {
    limits::raise_open_files();
    let swarm = BotSwarm::new();
    spawn_metrics_loop(swarm.clone());

    let key = access::AccessKey::load();
    let state = AppState { swarm };
    let app = Router::new()
        .route("/", get(index))
        .route("/style.css", get(style))
        .route("/app.js", get(app_js))
        .route("/api/start", post(start))
        .route("/api/stop", post(stop))
        .route("/ws", get(websocket))
        .with_state(state)
        .layer(middleware::from_fn_with_state(key.clone(), access::guard));

    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(3000);
    let address = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = match TcpListener::bind(address).await {
        Ok(listener) => listener,
        Err(error) => browser::fail(&format!(
            "Cannot listen on port {port}: {error}. Close the program using it or set PORT."
        )),
    };
    browser::announce(port, key.value());
    if let Err(error) = axum::serve(listener, app).await {
        browser::fail(&format!("The dashboard stopped: {error}"));
    }
}

fn spawn_metrics_loop(swarm: Arc<BotSwarm>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            let status = match swarm.endpoint().await {
                Some((address, host)) => slp::ping(address, &host, versions::PING_PROTOCOL)
                    .await
                    .ok(),
                None => None,
            };
            swarm.publish(status).await;
        }
    });
}

async fn index() -> Response {
    serve_html(include_str!("../public/index.html"))
}

async fn style() -> Response {
    (
        [(header::CONTENT_TYPE, "text/css")],
        include_str!("../public/style.css"),
    )
        .into_response()
}

async fn app_js() -> Response {
    (
        [(header::CONTENT_TYPE, "application/javascript")],
        include_str!("../public/app.js"),
    )
        .into_response()
}

fn serve_html(body: &'static str) -> Response {
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], body).into_response()
}

async fn start(State(state): State<AppState>, Json(request): Json<StartRequest>) -> Response {
    match state.swarm.start(request).await {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(message) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": message })),
        )
            .into_response(),
    }
}

async fn stop(State(state): State<AppState>) -> Response {
    state.swarm.stop().await;
    Json(serde_json::json!({ "ok": true })).into_response()
}

async fn websocket(upgrade: WebSocketUpgrade, State(state): State<AppState>) -> Response {
    upgrade.on_upgrade(move |socket| forward_updates(socket, state.swarm.clone()))
}

async fn forward_updates(socket: WebSocket, swarm: Arc<BotSwarm>) {
    let (mut sender, mut receiver) = socket.split();
    let mut updates = swarm.subscribe();

    let send_task = tokio::spawn(async move {
        loop {
            let message = match updates.recv().await {
                Ok(message) => message,
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            };
            if sender.send(Message::Text(message)).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(_)) = receiver.next().await {}
    send_task.abort();
}
