# MisTers Radio Bot

Bot de rádio 24/7 para um servidor Discord. O núcleo de conexão e voz é escrito em Rust; a camada de regras de negócio é executada em Lua; o catálogo é persistido em SQLite.

## Estado do projeto

Implementação inicial em andamento. A conexão de voz usa Songbird 0.6 (com suporte ao protocolo DAVE exigido pelo Discord), Serenity e FFmpeg para fontes de rádio. Consulte [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Requisitos

- Docker + Docker Compose (recomendado), ou Rust stable, Lua 5.4, FFmpeg e dependências de compilação do Opus.
- Aplicação Discord com intents de Guilds e Guild Voice States.
- Permissões no servidor: View Channels, Connect, Speak e Use Application Commands.

## Configuração

1. Copie `.env.example` para `.env`.
2. Preencha `DISCORD_TOKEN` e `GUILD_ID`.
3. Informe o canal de voz em `VOICE_CHANNEL_ID`.
4. Configure os cargos em `AUTHORIZED_ROLE_IDS` (IDs separados por vírgula). Administradores do Discord sempre podem controlar o bot.
5. Inicie com `docker compose up -d --build`.

O bot entra no canal de voz ao iniciar, mas não começa a transmitir até alguém autorizado selecionar uma rádio.

## Comandos

- `/radio nome:` inicia ou troca para uma estação cadastrada.
- `/radio_add nome: url:` cadastra uma estação.
- `/radios` lista as estações.
- `/radio_current` mostra a estação atual.
- `/radio_stop` interrompe a transmissão sem sair do canal.
- `/radio_reconnect` reconecta ao canal configurado.

## Segurança

Não publique o token. O arquivo `.env` é ignorado pelo Git. Use URLs HTTPS sempre que a estação oferecer essa opção. Cadastre apenas streams que você tem autorização para retransmitir.

## Desenvolvimento

```bash
cargo fmt --check
cargo check
cargo test
```

O identificador do primeiro cargo autorizado informado inicialmente coincidia com o ID do canal de voz. Como IDs de canal e cargo são identificadores distintos e globalmente únicos, esse valor não foi incluído na configuração; adicione o ID correto em `AUTHORIZED_ROLE_IDS` antes de liberar o controle para esse cargo.
