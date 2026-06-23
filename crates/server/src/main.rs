//! Einstiegspunkt des modo-Servers.

use std::sync::Arc;

use anyhow::Context;
use modo_broker::{Broker, InProcessBroker};
use modo_domain::Store;
use modo_server::{build_router, AppState, Config};
use modo_storage_sqlite::SqliteStore;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    init_tracing();

    let config = Config::from_env();

    // Datenverzeichnis für die SQLite-Datei sicherstellen.
    if let Some(parent) = std::path::Path::new(&config.db_path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("konnte Datenverzeichnis {parent:?} nicht anlegen"))?;
        }
    }

    let store = SqliteStore::connect(&config.db_path)
        .await
        .context("SQLite-Verbindung/Migration fehlgeschlagen")?;
    let store: Arc<dyn Store> = Arc::new(store);
    let broker: Arc<dyn Broker> = Arc::new(InProcessBroker::new());

    let app = build_router(AppState::new(store, broker, config.clone()));

    let listener = tokio::net::TcpListener::bind(config.bind)
        .await
        .with_context(|| format!("konnte nicht an {} binden", config.bind))?;

    tracing::info!(
        bind = %config.bind,
        public_url = %config.public_url,
        db = %config.db_path,
        registration_open = config.registration_open,
        "modo-server lauscht"
    );

    axum::serve(listener, app)
        .await
        .context("HTTP-Server abgebrochen")?;

    Ok(())
}

/// Initialisiert strukturiertes Logging. Filter aus `MODO_LOG` bzw. `RUST_LOG`,
/// Default `info`.
fn init_tracing() {
    let filter = EnvFilter::try_from_env("MODO_LOG")
        .or_else(|_| EnvFilter::try_from_default_env())
        .unwrap_or_else(|_| EnvFilter::new("info"));

    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer())
        .init();
}
