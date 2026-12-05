use crate::{
    config::Config,
    permissions::RuleEngine,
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
    input::{HlsRequest, HttpRequest, Input},
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tokio::sync::RwLock;
use tracing::{error, info, warn};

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
    ) -> anyhow::Result<()> {
        Self::join_configured_channel(ctx, config).await?;
        let manager = songbird::get(ctx).await.context("Songbird não inicializado")?.clone();
        let guild = GuildId::new(config.guild_id);
        let call_lock = manager.get(guild).context("Conexão de voz não ficou disponível")?;
        let mut call = call_lock.lock().await;
        call.stop();
        let stream_url = radio.stream_url.clone();
        let client = reqwest::Client::builder()
            .user_agent("MisTer-Radio/0.1")
            .build()
            .context("Não foi possível criar o cliente HTTP do stream")?;
        // Songbird 0.6.1 oferece HttpRequest e HlsRequest; a função ffmpeg()
        // não faz parte da API dessa versão.
        let source: Input = if stream_url.to_ascii_lowercase().contains(".m3u8") {
            HlsRequest::new(client, stream_url).into()
        } else {
            HttpRequest::new(client, stream_url).into()
        };
        let track = call.play_input(source);
        *current.write().await = Some(radio);
        let _ = track.add_event(
            Event::Track(TrackEvent::Error),
            StreamRecovery { ctx: ctx.clone(), config: Arc::new(config.clone()), current: current.clone() },
        );
        Ok(())
    }

    async fn autocomplete(&self, ctx: &Context, command: &CommandInteraction) {
        let query = command.data.autocomplete()
            .filter(|option| option.name == "estacao")
            .map(|option| option.value.trim())
            .unwrap_or("");
        let choices = match self.browser.search_brazil(query).await {
            Ok(stations) => stations.into_iter().filter(|station| {
                !station.stationuuid.is_empty() && !station.name.trim().is_empty()
                    && station.lastcheckok != 0 && !station.stream_url().trim().is_empty()
            }).take(25).collect::<Vec<_>>(),
            Err(error) => {
                warn!(%error, "Falha na busca de rádios para autocomplete");
                Vec::new()
            }
        };

        let mut response = CreateAutocompleteResponse::new();
        for station in choices {
            response = response.add_string_choice(station.label(), station.stationuuid);
        }
        if let Err(error) = command.create_response(&ctx.http, CreateInteractionResponse::Autocomplete(response)).await {
            warn!(%error, "Falha ao responder autocomplete de rádios");
        }
    }

    async fn handle_command(&self, ctx: &Context, command: CommandInteraction) {
        if !self.authorized(&command).await {
            Self::respond(&command, ctx, "Você não tem permissão para controlar a rádio. É necessário ser administrador ou possuir o cargo autorizado.").await;
            return;
        }

        match command.data.name.as_str() {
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
                let name = Self::option_string(&command, "nome").unwrap_or_default();
                let url = Self::option_string(&command, "url").unwrap_or_default();
                if name.trim().is_empty() || !(url.starts_with("https://") || url.starts_with("http://")) {
                    Self::respond(&command, ctx, "Informe um nome e uma URL HTTP/HTTPS válida.").await;
                    return;
                }
                match self.store.add(&Radio { name: name.clone(), stream_url: url }) {
                    Ok(()) => Self::respond(&command, ctx, format!("Estação **{name}** cadastrada no catálogo local.")).await,
                    Err(error) => Self::respond(&command, ctx, format!("Não foi possível salvar: {error}")).await,
                }
            }
            "radio" => {
                if let Err(error) = command.defer_ephemeral(&ctx.http).await {
                    warn!(%error, "Não foi possível adiar a resposta de /radio");
                    return;
                }
                let uuid = Self::option_string(&command, "estacao").unwrap_or_default();
                if uuid.trim().is_empty() {
                    let _ = command.edit_response(&ctx.http, EditInteractionResponse::new().content("Escolha uma estação na lista de sugestões do comando.")).await;
                    return;
                }
                let station = match self.browser.station_by_uuid(&uuid).await {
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
                let radio = Radio { name: station.name.clone(), stream_url: stream };
                match Self::play_station(ctx, &self.config, &self.current_station, radio.clone()).await {
                    Ok(()) => {
                        if let Err(error) = self.store.set_active(&radio) {
                            warn!(%error, "Não foi possível persistir a rádio ativa");
                        }
                        let place = if station.state.trim().is_empty() { station.country.clone() } else { station.state.clone() };
                        let suffix = if place.trim().is_empty() { String::new() } else { format!(" · {place}") };
                        let _ = command.edit_response(&ctx.http, EditInteractionResponse::new().content(format!("📻 Transmitindo **{}**{}. O bot permanecerá conectado à call.", radio.name, suffix))).await;
                    }
                    Err(error) => { let _ = command.edit_response(&ctx.http, EditInteractionResponse::new().content(format!("Não foi possível iniciar a rádio: {error}"))).await; },
                }
            }
            "parar" => {
                let manager = songbird::get(ctx).await.expect("Songbird").clone();
                if let Some(call) = manager.get(GuildId::new(self.config.guild_id)) {
                    call.lock().await.stop();
                }
                *self.current_station.write().await = None;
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
            "entrar" | "reconectar" => match Self::join_configured_channel(ctx, &self.config).await {
                Ok(()) => Self::respond(&command, ctx, "Conexão de voz solicitada para o canal configurado.").await,
                Err(error) => Self::respond(&command, ctx, format!("Falha na conexão: {error}")).await,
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
                            if let Err(error) = Self::play_station(&ctx, &config, &current, radio).await {
                                error!(%error, "Falha ao retomar a transmissão após reconexão");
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
                match Self::play_station(ctx, &self.config, &self.current_station, radio.clone()).await {
                    Ok(()) => info!(station = %radio.name, "Rádio anterior restaurada"),
                    Err(error) => error!(%error, "Não foi possível restaurar a rádio anterior"),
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
}

#[async_trait]
impl VoiceEventHandler for StreamRecovery {
    async fn act(&self, _event: &EventContext<'_>) -> Option<Event> {
        let ctx = self.ctx.clone();
        let config = self.config.clone();
        let current = self.current.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            if let Some(radio) = current.read().await.clone() {
                warn!(station = %radio.name, "A faixa de rádio reportou erro; tentando reiniciar o stream");
                if let Err(error) = Handler::play_station(&ctx, &config, &current, radio).await {
                    error!(%error, "Falha ao recuperar o stream com erro");
                }
            }
        });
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
