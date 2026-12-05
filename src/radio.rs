use crate::{
    config::Config,
    horror_radio,
    permissions::RuleEngine,
    podcast,
    radio_browser::RadioBrowser,
    store::{Radio, RadioStore},
};
use anyhow::Context as _;
use serenity::{
    all::{
        ChannelId, CommandDataOptionValue, CommandInteraction, CommandOptionType, Context,
        CreateAutocompleteResponse, CreateCommand, CreateCommandOption,
        CreateInteractionResponse, CreateInteractionResponseMessage, EditInteractionResponse, EventHandler,
        GuildId, Interaction, Ready,
    },
    async_trait,
};
use songbird::{
    events::{Event, EventContext, EventHandler as VoiceEventHandler, TrackEvent},
    input::{core::io::ReadOnlySource, ChildContainer, HlsRequest, HttpRequest, Input, RawAdapter},
};
use std::{
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock,
    },
};
use tokio::sync::RwLock;
use tracing::{error, info, warn};
 
fn stream_http_client() -> reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .user_agent("MisTersRadioBot/0.2")
                .connect_timeout(std::time::Duration::from_secs(10))
                .pool_idle_timeout(std::time::Duration::from_secs(90))
                .pool_max_idle_per_host(2)
                .build()
                .expect("Não foi possível inicializar o cliente HTTP de áudio")
        })
        .clone()
}

fn is_hls_url(url: &str) -> bool {
    let path = url.split('?').next().unwrap_or(url).to_ascii_lowercase();
    path.ends_with(".m3u8")
}

