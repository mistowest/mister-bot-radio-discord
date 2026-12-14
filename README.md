# MisTers Radio Bot

Bot de rádio contínua para um servidor Discord. O núcleo de conexão, voz e reprodução é escrito em Rust; as regras de autorização são executadas em Lua; o estado e o catálogo manual são persistidos em SQLite.

## Funcionalidades

- Pesquisa estações brasileiras usando a API pública Radio Browser.
- Catálogo separado de podcasts de terror em português via feeds RSS; `/terror` reproduz o episódio mais recente e `/podcasts` lista as fontes disponíveis. Fontes incluem Assustadoramente, Espaço do Terror e Darko's.
- Catálogo de rádios ao vivo de horror, dramas clássicos e programação paranormal; `/terror_radio` reproduz uma estação contínua e `/terror_radios` lista as opções.
- O comando `/radio` oferece autocomplete com até 25 opções, combinando estações online do catálogo e estações cadastradas localmente.
- Estações locais adicionadas com `/radio_add` também podem ser pesquisadas e reproduzidas pelo próprio `/radio`.
- Usa `url_resolved` e o indicador `hls` do Radio Browser para escolher o tipo de entrada correto.
- Prepara e valida o stream com Songbird antes de informar que a transmissão começou.
- Mantém o bot no canal de voz configurado e restaura a última estação após reinicialização.
- Recupera falhas de stream com espera progressiva (3, 6, 12, 24 e até 48 segundos), sem reiniciar em loop rápido.
- Verifica periodicamente a conexão de voz e tenta reconectar.
- Controle restrito a administradores ou aos cargos configurados.
- SQLite em WAL, com migração automática do banco existente sem apagar rádios cadastradas.

## Tecnologia

- Rust, Serenity 0.12 e Songbird 0.6.1.
- Songbird 0.6.1 inclui suporte ao protocolo DAVE exigido pelo Discord para conexões de voz atuais.
- Symphonia para decodificação nativa de MP3, AAC-LC, MP1/MP2, ALAC, FLAC, Vorbis, PCM e formatos comuns.
- FFmpeg como fallback para HE-AAC/AAC+, codecs ou streams que o Symphonia não consiga inicializar.
- Radio Browser API para catálogo e descoberta de streams.
- Lua 5.4 via mlua para regras de autorização.
- SQLite para estado da rádio e catálogo manual.
- Docker multi-stage com cache de dependências e Compose com política de reinício.

## Configuração

1. Copie `.env.example` para `.env`.
2. Preencha `DISCORD_TOKEN` e `GUILD_ID`.
3. Confira `VOICE_CHANNEL_ID`.
4. Opcionalmente, preencha `AUTHORIZED_ROLE_IDS` com IDs de cargos separados por vírgula. Se deixar vazio, somente administradores poderão controlar o bot.
5. Inicie com `docker compose up -d --build`. No Dokploy, mantenha os nomes de containers e imagens sob gerenciamento do Docker Compose: não defina `container_name` nem uma tag `image` fixa compartilhada entre projetos. Assim, cada projeto recebe nomes isolados e pode coexistir no mesmo servidor. Se houver mais de uma instância, configure também um nome de projeto Compose distinto para cada implantação.

No Discord Developer Portal, convide o bot com os escopos `bot` e `applications.commands`, e permissões View Channels, Connect e Speak. O Gateway usa os intents Guilds e Guild Voice States.

## Comandos

- `/radio estacao`: pesquisa e seleciona uma estação brasileira ou cadastrada localmente.
- `/radios`: lista rádios cadastradas manualmente.
- `/radio_add nome url`: salva uma URL HTTP/HTTPS direta no catálogo local. Nomes têm limite de 80 caracteres.
- `/podcasts`: lista os podcasts de terror em português integrados.
- `/terror podcast episodio`: permite escolher um podcast e um episódio específico ou selecionar o mais recente.
- `/terror_radios`: lista as estações contínuas de horror e paranormal.
- `/terror_radio estacao`: seleciona uma estação de terror ao vivo e reproduz no canal de voz.
- `/parar`: interrompe o áudio, mas mantém o bot conectado.
- `/tocando`: mostra a estação selecionada/em recuperação.
- `/entrar` ou `/reconectar`: solicita conexão ao canal configurado.

