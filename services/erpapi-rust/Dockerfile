FROM rust:1-slim-bookworm AS builder
WORKDIR /app

ENV CARGO_TARGET_DIR=/app/target

RUN apt-get update && \
    apt-get install -y --no-install-recommends build-essential pkg-config libssl-dev ca-certificates && \
    rm -rf /var/lib/apt/lists/*

COPY Cargo.toml Cargo.lock build.rs ./
COPY .cargo ./.cargo

# Pre-compile third-party crates before copying application sources.
RUN mkdir -p src && \
    printf 'pub fn stub() {}\n' > src/lib.rs && \
    printf 'fn main() {}\n' > src/main.rs && \
    cargo build --release --locked --bin erpapi-rust && \
    rm -rf src

COPY src ./src
RUN touch src/lib.rs src/main.rs && \
    cargo build --release --locked --bin erpapi-rust && \
    strip /app/target/release/erpapi-rust

FROM debian:bookworm-slim AS runner
WORKDIR /app

RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates libssl3 curl && \
    rm -rf /var/lib/apt/lists/* && \
    groupadd --gid 1000 app && \
    useradd --uid 1000 --gid 1000 --home-dir /app --shell /usr/sbin/nologin app && \
    mkdir -p /app/storage/app /app/storage/logs /app/.secrets && \
    chown -R 1000:1000 /app

COPY --from=builder --chown=1000:1000 /app/target/release/erpapi-rust /app/erpapi-rust

ENV APP_NAME="Ekalliptus ERP API" \
    APP_ENV=production \
    APP_DEBUG=false \
    APP_URL="https://erp-api.ekalliptus.com" \
    DB_CONNECTION=postgres \
    SESSION_DRIVER=memory \
    CACHE_STORE=memory \
    QUEUE_CONNECTION=sync \
    LOG_CHANNEL=stderr \
    LOG_LEVEL=info \
    SERVER_HOST=0.0.0.0 \
    SERVER_PORT=4101 \
    SERVER_MAX_CONNECTIONS=1024

EXPOSE 4101
USER 1000:1000
CMD ["/app/erpapi-rust"]
