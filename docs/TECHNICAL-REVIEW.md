# Revisão técnica e decisões de implementação

Esta revisão foi feita em dezembro de 2026 com base na documentação oficial do Discord, Songbird, Symphonia e Radio Browser.

## 1. Voz do Discord e DAVE

O Discord passou a exigir clientes compatíveis com DAVE para chamadas de voz elegíveis em 3 de março de 2026. Clientes desatualizados podem ser rejeitados pelo gateway de voz com o código 4017.

O projeto permanece em Songbird 0.6.1. Essa versão inclui a dependência `davey` no conjunto padrão de recursos do driver, além da integração com Serenity. Não desative os recursos padrão do Songbird sem validar novamente DAVE e o transporte de voz.

Referências:
- Discord — [A/V E2EE Enforcement for Non-Stage Voice Calls](https://support.discord.com/hc/en-us/articles/38749827197591-A-V-E2EE-Enforcement-for-Non-Stage-Voice-Calls)
- Discord — [DAVE Protocol](https://github.com/discord/dave-protocol)
- Songbird — [versão 0.6.1 e recursos](https://docs.rs/crate/songbird/0.6.1/features)

## 2. Entrada e decodificação de áudio

Songbird usa Symphonia para demux e decodificação. A documentação do Songbird deixa explícito que codecs adicionais precisam ser habilitados pela aplicação. A versão 0.6.1 fornece `HttpRequest` e `HlsRequest`; não existe uma função pública `songbird::input::ffmpeg` nessa API. Além disso, o decoder AAC da série Symphonia 0.5 implementa AAC-LC, não HE-AAC/AAC+, formato usado por diversas rádios brasileiras.

Decisões aplicadas:
- Usar `HttpRequest` para streams HTTP/HTTPS comuns.
- Usar `HlsRequest` quando o Radio Browser marcar `hls=1` ou a URL terminar em `.m3u8`.
- Manter habilitados codecs comuns e incluir MPEG Audio Layer I/II, AIFF e CAF.
- Reutilizar um cliente HTTP de áudio para aproveitar o pool de conexões.
- Chamar `TrackHandle::make_playable_async` antes de confirmar sucesso, para capturar erros de inicialização no próprio comando.
- Não manter o mutex da chamada de voz bloqueado durante a preparação assíncrona do stream.
- Se Symphonia falhar ou exceder o timeout, iniciar FFmpeg como fallback. O processo gera PCM float estéreo a 48 kHz.
- Integrar o processo ao Songbird com `RawAdapter` e `ChildContainer`: `ReadOnlySource` envolve a saída do processo e `RawAdapter` adiciona o cabeçalho PCM que o decodificador do Songbird espera. O `ChildContainer` encerra o processo ao descartar a faixa.

Referências:
- Songbird — [input module](https://docs.rs/songbird/0.6.1/songbird/input/index.html)
- Songbird — [HttpRequest](https://docs.rs/songbird/0.6.1/songbird/input/struct.HttpRequest.html)
- Songbird — [HlsRequest](https://docs.rs/songbird/0.6.1/songbird/input/struct.HlsRequest.html)
- Songbird — [TrackHandle](https://docs.rs/songbird/0.6.1/songbird/tracks/struct.TrackHandle.html)
- Symphonia — [recursos de codecs e formatos na série 0.5](https://docs.rs/crate/symphonia/0.5.5/features)
- Symphonia AAC — [suporte ao perfil AAC-LC](https://docs.rs/crate/symphonia-codec-aac/0.5.5)
- Songbird — [ChildContainer](https://docs.rs/songbird/0.6.1/songbird/input/struct.ChildContainer.html)
- Songbird — [RawAdapter](https://docs.rs/songbird/0.6.1/songbird/input/struct.RawAdapter.html)
- FFmpeg — [codecs](https://ffmpeg.org/ffmpeg-codecs.html)

## 3. Radio Browser

O Radio Browser é um serviço comunitário sem garantia de disponibilidade. Sua documentação recomenda:
- Usar o endpoint distribuído `all.api.radio-browser.info`, em vez de fixar um servidor individual.
- Enviar um User-Agent descritivo.
- Registrar cada reprodução com `/json/url/{stationuuid}`.
- Preferir UUIDs, não IDs numéricos.
- Usar `url_resolved` quando disponível, pois ele representa URLs após resolução de playlists e redirecionamentos.

Decisões aplicadas:
- Manter o endpoint distribuído `all.api.radio-browser.info`.
- Definir User-Agent com nome, versão e URL do projeto.
- Adicionar timeout de conexão e de requisição às consultas de catálogo.
- Repetir até três vezes erros de rede, HTTP 429 e HTTP 5xx com atraso curto.
- Ler o campo `hls` e persistir essa informação com a estação.
- Preservar o registro de cliques ao selecionar estações remotas.

Referências:
- Radio Browser — [guia de uso da API](https://api.radio-browser.info/)
- Radio Browser — [referência completa da API e estrutura Station](https://docs.radio-browser.info/)

## 4. Recuperação e concorrência

Falhas de stream e falhas de conexão Discord são problemas diferentes. O watchdog cuida da conexão de voz; o evento `TrackEvent::Error` cuida de falhas durante a reprodução.

Decisões aplicadas:
- A preparação inicial do stream é aguardada e erros são devolvidos ao comando.
- Falhas de stream iniciam novas tentativas com backoff exponencial limitado a 48 segundos.
- A rotina compara a estação que falhou com a estação atualmente selecionada. Assim, um erro atrasado da estação anterior não deve substituir a estação nova.
- O comando `/parar` limpa a estação atual antes de parar a faixa, impedindo que a rotina de recuperação a reinicie.

Referências:
- Songbird — [TrackEvent](https://docs.rs/songbird/0.6.1/songbird/events/enum.TrackEvent.html)
- Tokio — [time and sleep](https://docs.rs/tokio/latest/tokio/time/index.html)

## 5. Persistência

O banco usa SQLite com WAL e `synchronous=NORMAL`. A coluna de tipo HLS foi adicionada por migração aditiva, sem remover o catálogo local nem a estação ativa de bancos já existentes. Testes automatizados cobrem banco novo, persistência do indicador HLS e migração do esquema anterior.

Referências:
- SQLite — [Write-Ahead Logging](https://sqlite.org/wal.html)
- SQLite — [PRAGMA synchronous](https://sqlite.org/pragma.html#pragma_synchronous)

## 6. Build e implantação

O Dockerfile usa a imagem oficial `rust:1.100.1-slim-bookworm` no estágio de build e Debian Bookworm slim no runtime. As dependências são compiladas numa camada separada de `src/`, de modo que mudanças de código não invalidem a camada de dependências. O runtime instala FFmpeg como fallback de decodificação para HE-AAC/AAC+ e streams incompatíveis com Symphonia. O processo captura SIGTERM (Docker/Dokploy) e Ctrl+C, solicita o encerramento dos shards do Serenity e aguarda a conclusão do gateway antes de sair.

O CI usa cache Rust e executa testes/compilação de todos os targets.

Referências:
- Docker — [multi-stage builds](https://docs.docker.com/build/building/multi-stage/)
- Docker Hub — [tags oficiais do Rust](https://hub.docker.com/_/rust?tab=tags)
- Docker — [build cache](https://docs.docker.com/build/cache/)
- Serenity — [Client and shard shutdown](https://docs.rs/serenity/0.12.5/serenity/client/struct.Client.html)
- Tokio — [graceful shutdown](https://tokio.rs/tokio/topics/shutdown)

## 7. Validação ainda necessária

Build e testes automatizados não provam que todo stream de rádio é compatível. Antes de produção, testar no servidor Discord:
1. MP3 por HTTP e HTTPS.
2. AAC por HTTP/HTTPS.
3. HLS com URL `.m3u8` e HLS identificado apenas pelo campo `hls`.
4. Stream que redireciona para outro host.
5. Stream que cai depois de tocar por alguns minutos.
6. Reconexão de voz depois de reiniciar o bot e depois de uma desconexão do Discord.

O serviço não pode garantir a disponibilidade de streams de terceiros, nem contornar bloqueios geográficos, autenticação, hotlink protection ou restrições impostas pelos provedores de rádio.