O autocomplete do Discord aceita no máximo 25 opções por interação. O bot consulta o Radio Browser conforme o texto digitado e combina os resultados com as estações locais correspondentes.

## Busca e reprodução

A busca usa `https://all.api.radio-browser.info`, o endpoint distribuído recomendado pelo projeto Radio Browser. As consultas têm timeout, identificação HTTP própria e repetição limitada para erros transitórios e respostas HTTP 429/5xx.

O catálogo é colaborativo e não garante que um stream esteja disponível no momento da reprodução. O campo `url_resolved` é preferido porque o Radio Browser o utiliza para resolver playlists e redirecionamentos. O campo `hls` é persistido junto à estação para selecionar HLS mesmo quando a URL não termina em `.m3u8`.

A reprodução tenta primeiro `HttpRequest` ou `HlsRequest` do Songbird. O cliente HTTP do stream é reutilizado para manter o pool de conexões. Antes de confirmar a reprodução, o bot chama `make_playable_async` para detectar falhas de inicialização. Se Symphonia não conseguir decodificar o stream (por exemplo, HE-AAC/AAC+), o bot inicia FFmpeg e entrega PCM float ao Songbird por meio de `RawAdapter`/`ChildContainer`; o processo é encerrado quando a faixa é descartada. Falhas posteriores disparam recuperação com backoff exponencial limitado.

## Podcasts de terror

O catálogo inicial inclui **Frequência Anômala** e **Relatos do Além**, com feeds RSS públicos. O comando `/terror` consulta o feed no momento da solicitação, extrai o título e o endereço de áudio do enclosure do episódio mais recente e entrega o áudio ao mesmo pipeline de reprodução usado pelas rádios. Não são cadastradas páginas de podcast ou links de vídeo como se fossem streams. O catálogo fica separado do Radio Browser; novos feeds devem ser validados antes de serem adicionados.

## Persistência e disponibilidade

O SQLite mantém a última rádio selecionada entre reinicializações. A inicialização aplica migrações aditivas para armazenar o tipo de stream HLS, preservando os dados anteriores. O banco usa WAL e sincronização NORMAL para reduzir contenção e custo de escrita em um bot de instância única.

O Compose usa `restart: unless-stopped`; isso reinicia o processo/container, mas não substitui a disponibilidade do VPS nem garante que o provedor da rádio permaneça online. O watchdog verifica a conexão Discord a cada 20 segundos. A recuperação do stream é independente da recuperação da conexão de voz.

## Docker e compilação

O Dockerfile compila as dependências numa camada separada de `src/` e instala FFmpeg apenas no estágio runtime para servir de fallback de codecs. Assim, alterações no código do bot não invalidam a camada de dependências. O CI usa cache de compilação Rust, cancela execuções antigas quando há um novo push e executa `cargo test --all-targets`. O processo trata SIGTERM e Ctrl+C, encerra os shards do Discord e aguarda o fechamento antes de sair.

Primeira compilação pode ser demorada porque Songbird, Serenity, Lua vendorizada e codecs são compilados. Compilações seguintes devem reaproveitar a camada de dependências enquanto `Cargo.toml` e a imagem base permanecerem iguais.

## Desenvolvimento

Execute:

```bash
cargo fmt --all
cargo test --all-targets
```

A aprovação do CI confirma compilação e testes automatizados. Ainda é necessário validar o áudio real no Discord com streams de diferentes codecs, HTTP/HTTPS e HLS antes de declarar a implantação pronta para produção.

## Segurança

- Nunca publique o token do bot.
- O arquivo `.env` é ignorado pelo Git.
- Use URLs de streams que você tem autorização para retransmitir.
- Restrinja o acesso aos comandos por meio de `AUTHORIZED_ROLE_IDS`; não conceda Administrator ao bot.
