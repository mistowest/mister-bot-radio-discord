# Implantação

1. Crie a aplicação e o bot no Discord Developer Portal.
2. Convide com os escopos bot e applications.commands, concedendo View Channels, Connect e Speak.
3. Copie .env.example para .env e preencha token, servidor, canal e cargos.
4. Execute docker compose up -d --build e acompanhe os logs com docker compose logs -f radio-bot.

Atualização: execute git pull e depois docker compose up -d --build.

O volume radio-data mantém o SQLite entre recriações do container. A última estação selecionada é restaurada após reinicialização. O container usa restart: unless-stopped, portanto é recomendado hospedar em VPS com disponibilidade contínua.

O bot consulta a Radio Browser pela URL https://all.api.radio-browser.info; não é necessária chave de API. A pesquisa exibe até 25 opções por interação devido ao limite de autocomplete do Discord, não por limitação do catálogo.

Antes de produção, execute cargo fmt --check, cargo check e teste em um servidor Discord real. A disponibilidade do stream depende da emissora e do provedor externo.
