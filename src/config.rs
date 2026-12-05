use anyhow::{Context, Result};
use std::{env, str::FromStr};

#[derive(Clone, Debug)]
pub struct Config {
    pub token: String,
    pub guild_id: u64,
    pub voice_channel_id: u64,
    pub authorized_role_ids: Vec<u64>,
    pub database_path: String,
    pub lua_rules_path: String,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        dotenvy::dotenv().ok();
        let token = env::var("DISCORD_TOKEN")
            .context("DISCORD_TOKEN não definido")?
            .trim()
            .to_string();
        let guild_id = parse("GUILD_ID")?;
        let voice_channel_id = parse("VOICE_CHANNEL_ID")?;
        anyhow::ensure!(guild_id != 0, "GUILD_ID não pode ser zero");
        anyhow::ensure!(voice_channel_id != 0, "VOICE_CHANNEL_ID não pode ser zero");
        let authorized_role_ids = env::var("AUTHORIZED_ROLE_IDS")
            .unwrap_or_default()
            .split(',')
            .filter(|value| !value.trim().is_empty())
            .map(|value| u64::from_str(value.trim()).context("ID inválido em AUTHORIZED_ROLE_IDS"))
            .collect::<Result<Vec<_>>>()?;

        anyhow::ensure!(!token.is_empty(), "DISCORD_TOKEN está vazio");

        Ok(Self {
            token,
            guild_id,
            voice_channel_id,
            authorized_role_ids,
            database_path: env::var("DATABASE_PATH").unwrap_or_else(|_| "data/radios.sqlite3".into()),
            lua_rules_path: env::var("LUA_RULES_PATH").unwrap_or_else(|_| "lua/core.lua".into()),
        })
    }
}

fn parse<T: FromStr>(key: &str) -> Result<T>
where
    T::Err: std::fmt::Display,
{
    env::var(key).with_context(|| format!("{key} não definido"))?
        .parse().map_err(|error| anyhow::anyhow!("Valor inválido para {key}: {error}"))
}
