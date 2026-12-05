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

#[derive(Clone)]
pub struct PodcastEpisode {
    pub title: String,
    pub audio_url: String,
}

pub const SOURCES: &[PodcastSource] = &[
    PodcastSource {
        id: "assustadoramente",
        name: "Assustadoramente — Histórias de Terror",
        feed_url: "https://anchor.fm/s/11aca3d0/podcast/rss",
    },
    PodcastSource {
        id: "espaco-do-terror",
        name: "Espaço do Terror",
        feed_url: "https://anchor.fm/s/10279ed90/podcast/rss",
    },
    PodcastSource {
        id: "darkos-contos",
        name: "Darko's — Contos e Histórias",
        feed_url: "https://anchor.fm/s/6fe20a1c/podcast/rss",
    },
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

pub async fn episodes(source: &'static PodcastSource) -> Result<Vec<PodcastEpisode>> {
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

    let episodes = feed.entries.into_iter().filter_map(|entry| {
        let title = entry.title.as_ref()
            .map(|value| value.content.trim().to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| format!("Episódio de {}", source.name));

        // RSS <enclosure> is normalized by feed-rs into MediaObject.content,
        // not Entry.links. Anchor.fm feeds use this representation.
        let media_url = entry.media.iter()
            .flat_map(|media| media.content.iter())
            .find_map(|content| content.url.as_ref().map(|url| url.to_string()));

        // Keep compatibility with Atom content sources and nonstandard RSS feeds.
        let content_url = entry.content.as_ref()
            .and_then(|content| content.src.as_ref())
            .map(|link| link.href.clone());

        let link_url = entry.links.iter()
            .find(|link| link.rel.as_deref() == Some("enclosure"))
            .map(|link| link.href.clone());

        let audio_url = media_url.or(content_url).or(link_url)?;
        if !(audio_url.starts_with("https://") || audio_url.starts_with("http://")) {
            return None;
        }

        Some(PodcastEpisode { title, audio_url })
    }).collect::<Vec<_>>();

    if episodes.is_empty() {
        return Err(anyhow!("O feed de {} não possui episódios com áudio anexado", source.name));
    }

    Ok(episodes)
}

pub async fn latest_episode(source: &'static PodcastSource) -> Result<PodcastEpisode> {
    episodes(source).await?
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("O feed de {} não possui episódios com áudio anexado", source.name))
}
