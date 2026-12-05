# Implantação

1. Crie a aplicação e o bot no Discord Developer Portal.
2. Habilite os intents necessários e convide o bot ao servidor com permissões de visualizar canais, conectar, falar e usar comandos de aplicação.
3. Copie `.env.example` para `.env` e preencha token, servidor, canal e cargos.
4. Execute:

```bash
docker compose up -d --build
docker compose logs -f radio-bot
```

Atualização:

```bash
git pull
docker compose up -d --build
```

O volume `radio-data` mantém o SQLite entre recriações do container. Para backup, pare o serviço e faça uma cópia do volume ou use uma rotina consistente de backup SQLite.
