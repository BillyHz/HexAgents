# syntax=docker/dockerfile:1

# -----------------------------------------------------------------------------
# Stage 1: Builder
# Compiles the headless `hexagents` CLI binary in release mode.
# `build-essential` and `pkg-config` are required to compile the bundled SQLite
# library from `rusqlite`.
# -----------------------------------------------------------------------------
FROM rust:1-slim-bookworm AS builder

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        build-essential \
        pkg-config \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /build

# Copy workspace manifest and crate sources
COPY Cargo.toml ./
COPY crates ./crates

# Build the `hexagents` binary from the `hexagents-cli` package
RUN cargo build --release -p hexagents-cli \
    && strip /build/target/release/hexagents

# -----------------------------------------------------------------------------
# Stage 2: Runtime
# Minimal Debian Bookworm slim image running as a dedicated non-root user.
# Only `ca-certificates` and `git` (for Git worktree management) are installed.
# -----------------------------------------------------------------------------
FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates \
        git \
    && rm -rf /var/lib/apt/lists/*

# Create a dedicated non-root user and persistent state directory
RUN groupadd --gid 10001 hexagents \
    && useradd \
        --uid 10001 \
        --gid 10001 \
        --home-dir /var/lib/hexagents \
        --shell /usr/sbin/nologin \
        --no-create-home \
        hexagents \
    && mkdir -p /var/lib/hexagents \
    && chown -R hexagents:hexagents /var/lib/hexagents

# Install the compiled binary with non-root ownership
COPY --from=builder --chown=hexagents:hexagents /build/target/release/hexagents /usr/local/bin/hexagents

ENV HEXAGENTS_DB_PATH=/var/lib/hexagents/hexagents.db \
    RUST_LOG=info

WORKDIR /var/lib/hexagents
USER hexagents

# Verify runtime and SQLite WAL storage health
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
    CMD ["/usr/local/bin/hexagents", "doctor", "--json"]

ENTRYPOINT ["/usr/local/bin/hexagents"]
CMD ["doctor", "--json"]
