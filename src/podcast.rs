use anyhow::{anyhow, Context, Result};
use feed_rs::parser;
use reqwest::Client;
use std::time::Duration;

#[derive(Clone, Copy)]
pub struct PodcastSource {
    pub id: &'static str,
    pub name: &'static str,
    pub feed_url: &'static str,
}

pub struct PodcastEpisode {
    pub title: String,
    pub audio_url: String,
}

pub const SOURCES: &[PodcastSource] = &[
    PodcastSource {
        id: "frequencia-anomala",
        name: "Frequência Anômala",
        feed_url: "https://anchor.fm/s/1149dfae8/podcast/rss",
    },
    PodcastSource {
        id: "relatos-do-alem",
        name: "Relatos do Além",
        feed_url: "https://anchor.fm/s/7c06477c/podcast/rss",
    },
];

pub fn find_source(id: &str) -> Option<&'static PodcastSource> {
    SOURCES.iter().find(|source| source.id == id)
}

pub async fn latest_episode(source: &'static PodcastSource) -> Result<PodcastEpisode> {
    let client = Client::builder()
        .user_agent("MisTersRadioBot/0.3 (podcast RSS reader)")
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(20))
        .build()
        .context("Não foi possível criar cliente HTTP para podcasts")?;

    let response = client
        .get(source.feed_url)
        .send()
        .await
        .with_context(|| format!("Não foi possível acessar o feed de {}", source.name))?
        .error_for_status()
        .with_context(|| format!("Feed indisponível para {}", source.name))?;

    let bytes = response.bytes().await.context("Falha ao baixar o feed RSS")?;
    let feed = parser::parse(&bytes[..]).context("O feed RSS/Atom retornou XML inválido")?;

    let entry = feed.entries.first().ok_or_else(|| anyhow!("O feed de {} não possui episódios", source.name))?;
    let title = entry.title.as_ref()
        .map(|value| value.content.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| format!("Novo episódio de {}", source.name));

    let audio_url = entry.links.iter()
        .find(|link| link.rel.as_deref() == Some("enclosure"))
        .map(|link| link.href.clone())
        .or_else(|| entry.media.objects.iter().flat_map(|media| media.content.iter())
            .find_map(|content| content.url.as_ref().map(ToString::to_string)))
        .ok_or_else(|| anyhow!("O episódio mais recente de {} não possui áudio anexado no RSS", source.name))?;

    if !(audio_url.starts_with("https://") || audio_url.starts_with("http://")) {
        anyhow::bail!("O feed de {} retornou uma URL de áudio inválida", source.name);
    }

    Ok(PodcastEpisode { title, audio_url })
}
