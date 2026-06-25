//! # modo-server
//!
//! Selbst-hostbarer Team-Chat-Server: REST (+ ab M2 WebSocket) auf Basis von
//! axum. In M1: Auth-Fundament (Registrierung/Login/Refresh/Logout, `/me`) auf
//! SQLite.

use std::sync::Arc;
use std::time::Duration;

use axum::routing::{delete, get, post};
use axum::Router;
use modo_broker::Broker;
use modo_domain::Store;
use tower_http::trace::TraceLayer;

pub mod auth;
pub mod calls;
pub mod channels;
pub mod config;
pub mod dto;
pub mod error;
pub mod extract;
pub mod health;
pub mod livekit;
pub mod presence;
pub mod ratelimit;
pub mod routes;
pub mod ws;

pub use config::Config;

/// Maximale Login-Versuche pro Kennung innerhalb des Fensters.
const LOGIN_MAX_ATTEMPTS: usize = 10;
const LOGIN_WINDOW_SECS: u64 = 300;

/// Geteilter Anwendungszustand.
#[derive(Clone)]
pub struct AppState {
    pub store: Arc<dyn Store>,
    pub broker: Arc<dyn Broker>,
    pub config: Arc<Config>,
    pub login_limiter: Arc<ratelimit::RateLimiter>,
    /// In-Memory-Registry laufender Sprach-/Video-Calls (pro Channel/DM).
    pub calls: Arc<calls::CallRegistry>,
    /// Instanzweiter Presence- und per-User-Zustelldienst.
    pub presence: Arc<presence::PresenceService>,
}

impl AppState {
    #[must_use]
    pub fn new(store: Arc<dyn Store>, broker: Arc<dyn Broker>, config: Config) -> Self {
        Self {
            store,
            broker,
            config: Arc::new(config),
            login_limiter: Arc::new(ratelimit::RateLimiter::new(
                LOGIN_MAX_ATTEMPTS,
                Duration::from_secs(LOGIN_WINDOW_SECS),
            )),
            calls: Arc::new(calls::CallRegistry::new()),
            presence: Arc::new(presence::PresenceService::new()),
        }
    }
}

/// Baut den vollständigen Router (REST + WebSocket).
pub fn build_router(state: AppState) -> Router {
    let api = Router::new()
        .route("/server/info", get(routes::server_info))
        .route("/setup", post(routes::setup))
        .route("/auth/register", post(routes::register))
        .route("/auth/login", post(routes::login))
        .route("/auth/refresh", post(routes::refresh))
        .route("/auth/logout", post(routes::logout))
        .route("/me", get(routes::me))
        .route("/users", get(channels::list_users))
        .route(
            "/channels",
            get(channels::list_channels).post(channels::create_channel),
        )
        .route("/channels/browse", get(channels::browse_channels))
        .route("/channels/{id}/join", post(channels::join_channel))
        .route(
            "/channels/{id}/members",
            get(channels::list_members).post(channels::add_member),
        )
        .route(
            "/channels/{id}/members/{user_id}",
            delete(channels::remove_member),
        )
        .route("/channels/{id}/messages", get(channels::list_messages))
        .route("/channels/{id}/call/token", post(calls::channel_call_token))
        .route("/threads/{id}", get(channels::list_thread))
        .route("/ws", get(ws::ws_handler));

    Router::new()
        .route("/healthz", get(health::healthz))
        .route("/readyz", get(health::readyz))
        .nest("/api/v1", api)
        .with_state(state)
        .layer(TraceLayer::new_for_http())
}
