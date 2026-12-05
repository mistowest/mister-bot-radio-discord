mod config;
mod horror_radio;
mod permissions;
mod podcast;
mod radio;
mod radio_browser;
mod store;

use anyhow::{Context as _, Result};
use config::Config;
use serenity::{all::GatewayIntents, Client};
use songbird::SerenityInit;
use std::sync::Arc;
use tracing::{error, info};

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        let mut terminate = tokio::signal::unix::signal(
            tokio::signal::unix::SignalKind::terminate(),
        )
        .expect("Não foi possível registrar o sinal SIGTERM");

        tokio::select! {
            _ = tokio::signal::ctrl_c() => {},
            _ = terminate.recv() => {},
        }
    }

    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(std::env::var("RUST_LOG").unwrap_or_else(|_| "info,misters_radio_bot=debug".into()))
        .init();

    let config = Arc::new(Config::from_env()?);
    let store = Arc::new(store::RadioStore::open(&config.database_path)?);
    store.initialize()?;

    let handler = radio::Handler::new(config.clone(), store);
    let intents = GatewayIntents::GUILDS | GatewayIntents::GUILD_VOICE_STATES;

    let mut client = Client::builder(&config.token, intents)
        .event_handler(handler)
        .register_songbird()
        .await
        .context("Não foi possível inicializar o cliente Discord/Songbird")?;

    info!(guild_id = config.guild_id, voice_channel_id = config.voice_channel_id, "Iniciando MisTers Radio Bot");

    // Keep the gateway future alive while asking Serenity to close every shard
    // on SIGTERM (Docker/Dokploy) or Ctrl+C, then wait for shutdown to finish.
    let shard_manager = client.shard_manager.clone();
    let start = client.start();
    tokio::pin!(start);

    let result = tokio::select! {
        result = &mut start => result,
        _ = shutdown_signal() => {
            info!("Sinal de encerramento recebido; fechando conexões do Discord");
            shard_manager.shutdown_all().await;
            start.await
        }
    };

    if let Err(error) = result {
        error!(%error, "Cliente Discord foi encerrado com erro");
        return Err(error.into());
    }

    info!("MisTers Radio Bot encerrado corretamente");
    Ok(())
}
