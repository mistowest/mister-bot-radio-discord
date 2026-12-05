mod config;
mod permissions;
mod radio;
mod radio_browser;
mod store;

use anyhow::{Context as _, Result};
use config::Config;
use serenity::{all::GatewayIntents, Client};
use songbird::SerenityInit;
use std::sync::Arc;
use tracing::{error, info};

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
    if let Err(error) = client.start().await {
        error!(%error, "Cliente Discord foi encerrado com erro");
        return Err(error.into());
    }
    Ok(())
}
