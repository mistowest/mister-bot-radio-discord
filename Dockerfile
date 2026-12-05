FROM rust:1.100.1-slim-bookworm AS builder
WORKDIR /build

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config cmake build-essential libopus-dev ca-certificates \
    && rm -rf /var/lib/apt/lists/*

# Compile dependencies in a separate cached layer. Source edits won't invalidate it.
COPY Cargo.toml ./
RUN mkdir -p src \
    && printf 'fn main() {}\n' > src/main.rs \
    && cargo build --release \
    && rm -rf src

COPY src ./src
RUN cargo build --release

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates ffmpeg libopus0 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --create-home bot

WORKDIR /app
COPY --from=builder /build/target/release/misters-radio-bot /usr/local/bin/misters-radio-bot
COPY lua ./lua
RUN mkdir -p /app/data && chown -R bot:bot /app
USER bot
ENV DATABASE_PATH=/app/data/radios.sqlite3 LUA_RULES_PATH=/app/lua/core.lua
CMD ["misters-radio-bot"]
