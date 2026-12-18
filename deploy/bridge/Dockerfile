FROM rust:bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends libasound2-dev pkg-config cmake
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY proto ./proto
RUN CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2 CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 cargo build --locked --release -p rmusic-bridge --features adaptive-sync

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends libasound2 ffmpeg ca-certificates && rm -rf /var/lib/apt/lists/* && useradd --uid 10001 --create-home rmusic
COPY --from=build /build/target/release/rmusic-bridge /usr/local/bin/rmusic-bridge
COPY LICENSE /usr/share/doc/rmusic-bridge/copyright
USER rmusic
ENV RMUSIC_BRIDGE_DATA_DIR=/home/rmusic
ENTRYPOINT ["rmusic-bridge"]
