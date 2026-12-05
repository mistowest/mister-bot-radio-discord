use crate::{config::Config, permissions::RuleEngine, store::{Radio, RadioStore}};
use serenity::{
    all::{
        ChannelId, CommandDataOptionValue, CommandInteraction, CommandOptionType, Context,
        CreateCommand, CreateCommandOption, CreateInteractionResponse,
        CreateInteractionResponseMessage, EventHandler, GatewayIntents, GuildId,
        Interaction, Ready,
    },
    async_trait,
};
use songbird::input::HttpRequest;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::{error, info, warn};

pub struct Handler {
    config: Arc<Config>,
    store: Arc<RadioStore>,
    rules: RuleEngine,
    current_station: RwLock<Option<String>>,
}

impl Handler {
    pub fn new(config: Arc<Config>, store: Arc<RadioStore>) -> Self {
        let rules = RuleEngine::load(&config.lua_rules_path)
            .expect("Não foi possível carregar lua/core.lua");
        Self { config, store, rules, current_station: RwLock::new(None) }
    }

    async fn register_commands(&self, ctx: &Context) {
        let commands = vec![
            CreateCommand::new("radio").description("Inicia ou troca a estação")
                .add_option(CreateCommandOption::new(CommandOptionType::String, "nome", "Nome da estação").required(true)),
            CreateCommand::new("radio_add").description("Adiciona ou atualiza uma estação")
                .add_option(CreateCommandOption::new(CommandOptionType::String, "nome", "Nome da estação").required(true))
                .add_option(CreateCommandOption::new(CommandOptionType::String, "url", "URL direta do stream").required(true)),
            CreateCommand::new("radios").description("Lista as estações cadastradas"),
            CreateCommand::new("radio_current").description("Mostra a estação atual"),
            CreateCommand::new("radio_stop").description("Interrompe a transmissão"),
            CreateCommand::new("radio_reconnect").description("Reconecta ao canal de voz configurado"),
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

    async fn authorized(&self, command: &CommandInteraction, ctx: &Context) -> bool {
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
                let _ = ctx;
                false
            }
        }
    }

    async fn join_configured_channel(&self, ctx: &Context) -> anyhow::Result<()> {
        let manager = songbird::get(ctx).await.context("Songbird não inicializado")?.clone();
        manager.join(
            GuildId::new(self.config.guild_id),
            ChannelId::new(self.config.voice_channel_id),
        ).await.map_err(|error| anyhow::anyhow!("Falha ao entrar no canal: {error}"))?;
        Ok(())
    }

    async fn handle_command(&self, ctx: &Context, command: CommandInteraction) {
        if !self.authorized(&command, ctx).await {
            Self::respond(&command, ctx, "Você não tem permissão para controlar a rádio.").await;
            return;
        }

        match command.data.name.as_str() {
            "radios" => {
                let result = self.store.list().map(|items| {
                    if items.is_empty() { "Nenhuma rádio cadastrada.".to_string() }
                    else { items.iter().map(|radio| format!("• **{}**", radio.name)).collect::<Vec<_>>().join("\n") }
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
                    Ok(()) => Self::respond(&command, ctx, format!("Estação **{name}** cadastrada.")).await,
                    Err(error) => Self::respond(&command, ctx, format!("Não foi possível salvar: {error}")).await,
                }
            }
            "radio" => {
                let name = Self::option_string(&command, "nome").unwrap_or_default();
                let radio = match self.store.get(&name) {
                    Ok(Some(radio)) => radio,
                    Ok(None) => { Self::respond(&command, ctx, "Estação não encontrada. Use /radios.").await; return; }
                    Err(error) => { Self::respond(&command, ctx, format!("Erro no catálogo: {error}")).await; return; }
                };
                if let Err(error) = self.join_configured_channel(ctx).await {
                    Self::respond(&command, ctx, format!("Não foi possível conectar à voz: {error}")).await;
                    return;
                }
                let manager = songbird::get(ctx).await.expect("Songbird").clone();
                let guild = GuildId::new(self.config.guild_id);
                if let Some(call_lock) = manager.get(guild) {
                    let mut call = call_lock.lock().await;
                    let source = HttpRequest::new(reqwest::Client::new(), radio.stream_url.clone());
                    call.play_input(source.into());
                    *self.current_station.write().await = Some(radio.name.clone());
                    Self::respond(&command, ctx, format!("Transmitindo **{}**.", radio.name)).await;
                } else {
                    Self::respond(&command, ctx, "A conexão de voz não ficou disponível.").await;
                }
            }
            "radio_stop" => {
                let manager = songbird::get(ctx).await.expect("Songbird").clone();
                if let Some(call) = manager.get(GuildId::new(self.config.guild_id)) {
                    call.lock().await.stop();
                }
                *self.current_station.write().await = None;
                Self::respond(&command, ctx, "Transmissão interrompida.").await;
            }
            "radio_reconnect" => match self.join_configured_channel(ctx).await {
                Ok(()) => Self::respond(&command, ctx, "Conexão de voz solicitada novamente.").await,
                Err(error) => Self::respond(&command, ctx, format!("Falha na reconexão: {error}")).await,
            },
            "radio_current" => {
                let current = self.current_station.read().await.clone();
                let message = current.map(|name| format!("Estação atual: **{name}**.")).unwrap_or_else(|| "Nenhuma estação está transmitindo.".into());
                Self::respond(&command, ctx, message).await;
            }
            _ => Self::respond(&command, ctx, "Comando não reconhecido.").await,
        }
    }
}

#[async_trait]
impl EventHandler for Handler {
    async fn ready(&self, ctx: Context, ready: Ready) {
        info!(user = %ready.user.name, "Bot conectado ao Discord");
        self.register_commands(&ctx).await;
        match self.join_configured_channel(&ctx).await {
            Ok(()) => info!("Bot entrou no canal de voz; aguardando comando de rádio"),
            Err(error) => error!(%error, "Não foi possível entrar automaticamente no canal de voz"),
        }
    }

    async fn interaction_create(&self, ctx: Context, interaction: Interaction) {
        if let Interaction::Command(command) = interaction {
            self.handle_command(&ctx, command).await;
        }
    }
}
