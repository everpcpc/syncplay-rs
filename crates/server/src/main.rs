use clap::Parser;
use syncplay_server::config::{CliArgs, ServerConfig};
use syncplay_server::constants::SERVER_VERSION;
use syncplay_server::start_server;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let config = ServerConfig::from(CliArgs::parse());
    tracing::info!("Welcome to Syncplay server, ver. {}", SERVER_VERSION);

    let handle = start_server(config).await?;
    for addr in &handle.addrs {
        tracing::info!("Listening on {}", addr);
    }

    tokio::signal::ctrl_c().await?;
    tracing::info!("Shutting down");
    handle.shutdown().await;
    Ok(())
}
