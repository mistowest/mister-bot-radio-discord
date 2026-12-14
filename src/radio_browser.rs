use anyhow::{anyhow, Context, Result};
use reqwest::Client;
use serde::{de::DeserializeOwned, Deserialize};
use std::time::Duration;
use tokio::time::sleep;

const API_BASE: &str = "https://all.api.radio-browser.info";
const USER_AGENT: &str = "MisTersRadioBot/0.2 (Discord radio bot; https://github.com/mistowest/mister-bot-radio-discord)";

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
    #[serde(default)]
    pub hls: u8,
}

impl Station {
    pub fn stream_url(&self) -> &str {
        if self.url_resolved.trim().is_empty() {
            &self.url
        } else {
            &self.url_resolved
        }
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
        if !self.language.trim().is_empty() {
            label.push_str(" · ");
            label.push_str(self.language.split(',').next().unwrap_or_default().trim());
        }
        if !self.codec.trim().is_empty() {
            label.push_str(" · ");
            label.push_str(self.codec.trim());
        }
        if self.bitrate > 0 {
            label.push_str(&format!(" · {} kbps", self.bitrate));
        }
        if !self.tags.trim().is_empty() {
            label.push_str(" · ");
            label.push_str(self.tags.split(',').next().unwrap_or_default().trim());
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
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(10))
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(4)
            .build()
            .context("Não foi possível criar o cliente HTTP da Radio Browser")?;
        Ok(Self { client })
    }

    async fn get_json<T: DeserializeOwned>(
        &self,
        url: &str,
        query: &[(&str, &str)],
    ) -> Result<T> {
        let mut last_error = None;

        // Radio Browser is a community-operated service. Retry transient network,
        // rate-limit and server errors with a short bounded backoff.
        for attempt in 0..3 {
            match self.client.get(url).query(query).send().await {
                Ok(response) if response.status().is_success() => {
                    return response
                        .json::<T>()
                        .await
                        .context("Resposta JSON inválida da Radio Browser");
                }
                Ok(response)
                    if response.status().is_server_error()
                        || response.status().as_u16() == 429 =>
                {
                    last_error = Some(anyhow!(
                        "Radio Browser respondeu HTTP {}",
                        response.status()
                    ));
                }
                Ok(response) => {
                    return Err(anyhow!(
                        "Radio Browser retornou HTTP {}",
                        response.status()
                    ));
                }
                Err(error) => last_error = Some(error.into()),
            }

            if attempt < 2 {
                sleep(Duration::from_millis(300 * (1 << attempt))).await;
            }
        }

        Err(last_error.unwrap_or_else(|| anyhow!("Falha desconhecida na Radio Browser")))
    }

    pub async fn search_brazil(&self, query: &str) -> Result<Vec<Station>> {
        self.get_json(
            &format!("{API_BASE}/json/stations/search"),
            &[
                ("countrycode", "BR"),
                ("name", query),
                ("hidebroken", "true"),
                ("order", "clickcount"),
                ("reverse", "true"),
                ("limit", "25"),
            ],
        )
        .await
        .context("Falha ao consultar a API Radio Browser após novas tentativas")
    }

    pub async fn station_by_uuid(&self, uuid: &str) -> Result<Station> {
        anyhow::ensure!(
            uuid.len() == 36
                && uuid
                    .chars()
                    .all(|ch| ch.is_ascii_hexdigit() || ch == '-'),
            "UUID de estação inválido"
        );
        let mut stations: Vec<Station> = self
            .get_json(
                &format!("{API_BASE}/json/stations/byuuid/{uuid}"),
                &[],
            )
            .await
            .context("Falha ao consultar a estação na Radio Browser")?;
        stations
            .pop()
            .context("Estação não encontrada na Radio Browser")
    }

    pub async fn register_click(&self, uuid: &str) {
        let result = self
            .client
            .get(format!("{API_BASE}/json/url/{uuid}"))
            .send()
            .await
            .and_then(reqwest::Response::error_for_status);

        if let Err(error) = result {
            tracing::warn!(%error, "Não foi possível registrar a reprodução na Radio Browser");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Station;

    #[test]
    fn prefers_resolved_stream_url() {
        let station: Station = serde_json::from_str(
            r#"{
                "stationuuid":"01234567-89ab-cdef-0123-456789abcdef",
                "name":"Radio Teste",
                "url":"https://example.com/listen.pls",
                "url_resolved":"https://stream.example.com/live.mp3",
                "hls":0
            }"#,
        )
        .unwrap();

        assert_eq!(
            station.stream_url(),
            "https://stream.example.com/live.mp3"
        );
    }

    #[test]
    fn keeps_hls_metadata() {
        let station: Station = serde_json::from_str(
            r#"{
                "stationuuid":"01234567-89ab-cdef-0123-456789abcdef",
                "name":"Radio HLS",
                "url":"https://example.com/live",
                "hls":1
            }"#,
        )
        .unwrap();

        assert_eq!(station.hls, 1);
    }
}
