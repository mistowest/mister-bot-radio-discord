# Arquitetura

## Componentes

- Serenity: Gateway e API HTTP do Discord.
- Songbird 0.6.1: conexão de voz e transporte de áudio, incluindo compatibilidade com DAVE.
- Radio Browser: descoberta de estações brasileiras, metadados e URLs de stream.
- Lua 5.4 (mlua): regras de autorização.
- SQLite: catálogo manual e última estação selecionada.

## Fluxo de rádio

1. O usuário chama /radio.
2. O autocomplete consulta a Radio Browser com countrycode=BR e apresenta até 25 opções relevantes.
3. O usuário escolhe uma estação; o UUID é usado para recuperar seus dados completos.
4. O bot registra a reprodução na API, conecta ao canal configurado e inicia o stream.
5. O nome e a URL ficam persistidos no SQLite para restauração após reinicialização.

## Disponibilidade

Na inicialização, o bot entra no canal configurado e tenta restaurar a última rádio. Um watchdog executa verificações periódicas; se não houver conexão de voz ativa no canal esperado, tenta reconectar e retomar a estação persistida.

Isso cobre reinicializações do processo/container e parte das desconexões do Discord. Não garante que uma estação de terceiros continue online nem que o host do bot tenha disponibilidade 24/7.

## Segurança

A autorização é aplicada antes dos comandos de controle e delegada às regras Lua. Administradores do Discord têm acesso; os demais usuários precisam possuir um cargo listado em AUTHORIZED_ROLE_IDS.
