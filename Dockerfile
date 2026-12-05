FROM rust:1.86-bookworm AS builder
WORKDIR /build
RUN apt-get update && apt-get install -y --no-install-recommends     pkg-config cmake build-essential libopus-dev ffmpeg ca-certificates     && rm -rf /var/lib/apt/lists/*
COPY Cargo.toml ./
COPY src ./src
RUN cargo build --release

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends     ca-certificates ffmpeg libopus0     && rm -rf /var/lib/apt/lists/*     && useradd --system --uid 10001 --create-home bot
WORKDIR /app
COPY --from=builder /build/target/release/misters-radio-bot /usr/local/bin/misters-radio-bot
COPY lua ./lua
RUN mkdir -p /app/data && chown -R bot:bot /app
USER bot
ENV DATABASE_PATH=/app/data/radios.sqlite3 LUA_RULES_PATH=/app/lua/core.lua
CMD ["misters-radio-bot"]
