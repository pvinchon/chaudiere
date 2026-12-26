FROM debian:trixie-slim AS base
RUN --mount=type=cache,target=/var/lib/apt/lists --mount=type=cache,target=/var/cache/apt \
    apt-get update && apt-get install -y --no-install-recommends \
    build-essential ca-certificates curl git libssl-dev pkg-config procps unzip xz-utils
COPY --from=jdxcode/mise:2026.12.11 /usr/local/bin/mise /usr/local/bin/mise

FROM base AS claude
WORKDIR /app
COPY mise.toml .
RUN mise trust --quiet && mise install-into "claude@$(mise config get tools.claude)" /opt/claude

FROM base AS build
ENV MISE_TRUSTED_CONFIG_PATHS=/app
WORKDIR /app
COPY mise.toml .
RUN mise install rust && mise install cargo:topcoat-cli
COPY . .
RUN --mount=type=cache,target=/app/target,sharing=locked --mount=type=cache,target=/root/.cargo/registry \
    find apps platform -type f -exec touch {} + && mise exec rust cargo:topcoat-cli -- sh -c 'topcoat asset bundle --release --package service --out /out/assets \
    && cargo build --release --locked --package database --package service \
    && cp target/release/service target/release/database /out/'

FROM base
RUN useradd --create-home chaudiere && install -d -o chaudiere /data
COPY --from=claude /opt/claude /opt/claude
COPY --from=build /out /opt/chaudiere
COPY prompts /opt/chaudiere/prompts
COPY platform/database/toasty /app/platform/database/toasty
ENV PATH=/opt/chaudiere:/opt/claude:/usr/local/bin:/usr/bin:/bin \
    HOST=0.0.0.0 \
    DATA_DIR=/data/work \
    MISE_DATA_DIR=/data/mise \
    PROMPTS_DIR=/opt/chaudiere/prompts
USER chaudiere
WORKDIR /data
VOLUME /data
EXPOSE 3000
CMD ["sh", "-c", "database migration apply && exec service"]
