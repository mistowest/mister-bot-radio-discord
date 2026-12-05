# Arquitetura

## Componentes

- **Serenity:** Gateway e API HTTP do Discord.
- **Songbird 0.6.1:** ciclo de vida da conexão de voz e transporte de áudio, incluindo DAVE.
- **FFmpeg:** ferramenta disponível no container para normalização e suporte a streams que precisem de transcodificação.
- **Lua 5.4 (mlua):** regras de autorização e lógica de domínio.
- **SQLite:** catálogo persistente de estações.

## Fluxo de inicialização

1. Carrega e valida variáveis de ambiente.
2. Inicializa o SQLite.
3. Carrega `lua/core.lua`.
4. Conecta ao Gateway do Discord.
5. Registra comandos do servidor.
6. Entra no canal de voz configurado sem iniciar reprodução.

## Segurança

A autorização é aplicada no servidor e também no código Lua. Administradores do Discord têm acesso; demais usuários precisam possuir um cargo listado em `AUTHORIZED_ROLE_IDS`. Não confie em permissões apenas visuais ou no cliente.

## Protocolo de voz

O Discord passou a exigir DAVE em chamadas de voz em 2026. Songbird 0.6.1 documenta suporte a DAVE; não substitua por versões antigas sem validar compatibilidade.
