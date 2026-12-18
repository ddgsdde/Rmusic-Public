FROM rust:bookworm AS dsp
WORKDIR /build
RUN apt-get update && apt-get install -y --no-install-recommends python3 && rustup target add wasm32-unknown-unknown
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY scripts/build_audio_wasm.py ./scripts/
RUN mkdir -p apps/web/src/audio && CARGO_BUILD_JOBS=2 python3 scripts/build_audio_wasm.py

FROM node:24-bookworm-slim AS web
WORKDIR /build
COPY packages/sdk ./packages/sdk
COPY apps/web ./apps/web
COPY --from=dsp /build/apps/web/src/audio/ ./apps/web/src/audio/
WORKDIR /build/apps/web
RUN npm ci --no-audit --no-fund && npm run build

FROM rust:bookworm AS core
ARG TARGETARCH
RUN apt-get update && apt-get install -y --no-install-recommends cmake pkg-config && rm -rf /var/lib/apt/lists/*
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY integrations/home_assistant ./integrations/home_assistant
COPY proto ./proto
COPY scripts/backup.py ./scripts/backup.py
RUN --mount=type=cache,id=rmusic-core-registry,target=/usr/local/cargo/registry \
    --mount=type=cache,id=rmusic-core-git,target=/usr/local/cargo/git \
    --mount=type=cache,id=rmusic-core-target-${TARGETARCH},target=/build/target \
    CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2 CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
    cargo build --locked --release -p rmusic-core && install -D target/release/rmusic-core /artifact/rmusic-core

FROM python:3.13-slim-bookworm
ARG TARGETARCH
ARG RMUSIC_SOURCE_REVISION=development
ARG RMUSIC_SOURCE_SHA256=unknown
LABEL org.opencontainers.image.source="https://github.com/ddgsdde/Rmusic-Public" \
      org.opencontainers.image.revision=$RMUSIC_SOURCE_REVISION \
      io.rmusic.source.sha256=$RMUSIC_SOURCE_SHA256
RUN apt-get update && apt-get install -y --no-install-recommends ffmpeg ca-certificates libsqlite3-0 && rm -rf /var/lib/apt/lists/* && useradd --uid 10001 --create-home rmusic
COPY scripts/install_fpcalc.py /app/tools/install_fpcalc.py
RUN python3 /app/tools/install_fpcalc.py
WORKDIR /app
COPY plugins/qqmusic/requirements.txt /tmp/qq.txt
COPY plugins/applemusic/requirements.txt /tmp/apple.txt
COPY deploy/nas/constraints.txt /tmp/constraints.txt
RUN pip install --no-cache-dir --prefer-binary -c /tmp/constraints.txt -r /tmp/qq.txt -r /tmp/apple.txt && mkdir -p /data /music /cache /backups && chown rmusic:rmusic /data /music /cache /backups
COPY --from=core /artifact/rmusic-core /usr/local/bin/rmusic-core
COPY --from=web /build/apps/web/dist /app/web
COPY plugins/qqmusic /app/plugins/qqmusic
COPY plugins/applemusic /app/plugins/applemusic
COPY plugins/netease-metadata /app/plugins/netease-metadata
COPY plugins/opensubsonic/ /app/plugins/opensubsonic/
COPY scripts/backup.py /app/tools/backup.py
COPY scripts/install_lego.py /app/tools/install_lego.py
RUN python3 /app/tools/install_lego.py --arch "$TARGETARCH" --destination /app/tools
COPY LICENSE /app/LICENSE
ENV RMUSIC_LEGO=/app/tools/lego
ENV RMUSIC_DATA_DIR=/data RMUSIC_CACHE_DIR=/cache RMUSIC_WEB_DIR=/app/web RMUSIC_PLUGIN_DIR=/data/plugins RMUSIC_BUILTIN_PLUGIN_DIR=/app/plugins RMUSIC_PYTHON=python3 RMUSIC_BIND=0.0.0.0 RMUSIC_PORT=7800
USER rmusic
EXPOSE 7800
HEALTHCHECK --interval=30s --timeout=5s --start-period=15s CMD python3 -c "import os,urllib.request; urllib.request.urlopen('http://127.0.0.1:'+os.getenv('RMUSIC_PORT','7800')+os.getenv('RMUSIC_BASE_PATH','')+'/api/v1/status',timeout=3)"
ENTRYPOINT ["rmusic-core"]