fn ffmpeg_input(stream_url: &str) -> anyhow::Result<Input> {
    // Songbird's ChildContainer owns the process and kills it when the track
    // is dropped. RawAdapter wraps FFmpeg's 48 kHz stereo f32 PCM for Symphonia.
    let child = Command::new("ffmpeg")
        .args([
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-reconnect",
            "1",
            "-reconnect_streamed",
            "1",
            "-reconnect_at_eof",
            "1",
            "-reconnect_delay_max",
            "10",
            "-user_agent",
            "MisTersRadioBot/0.2",
            "-i",
        ])
        .arg(stream_url)
        .args([
            "-map",
            "0:a:0",
            "-vn",
            "-ac",
            "2",
            "-ar",
            "48000",
            "-c:a",
            "pcm_f32le",
            "-f",
            "f32le",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .context("FFmpeg não está instalado ou não conseguiu iniciar")?;

    let child_source = ReadOnlySource::new(ChildContainer::from(child));
    Ok(RawAdapter::new(child_source, 48_000, 2).into())
}

fn spawn_stream_recovery(
    ctx: Context,
    config: Arc<Config>,
    current: Arc<RwLock<Option<Radio>>>,
    radio: Radio,
    force_ffmpeg: bool,
) {
    tokio::spawn(async move {
        let mut attempt = 0_u32;
        loop {
            if current.read().await.as_ref() != Some(&radio) {
                return;
            }

            let delay = 3_u64.saturating_mul(1_u64 << attempt.min(4));
            warn!(
                station = %radio.name,
                retry_in_seconds = delay,
                "Agendando recuperação do stream"
            );
            tokio::time::sleep(std::time::Duration::from_secs(delay)).await;

            if current.read().await.as_ref() != Some(&radio) {
                return;
            }

            match Handler::play_station(&ctx, &config, &current, radio.clone(), force_ffmpeg).await {
                Ok(()) => {
                    info!(station = %radio.name, "Stream recuperado e pronto para reprodução");
                    return;
                }
                Err(error) => {
                    error!(error = %format!("{error:#}"), station = %radio.name, "Falha ao recuperar stream; nova tentativa será agendada");
                    attempt = attempt.saturating_add(1);
                }
            }
        }
    });
}

pub struct Handler {
    config: Arc<Config>,
    store: Arc<RadioStore>,
    rules: RuleEngine,
    browser: RadioBrowser,
    current_station: Arc<RwLock<Option<Radio>>>,
    watchdog_started: AtomicBool,
}

impl Handler {
    pub fn new(config: Arc<Config>, store: Arc<RadioStore>) -> Self {
        let rules = RuleEngine::load(&config.lua_rules_path)
            .expect("Não foi possível carregar lua/core.lua");
        let browser = RadioBrowser::new().expect("Não foi possível inicializar Radio Browser");
        Self {
            config,
            store,
            rules,
            browser,
            current_station: Arc::new(RwLock::new(None)),
            watchdog_started: AtomicBool::new(false),
        }
    }

    async fn register_commands(&self, ctx: &Context) {
        let station = CreateCommandOption::new(
            CommandOptionType::String,
            "estacao",
            "Pesquise uma rádio brasileira pelo nome",
        ).required(true).set_autocomplete(true);

        let commands = vec![
            CreateCommand::new("radio")
                .description("Pesquisa e inicia uma rádio brasileira")
                .add_option(station),
            CreateCommand::new("radios").description("Lista rádios adicionadas manualmente"),
            CreateCommand::new("podcasts").description("Lista podcasts de terror em português"),
            CreateCommand::new("terror_radios").description("Lista rádios ao vivo de terror e paranormal"),
            CreateCommand::new("terror_radio")
                .description("Escolhe e reproduz uma rádio ao vivo de terror")
                .add_option(CreateCommandOption::new(CommandOptionType::String, "estacao", "Escolha uma rádio de terror").required(true).set_autocomplete(true)),
            CreateCommand::new("terror")
                .description("Escolhe um episódio ou reproduz o mais recente")
                .add_option(CreateCommandOption::new(CommandOptionType::String, "podcast", "Escolha um podcast").required(true).set_autocomplete(true))
                .add_option(CreateCommandOption::new(CommandOptionType::String, "episodio", "Escolha um episódio ou Mais recente").required(true).set_autocomplete(true)),
            CreateCommand::new("radio_add")
                .description("Cadastra uma estação por URL direta")
                .add_option(CreateCommandOption::new(CommandOptionType::String, "nome", "Nome da estação").required(true))
                .add_option(CreateCommandOption::new(CommandOptionType::String, "url", "URL direta do stream").required(true)),
            CreateCommand::new("parar").description("Para a transmissão e mantém o bot na call"),
            CreateCommand::new("tocando").description("Mostra a estação atual"),
            CreateCommand::new("entrar").description("Conecta ao canal de voz configurado"),
            CreateCommand::new("reconectar").description("Solicita reconexão ao canal de voz"),
        ];

        if let Err(error) = GuildId::new(self.config.guild_id).set_commands(&ctx.http, commands).await {
            error!(%error, "Falha ao registrar comandos");
        }
    }

    async fn respond(command: &CommandInteraction, ctx: &Context, message: impl Into<String>) {
        let response = CreateInteractionResponse::Message(
            CreateInteractionResponseMessage::new().content(message).ephemeral(true)
        );
        if let Err(error) = command.create_response(&ctx.http, response).await {
            warn!(%error, "Falha ao responder interação");
        }
    }

    fn option_string(command: &CommandInteraction, name: &str) -> Option<String> {
        command.data.options.iter().find(|option| option.name == name).and_then(|option| {
            match &option.value {
                CommandDataOptionValue::String(value) => Some(value.clone()),
                _ => None,
            }
        })
    }

    async fn authorized(&self, command: &CommandInteraction) -> bool {
        let is_admin = command.member.as_ref()
            .and_then(|member| member.permissions)
            .is_some_and(|permissions| permissions.administrator());
        let roles: Vec<u64> = command.member.as_ref()
            .map(|member| member.roles.iter().map(|role| role.get()).collect())
            .unwrap_or_default();
        match self.rules.can_control(is_admin, &roles, &self.config.authorized_role_ids) {
            Ok(allowed) => allowed,
            Err(error) => {
                error!(%error, "Falha na avaliação de permissões Lua");
                false
            }
        }
    }

    async fn join_configured_channel(ctx: &Context, config: &Config) -> anyhow::Result<()> {
        let manager = songbird::get(ctx).await.context("Songbird não inicializado")?.clone();
        manager.join(
            GuildId::new(config.guild_id),
            ChannelId::new(config.voice_channel_id),
        ).await.map_err(|error| anyhow::anyhow!("Falha ao entrar no canal: {error}"))?;
        Ok(())
    }

    async fn play_station(
        ctx: &Context,
        config: &Config,
        current: &Arc<RwLock<Option<Radio>>>,
        radio: Radio,
        force_ffmpeg: bool,
    ) -> anyhow::Result<()> {
        Self::join_configured_channel(ctx, config).await?;
        let manager = songbird::get(ctx).await.context("Songbird não inicializado")?.clone();
        let guild = GuildId::new(config.guild_id);
        let call_lock = manager.get(guild).context("Conexão de voz não ficou disponível")?;

        // Mark the new station before stopping the previous track. A delayed error
        // from the old track must never restart an outdated station.
        *current.write().await = Some(radio.clone());

        let stream_url = radio.stream_url.clone();
        let source: Input = if force_ffmpeg {
            ffmpeg_input(&stream_url)?
        } else {
            let client = stream_http_client();
            if radio.is_hls || is_hls_url(&stream_url) {
                HlsRequest::new(client, stream_url.clone()).into()
            } else {
                HttpRequest::new(client, stream_url.clone()).into()
            }
        };

        // Do not hold the voice-call mutex while awaiting network I/O. Prepare
        // the Symphonia source first; incompatible codecs get an FFmpeg fallback.
        let track = {
            let mut call = call_lock.lock().await;
            call.stop();
            call.play_input(source)
        };
        let preparation = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            track.make_playable_async(),
        )
        .await;

        let symphonia_error = match preparation {
            Ok(Ok(())) => None,
            Ok(Err(error)) => Some(format!("{error:#}")),
            Err(error) => Some(format!("timeout: {error}")),
        };

        let track = if let Some(symphonia_error) = symphonia_error {
            if force_ffmpeg {
                anyhow::bail!(
                    "FFmpeg não conseguiu preparar {}: {}",
                    radio.name,
                    symphonia_error
                );
            }
            warn!(
                station = %radio.name,
                error = %symphonia_error,
                "Symphonia não conseguiu preparar o stream; tentando FFmpeg"
            );
            let fallback_source = ffmpeg_input(&stream_url)?;
            let fallback_track = {
                let mut call = call_lock.lock().await;
                call.stop();
                call.play_input(fallback_source)
            };
            tokio::time::timeout(
                std::time::Duration::from_secs(20),
                fallback_track.make_playable_async(),
            )
            .await
            .context("Tempo limite ao preparar o stream com FFmpeg")?
            .with_context(|| format!("FFmpeg também não conseguiu inicializar {}", radio.name))?;
            info!(station = %radio.name, "Stream preparado pelo fallback FFmpeg");
            fallback_track
        } else {
            track
        };

        let _ = track.add_event(
            Event::Track(TrackEvent::Error),
            StreamRecovery {
                ctx: ctx.clone(),
                config: Arc::new(config.clone()),
                current: current.clone(),
                radio,
            },
        );
        Ok(())
    }

    async fn autocomplete(&self, ctx: &Context, command: &CommandInteraction) {
        let focused = command.data.autocomplete();
        if command.data.name == "terror_radio"
            && focused.as_ref().is_some_and(|option| option.name == "estacao")
        {
            let query = focused.map(|option| option.value.trim().to_lowercase()).unwrap_or_default();
            let mut choices = CreateAutocompleteResponse::new();
            for station in horror_radio::STATIONS.iter().filter(|station| {
                query.is_empty()
                    || station.name.to_lowercase().contains(&query)
                    || station.description.to_lowercase().contains(&query)
            }).take(25) {
                choices = choices.add_string_choice(
                    format!("{} · {}", station.name, station.category),
                    station.id,
                );
            }
            if let Err(error) = command.create_response(
                &ctx.http,
                CreateInteractionResponse::Autocomplete(choices),
            ).await {
                warn!(%error, "Falha ao responder autocomplete de rádios de terror");
            }
            return;
        }
        if focused.as_ref().is_some_and(|option| option.name == "podcast") {
            let query = focused.map(|option| option.value.trim().to_lowercase()).unwrap_or_default();
            let mut choices = CreateAutocompleteResponse::new();
            for source in podcast::SOURCES.iter().filter(|source| {
                query.is_empty() || source.name.to_lowercase().contains(&query)
            }).take(25) {
                choices = choices.add_string_choice(source.name, format!("terror:{}", source.id));
            }
            if let Err(error) = command.create_response(&ctx.http, CreateInteractionResponse::Autocomplete(choices)).await {
                warn!(%error, "Falha ao responder autocomplete de podcasts");
            }
            return;
        }

        if focused.as_ref().is_some_and(|option| option.name == "episodio") {
            let selected = command.data.options.iter()
                .find(|option| option.name == "podcast")
                .and_then(|option| match &option.value {
                    CommandDataOptionValue::String(value) => Some(value.as_str()),
                    _ => None,
                })
                .unwrap_or("");
            let Some(source_id) = selected.strip_prefix("terror:") else {
                let _ = command.create_response(
                    &ctx.http,
                    CreateInteractionResponse::Autocomplete(CreateAutocompleteResponse::new()),
                ).await;
                return;
            };
            let Some(source) = podcast::find_source(source_id) else {
                let _ = command.create_response(
                    &ctx.http,
                    CreateInteractionResponse::Autocomplete(CreateAutocompleteResponse::new()),
                ).await;
                return;
            };

            let query = focused.map(|option| option.value.trim().to_lowercase()).unwrap_or_default();
            let mut choices = CreateAutocompleteResponse::new()
                .add_string_choice("Mais recente", "latest");

            match podcast::episodes(source).await {
                Ok(episodes) => {
                    for (index, episode) in episodes.iter().enumerate()
                        .filter(|(_, episode)| query.is_empty() || episode.title.to_lowercase().contains(&query))
                        .take(24)
                    {
                        let label = episode.title.chars().take(100).collect::<String>();
                        choices = choices.add_string_choice(label, format!("episode:{index}"));
                    }
                }
                Err(error) => warn!(%error, podcast = source.name, "Falha ao carregar episódios para autocomplete"),
            }

            if let Err(error) = command.create_response(
                &ctx.http,
                CreateInteractionResponse::Autocomplete(choices),
            ).await {
                warn!(%error, "Falha ao responder autocomplete de episódios");
            }
            return;
        }
        let query = focused
            .filter(|option| option.name == "estacao")
            .map(|option| option.value.trim())
            .unwrap_or("");
        let normalized_query = query.to_lowercase();
        let mut response = CreateAutocompleteResponse::new();
        let mut count = 0_usize;

        // Locally registered stations are searchable and playable from /radio too.
        if let Ok(local_stations) = self.store.list() {
            for radio in local_stations.into_iter().filter(|radio| {
                normalized_query.is_empty()
                    || radio.name.to_lowercase().contains(&normalized_query)
            }).take(25) {
                let label = format!("{} · local", radio.name.chars().take(88).collect::<String>());
                response = response.add_string_choice(label, format!("local:{}", radio.name));
                count += 1;
            }
        }

        if count < 25 {
            match self.browser.search_brazil(query).await {
                Ok(stations) => {
                    for station in stations.into_iter().filter(|station| {
                        !station.stationuuid.is_empty()
                            && !station.name.trim().is_empty()
                            && station.lastcheckok != 0
                            && !station.stream_url().trim().is_empty()
                    }).take(25 - count) {
                        response = response.add_string_choice(station.label(), station.stationuuid);
                    }
                }
                Err(error) => warn!(%error, "Falha na busca de rádios para autocomplete"),
            }
        }

        if let Err(error) = command.create_response(
            &ctx.http,
            CreateInteractionResponse::Autocomplete(response),
        ).await {
            warn!(%error, "Falha ao responder autocomplete de rádios");
        }
    }
    async fn handle_command(&self, ctx: &Context, command: CommandInteraction) {
        if !self.authorized(&command).await {
            Self::respond(&command, ctx, "Você não tem permissão para controlar a rádio. É necessário ser administrador ou possuir o cargo autorizado.").await;
            return;
        }

        match command.data.name.as_str() {
            "terror_radios" => {
                let items = horror_radio::STATIONS.iter()
                    .map(|station| format!("• **{}** — {}", station.name, station.description))
                    .collect::<Vec<_>>()
                    .join("\\n");
                Self::respond(
                    &command,
                    ctx,
                    format!("**Rádios ao vivo de terror e paranormal**\\n{items}\\n\\nUse **/terror_radio** para escolher uma transmissão contínua."),
                ).await;
            }
            "terror_radio" => {
                if let Err(error) = command.defer_ephemeral(&ctx.http).await {
                    warn!(%error, "Não foi possível adiar a resposta de /terror_radio");
                    return;
                }
                let selected = Self::option_string(&command, "estacao").unwrap_or_default();
                let Some(station) = horror_radio::find_station(&selected) else {
                    let _ = command.edit_response(
                        &ctx.http,
                        EditInteractionResponse::new().content("Escolha uma rádio de terror na lista de sugestões."),
                    ).await;
                    return;
                };
                let radio = Radio {
                    name: station.name.to_string(),
                    stream_url: station.stream_url.to_string(),
                    is_hls: station.is_hls,
                };
                if let Err(error) = self.store.set_active(&radio) {
                    warn!(%error, "Não foi possível persistir a rádio de terror selecionada");
                }
                match Self::play_station(ctx, &self.config, &self.current_station, radio.clone(), false).await {
                    Ok(()) => {
                        let _ = command.edit_response(
                            &ctx.http,
                            EditInteractionResponse::new().content(format!(
                                "Transmitindo **{}** — {}. O bot permanecerá conectado à call.",
                                station.name, station.description
                            )),
                        ).await;
                    }
                    Err(error) => {
                        spawn_stream_recovery(ctx.clone(), self.config.clone(), self.current_station.clone(), radio, false);
                        let _ = command.edit_response(
                            &ctx.http,
                            EditInteractionResponse::new().content(format!(
                                "Não foi possível iniciar **{}**: {error:#}. Vou tentar recuperar automaticamente.",
                                station.name
                            )),
                        ).await;
                    }
                }
            }
            "podcasts" => {
                let items = podcast::SOURCES.iter()
                    .map(|source| format!("• **{}** — episódios via RSS", source.name))
                    .collect::<Vec<_>>()
                    .join("\\n");
                Self::respond(&command, ctx, format!("**Podcasts de terror em português**\\n{items}\\n\\nUse **/terror** para escolher um episódio ou reproduzir o mais recente.")).await;
            }
            "terror" => {
                if let Err(error) = command.defer_ephemeral(&ctx.http).await {
                    warn!(%error, "Não foi possível adiar a resposta de /terror");
                    return;
                }
                let selected = Self::option_string(&command, "podcast").unwrap_or_default();
                let Some(id) = selected.strip_prefix("terror:") else {
                    let _ = command.edit_response(&ctx.http, EditInteractionResponse::new().content("Escolha um podcast na lista de sugestões.")).await;
                    return;
                };
                let Some(source) = podcast::find_source(id) else {
                    let _ = command.edit_response(&ctx.http, EditInteractionResponse::new().content("Podcast não encontrado no catálogo.")).await;
                    return;
                };

                let episode_choice = Self::option_string(&command, "episodio").unwrap_or_else(|| "latest".to_string());
                match podcast::episodes(source).await {
                    Ok(episodes) => {
                        let episode_index = if episode_choice == "latest" {
                            Some(0)
                        } else {
                            episode_choice.strip_prefix("episode:")
                                .and_then(|value| value.parse::<usize>().ok())
                        };
                        let Some(episode) = episode_index.and_then(|index| episodes.get(index)).cloned() else {
                            let _ = command.edit_response(&ctx.http, EditInteractionResponse::new().content("Episódio não encontrado. Abra novamente as sugestões de /terror e escolha outro episódio.")).await;
                            return;
                        };

                        let radio = Radio {
                            name: format!("{} — {}", source.name, episode.title.chars().take(120).collect::<String>()),
                            stream_url: episode.audio_url,
                            is_hls: false,
                        };
                        if let Err(error) = self.store.set_active(&radio) {
                            warn!(%error, "Não foi possível persistir o episódio selecionado");
                        }
                        match Self::play_station(ctx, &self.config, &self.current_station, radio.clone(), false).await {
                            Ok(()) => {
                                let label = if episode_choice == "latest" { "episódio mais recente" } else { "episódio selecionado" };
                                let _ = command.edit_response(&ctx.http, EditInteractionResponse::new().content(format!("**{}**\\nReproduzindo o {label} de **{}**. O bot permanecerá conectado à call.", episode.title, source.name))).await;
                            }
                            Err(error) => {
                                spawn_stream_recovery(ctx.clone(), self.config.clone(), self.current_station.clone(), radio, false);
                                let _ = command.edit_response(&ctx.http, EditInteractionResponse::new().content(format!("Não foi possível iniciar o episódio: {error:#}. Vou tentar recuperar automaticamente."))).await;
                            }
                        }
                    }
                    Err(error) => {
                        let _ = command.edit_response(&ctx.http, EditInteractionResponse::new().content(format!("Não consegui obter episódios de **{}**: {error:#}", source.name))).await;
                    }
                }
            }
            "radios" => {
                let result = self.store.list().map(|items| {
                    if items.is_empty() {
                        "Nenhuma rádio manual cadastrada. Use **/radio** para pesquisar no catálogo brasileiro.".to_string()
                    } else {
                        items.iter().map(|radio| format!("• **{}**", radio.name)).collect::<Vec<_>>().join("\n")
                    }
                });
                Self::respond(&command, ctx, result.unwrap_or_else(|error| format!("Erro no SQLite: {error}"))).await;
            }
            "radio_add" => {
                let name = Self::option_string(&command, "nome").unwrap_or_default().trim().to_string();
                let url = Self::option_string(&command, "url").unwrap_or_default().trim().to_string();
                if name.is_empty()
                    || name.chars().count() > 80
                    || url.len() > 2048
                    || !(url.starts_with("https://") || url.starts_with("http://"))
                {
                    Self::respond(&command, ctx, "Informe um nome e uma URL HTTP/HTTPS válida.").await;
                    return;
                }
                let radio = Radio {
                    name: name.clone(),
                    is_hls: is_hls_url(&url),
                    stream_url: url,
                };
                match self.store.add(&radio) {
                    Ok(()) => Self::respond(&command, ctx, format!("Estação **{name}** cadastrada no catálogo local.")).await,
                    Err(error) => Self::respond(&command, ctx, format!("Não foi possível salvar: {error}")).await,
                }
            }
            "radio" => {
                if let Err(error) = command.defer_ephemeral(&ctx.http).await {
                    warn!(%error, "Não foi possível adiar a resposta de /radio");
                    return;
                }
                let selected = Self::option_string(&command, "estacao").unwrap_or_default();
                if selected.trim().is_empty() {
                    let _ = command.edit_response(&ctx.http, EditInteractionResponse::new().content("Escolha uma estação na lista de sugestões do comando.")).await;
                    return;
                }

                let (radio, suffix) = if let Some(local_name) = selected.strip_prefix("local:") {
                    match self.store.get(local_name) {
                        Ok(Some(radio)) => (radio, String::new()),
                        Ok(None) => {
                            let _ = command.edit_response(&ctx.http, EditInteractionResponse::new().content("A estação local não existe mais. Pesquise novamente com /radio.")).await;
                            return;
                        }
                        Err(error) => {
                            let _ = command.edit_response(&ctx.http, EditInteractionResponse::new().content(format!("Erro ao consultar o catálogo local: {error}"))).await;
                            return;
                        }
                    }
                } else {
                    let station = match self.browser.station_by_uuid(&selected).await {
                        Ok(station) => station,
                        Err(error) => {
                            let _ = command.edit_response(&ctx.http, EditInteractionResponse::new().content(format!("Não consegui recuperar essa rádio no Radio Browser: {error}"))).await;
                            return;
                        }
                    };
                    let stream = station.stream_url().trim().to_string();
                    if !(stream.starts_with("https://") || stream.starts_with("http://")) {
                        let _ = command.edit_response(&ctx.http, EditInteractionResponse::new().content("Essa estação não possui um endereço de transmissão válido. Escolha outra rádio.")).await;
                        return;
                    }
                    let browser = self.browser.clone();
                    let station_uuid = station.stationuuid.clone();
                    tokio::spawn(async move { browser.register_click(&station_uuid).await; });
                    let place = if station.state.trim().is_empty() { station.country.clone() } else { station.state.clone() };
                    let suffix = if place.trim().is_empty() { String::new() } else { format!(" · {place}") };
                    (
                        Radio {
                            name: station.name,
                            stream_url: stream.clone(),
                            is_hls: station.hls != 0 || is_hls_url(&stream),
                        },
                        suffix,
                    )
                };

                if let Err(error) = self.store.set_active(&radio) {
                    warn!(%error, "Não foi possível persistir a rádio selecionada");
                }
                match Self::play_station(ctx, &self.config, &self.current_station, radio.clone(), false).await {
                    Ok(()) => {
                        let _ = command.edit_response(&ctx.http, EditInteractionResponse::new().content(format!("📻 Transmitindo **{}**{}. O bot permanecerá conectado à call.", radio.name, suffix))).await;
                    }
                    Err(error) => {
                        spawn_stream_recovery(ctx.clone(), self.config.clone(), self.current_station.clone(), radio.clone(), false);
                        let _ = command.edit_response(&ctx.http, EditInteractionResponse::new().content(format!("Não foi possível iniciar a rádio agora: {error:#}. Vou tentar recuperar o stream automaticamente."))).await;
                    }
                }
            }
            "parar" => {
                *self.current_station.write().await = None;
                let manager = songbird::get(ctx).await.expect("Songbird").clone();
                if let Some(call) = manager.get(GuildId::new(self.config.guild_id)) {
                    call.lock().await.stop();
                }
                if let Err(error) = self.store.clear_active() {
                    warn!(%error, "Não foi possível limpar a rádio persistida");
                }
                Self::respond(&command, ctx, "Transmissão interrompida. O bot continua na call.").await;
            }
            "tocando" => {
                let current = self.current_station.read().await.clone();
                let message = current.map(|radio| format!("Estação atual: **{}**.", radio.name))
                    .unwrap_or_else(|| "Nenhuma estação está transmitindo.".into());
                Self::respond(&command, ctx, message).await;
            }
            "entrar" | "reconectar" => {
                let radio = self.current_station.read().await.clone()
                    .or_else(|| self.store.active().ok().flatten());
                if let Some(radio) = radio {
                    match Self::play_station(ctx, &self.config, &self.current_station, radio.clone(), false).await {
                        Ok(()) => Self::respond(&command, ctx, format!("Conectado ao canal configurado. Transmissão de **{}** retomada.", radio.name)).await,
                        Err(error) => {
                            spawn_stream_recovery(ctx.clone(), self.config.clone(), self.current_station.clone(), radio, false);
                            Self::respond(&command, ctx, format!("Não foi possível retomar a transmissão: {error}. Vou tentar novamente automaticamente.")).await;
                        }
                    }
                } else {
                    match Self::join_configured_channel(ctx, &self.config).await {
                        Ok(()) => Self::respond(&command, ctx, "Conexão de voz solicitada para o canal configurado.").await,
                        Err(error) => Self::respond(&command, ctx, format!("Falha na conexão: {error}")).await,
                    }
                }
            },
            _ => Self::respond(&command, ctx, "Comando não reconhecido.").await,
        }
    }

    fn start_watchdog(&self, ctx: Context) {
        if self.watchdog_started.swap(true, Ordering::SeqCst) {
            return;
        }
        let config = self.config.clone();
        let current = self.current_station.clone();
        let store = self.store.clone();

        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(20));
            loop {
                interval.tick().await;
                let manager = match songbird::get(&ctx).await {
                    Some(manager) => manager.clone(),
                    None => {
                        warn!("Songbird indisponível durante a verificação de conexão");
                        continue;
                    }
                };
                let guild = GuildId::new(config.guild_id);
                let connected = manager.get(guild).is_some_and(|call| {
                    call.try_lock().map(|call| {
                        call.current_channel() == Some(ChannelId::new(config.voice_channel_id).into())
                            && call.current_connection().is_some()
                    }).unwrap_or(true)
                });
                if connected {
                    continue;
                }

                warn!("Bot fora do canal de voz; iniciando reconexão automática");
                match Self::join_configured_channel(&ctx, &config).await {
                    Ok(()) => {
                        let radio = current.read().await.clone()
                            .or_else(|| store.active().ok().flatten());
                        if let Some(radio) = radio {
                            if let Err(error) = Self::play_station(&ctx, &config, &current, radio.clone(), false).await {
                                error!(error = %format!("{error:#}"), "Falha ao retomar a transmissão após reconexão");
                                spawn_stream_recovery(ctx.clone(), config.clone(), current.clone(), radio, false);
                            }
                        }
                    }
                    Err(error) => error!(%error, "Falha na reconexão automática; nova tentativa em 20 segundos"),
                }
            }
        });
    }

    async fn restore_radio(&self, ctx: &Context) {
        match self.store.active() {
            Ok(Some(radio)) => {
                match Self::play_station(ctx, &self.config, &self.current_station, radio.clone(), false).await {
                    Ok(()) => info!(station = %radio.name, "Rádio anterior restaurada"),
                    Err(error) => {
                        error!(error = %format!("{error:#}"), "Não foi possível restaurar a rádio anterior");
                        spawn_stream_recovery(ctx.clone(), self.config.clone(), self.current_station.clone(), radio, false);
                    },
                }
            }
            Ok(None) => info!("Nenhuma rádio anterior para restaurar"),
            Err(error) => error!(%error, "Não foi possível ler o estado persistido"),
        }
    }
}

