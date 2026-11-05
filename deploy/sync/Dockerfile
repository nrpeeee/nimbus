# Nimbus sync server. Build from the repository root:
#   docker build -f deploy/sync/Dockerfile -t nimbus-sync .
FROM rust:1-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p nimbus-sync-server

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
