# syntax=docker/dockerfile:1

# ---------------------------------------------------------------------------
# modo-server — Multi-Stage-Build zu einem statischen musl-Binary in einem
# minimalen distroless-Image. Es wird gezielt NUR das Server-Paket gebaut
# (`-p modo-server`), damit die Client-Crates (SDL3) nicht mitkompiliert werden.
# ---------------------------------------------------------------------------

FROM rust:1.94-alpine AS chef
RUN apk add --no-cache musl-dev && cargo install cargo-chef --locked
WORKDIR /app

# --- Rezept der Abhängigkeiten erzeugen (für Layer-Caching) ---
FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

# --- Abhängigkeiten cachen + Server bauen ---
FROM chef AS builder
COPY --from=planner /app/recipe.json recipe.json
# Nur die Abhängigkeiten von modo-server vorbauen (kein SDL3).
RUN cargo chef cook --release -p modo-server --recipe-path recipe.json
COPY . .
RUN cargo build --release -p modo-server

# --- Schlankes Runtime-Image (statisches Binary, kein libc nötig) ---
FROM gcr.io/distroless/static-debian12 AS runtime
COPY --from=builder /app/target/release/modo-server /modo-server

# Standard: an alle Interfaces binden (im Container), Daten unter /data.
ENV MODO_BIND=0.0.0.0:8080 \
    MODO_DATA_DIR=/data \
    MODO_LOG=info
EXPOSE 8080
VOLUME ["/data"]

# Hinweis: distroless hat keine Shell. Ein `modo-server healthcheck`-Subcommand
# für den HEALTHCHECK wird in M7 ergänzt; bis dahin prüft docker-compose extern.
ENTRYPOINT ["/modo-server"]