struct StreamRecovery {
    ctx: Context,
    config: Arc<Config>,
    current: Arc<RwLock<Option<Radio>>>,
    radio: Radio,
}

#[async_trait]
impl VoiceEventHandler for StreamRecovery {
    async fn act(&self, _event: &EventContext<'_>) -> Option<Event> {
        spawn_stream_recovery(
            self.ctx.clone(),
            self.config.clone(),
            self.current.clone(),
            self.radio.clone(),
            true,
        );
        None
    }
}

#[async_trait]
impl EventHandler for Handler {
    async fn ready(&self, ctx: Context, ready: Ready) {
        info!(user = %ready.user.name, "Bot conectado ao Discord");
        self.register_commands(&ctx).await;
        match Self::join_configured_channel(&ctx, &self.config).await {
            Ok(()) => {
                info!("Bot conectado ao canal de voz configurado");
                self.restore_radio(&ctx).await;
            }
            Err(error) => error!(%error, "Não foi possível entrar automaticamente no canal de voz"),
        }
        self.start_watchdog(ctx);
    }

    async fn interaction_create(&self, ctx: Context, interaction: Interaction) {
        match interaction {
            Interaction::Command(command) => self.handle_command(&ctx, command).await,
            Interaction::Autocomplete(command) => self.autocomplete(&ctx, &command).await,
            _ => {}
        }
    }
}
