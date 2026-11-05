# Nimbus sync server. Build from the repository root:
#   docker build -f deploy/sync/Dockerfile -t nimbus-sync .
FROM rust:1-bookworm AS build
WORKDIR /src
COPY . .
# Use the toolchain already in the image (RUST_VERSION is set by it); rust-toolchain.toml's "stable"
# would otherwise make rustup download a second copy on every build.
RUN RUSTUP_TOOLCHAIN="$RUST_VERSION" cargo build --release --locked -p nimbus-sync-server

FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --no-create-home nimbus
COPY --from=build /src/target/release/nimbus-sync-server /usr/local/bin/nimbus-sync-server
USER nimbus
ENV NIMBUS_SYNC_BIND=0.0.0.0:8080
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/nimbus-sync-server"]
