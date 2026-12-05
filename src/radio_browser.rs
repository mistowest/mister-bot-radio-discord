use anyhow::{Context, Result};
use reqwest::Client;
use serde::Deserialize;
use std::time::Duration;

const API_BASE: &str = "https://all.api.radio-browser.info";

#[derive(Clone, Debug, Deserialize)]
pub struct Station {
    pub stationuuid: String,
    pub name: String,
    #[serde(default)]
    pub country: String,
    #[serde(default)]
    pub countrycode: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub tags: String,
    #[serde(default)]
    pub codec: String,
    #[serde(default)]
    pub bitrate: u32,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub url_resolved: String,
    #[serde(default)]
    pub lastcheckok: u8,
}

impl Station {
    pub fn stream_url(&self) -> &str {
        if self.url_resolved.trim().is_empty() { &self.url } else { &self.url_resolved }
    }

    pub fn label(&self) -> String {
        let mut label = self.name.trim().to_string();
        if !self.state.trim().is_empty() {
            label.push_str(" — ");
            label.push_str(self.state.trim());
        } else if !self.country.trim().is_empty() {
            label.push_str(" — ");
            label.push_str(self.country.trim());
        }
        if self.bitrate > 0 {
            label.push_str(&format!(" · {} kbps", self.bitrate));
        }
        label.chars().take(100).collect()
    }
}

#[derive(Clone)]
pub struct RadioBrowser {
    client: Client,
}

impl RadioBrowser {
    pub fn new() -> Result<Self> {
        let client = Client::builder()
            .user_agent("MisTersRadioBot/0.1 (Discord radio bot; https://github.com/mistowest/mister-bot-radio-discord)")
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(10))
            .build()
            .context("Não foi possível criar o cliente HTTP da Radio Browser")?;
        Ok(Self { client })
    }

    pub async fn search_brazil(&self, query: &str) -> Result<Vec<Station>> {
        let response = self.client
            .get(format!("{API_BASE}/json/stations/search"))
            .query(&[
                ("countrycode", "BR"),
                ("name", query),
                ("hidebroken", "true"),
                ("order", "clickcount"),
                ("reverse", "true"),
                ("limit", "25"),
            ])
            .send().await
            .context("Falha ao consultar a API Radio Browser")?
            .error_for_status()
            .context("Radio Browser retornou uma resposta HTTP inválida")?;
        response.json::<Vec<Station>>().await.context("Resposta inválida da Radio Browser")
    }

    pub async fn station_by_uuid(&self, uuid: &str) -> Result<Station> {
        anyhow::ensure!(
            uuid.len() == 36 && uuid.chars().all(|ch| ch.is_ascii_hexdigit() || ch == '-'),
            "UUID de estação inválido"
        );
        let response = self.client
            .get(format!("{API_BASE}/json/stations/byuuid/{uuid}"))
            .send().await
            .context("Falha ao consultar a estação na Radio Browser")?
            .error_for_status()
            .context("Radio Browser retornou uma resposta HTTP inválida")?;
        let mut stations = response.json::<Vec<Station>>().await
            .context("Resposta inválida ao consultar estação")?;
        stations.pop().context("Estação não encontrada na Radio Browser")
    }

    pub async fn register_click(&self, uuid: &str) {
        if let Err(error) = self.client.get(format!("{API_BASE}/json/url/{uuid}")).send().await {
            tracing::warn!(%error, "Não foi possível registrar a reprodução na Radio Browser");
        }
    }
}
