//! `sable-server [--host 127.0.0.1] [--port 7400] [--headful]`
//!
//! Env: `SABLE_CHROME` (browser binary), `SABLE_CHROME_ARGS` (extra flags,
//! space separated — e.g. `--no-sandbox` inside containers).

use sable_act::ActorOptions;
use sable_cdp::{Browser, LaunchOptions};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args: Vec<String> = std::env::args().collect();
    let port: u16 = args
        .iter()
        .position(|a| a == "--port")
        .and_then(|i| args.get(i + 1))
        .and_then(|p| p.parse().ok())
        .unwrap_or(7400);
    let host: String = args
        .iter()
        .position(|a| a == "--host")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_else(|| "127.0.0.1".into());
    let headless = !args.iter().any(|a| a == "--headful");

    let browser = Browser::launch(LaunchOptions {
        headless,
        ..Default::default()
    })
    .await?;
    tracing::info!(version = %browser.version().await?.product, "browser ready");
    let state = sable_server::AppState::new(browser, ActorOptions::default());
    let app = sable_server::router(state);
    let listener = tokio::net::TcpListener::bind((host.as_str(), port)).await?;
    tracing::info!("listening on http://{host}:{port}");
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
