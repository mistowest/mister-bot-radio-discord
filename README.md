# MisTers Radio Bot

Bot de rádio contínua para um servidor Discord. O núcleo de conexão e voz é escrito em Rust; as regras de autorização são executadas em Lua; o estado e o catálogo manual são persistidos em SQLite.

## Funcionalidades

- Pesquisa estações brasileiras usando a API pública Radio Browser.
- O comando /radio oferece autocomplete: digite parte do nome e escolha uma das até 25 estações retornadas pelo catálogo.
- Pesquisa padrão retorna estações brasileiras populares; cada nova consulta é feita sob demanda.
- O bot entra no canal de voz configurado ao iniciar e restaura a última estação salva.
- Verificação periódica da presença na call, com tentativa de reconexão e retomada da estação quando a conexão desaparece.
- Controle restrito a administradores ou aos cargos configurados.
- Cadastro opcional de streams próprios no SQLite.

## Tecnologia

- Rust, Serenity 0.12 e Songbird 0.6.1.
- Radio Browser API para catálogo e descoberta de streams.
- Lua 5.4 via mlua para regras de autorização.
- SQLite para estado da rádio e catálogo manual.
- Docker Compose com política de reinício.

## Configuração

1. Copie .env.example para .env.
2. Preencha DISCORD_TOKEN e GUILD_ID.
3. Confira VOICE_CHANNEL_ID.
4. Preencha AUTHORIZED_ROLE_IDS com IDs de cargos separados por vírgula. Administradores sempre podem controlar o bot.
5. Inicie com docker compose up -d --build.

No Discord Developer Portal, convide o bot com os escopos bot e applications.commands, e permissões View Channels, Connect e Speak. O Gateway usa Guilds e Guild Voice States.

## Comandos

- /radio estacao: pesquisa e seleciona uma rádio brasileira pelo autocomplete.
- /radios lista rádios cadastradas manualmente.
- /radio_add nome: url: salva uma URL direta no catálogo local.
- /parar interrompe o áudio, mas mantém o bot conectado.
- /tocando mostra a estação atual.
- /entrar ou /reconectar solicita conexão ao canal configurado.

O autocomplete do Discord aceita no máximo 25 opções por interação. Isso é apenas o limite da lista exibida: o bot consulta novamente o Radio Browser conforme o texto digitado, então não fica limitado a 25 rádios no catálogo brasileiro.

## Como a busca funciona

O bot consulta https://all.api.radio-browser.info/json/stations/search com countrycode=BR, hidebroken=true, ordenação por popularidade e limite de 25 resultados. O host all.api.radio-browser.info é usado para distribuir as consultas entre os servidores disponíveis. Ao selecionar uma estação, o bot recupera o stream pelo UUID e registra o clique na API.

O catálogo é colaborativo. Algumas estações podem ter streams temporariamente indisponíveis, mesmo quando aparecem como saudáveis na API. Nesses casos, escolha outra estação ou cadastre um stream alternativo com /radio_add.

## Persistência e disponibilidade

O SQLite mantém a última rádio selecionada entre reinicializações. O Docker Compose usa restart: unless-stopped; isso reinicia o processo/container, mas não substitui a disponibilidade do VPS nem garante que o provedor da rádio permaneça online.

A rotina de watchdog verifica a conexão de voz periodicamente e tenta entrar novamente se o bot deixar de estar no canal. Falhas do próprio stream podem exigir a seleção de outra estação; a recuperação automática do canal não significa garantia de disponibilidade de terceiros.

## Desenvolvimento

Execute cargo fmt --check, cargo check e cargo test antes de publicar uma versão.

Status: integração publicada no repositório, ainda precisa passar por build/CI e teste real em um servidor Discord antes de ser considerada pronta para produção.

## Segurança

Não publique o token. O arquivo .env é ignorado pelo Git. Use streams que você tem autorização para retransmitir.
