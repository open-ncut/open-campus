ARG BASE_IMAGE=docker.io/library/debian:bookworm-slim

FROM ${BASE_IMAGE} AS server-base
RUN DEBIAN_FRONTEND=noninteractive apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends curl ffmpeg \
    && rm -rf /var/lib/apt/lists/* \
    && install -d -o 10001 -g 10001 -m 0770 /var/lib/open-campus
ARG TRUSTED_PROXIES="127.0.0.1/32,::1/128,10.89.0.0/24"
ENV OPEN_CAMPUS_DATA_DIR=/var/lib/open-campus \
    OPEN_CAMPUS_PORT=3000 \
    OPEN_CAMPUS_TRUSTED_PROXIES="${TRUSTED_PROXIES}"
WORKDIR /var/lib/open-campus
USER 10001:10001
EXPOSE 3000
CMD ["open-campus-server"]

FROM server-base AS prebuilt-server
COPY open-campus-server /usr/local/bin/open-campus-server

FROM ${BASE_IMAGE} AS sync-base
RUN DEBIAN_FRONTEND=noninteractive apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && install -d -o 10001 -g 10001 -m 0770 /var/lib/open-campus
WORKDIR /var/lib/open-campus
USER 10001:10001
ENTRYPOINT ["campus-sync"]
CMD ["daemon", "--config", "/etc/open-campus/sources.toml", "--db", "/var/lib/open-campus/open-campus.db", "--blob-dir", "/var/lib/open-campus/blobs"]

FROM sync-base AS prebuilt-sync
COPY campus-sync /usr/local/bin/campus-sync
COPY crates/campus-sync/sources.example.toml /usr/share/doc/campus-sync/

FROM ${BASE_IMAGE} AS edge-base
RUN DEBIAN_FRONTEND=noninteractive apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends nginx ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && install -d -o 10001 -g 10001 -m 0750 /run/open-campus /var/lib/open-campus-edge
COPY deploy/closed/nginx.conf /etc/nginx/open-campus.conf
COPY deploy/podman/relay.conf /etc/nginx/open-campus-relay.conf
COPY deploy/podman/resend.conf /etc/nginx/open-campus-resend.conf
COPY deploy/podman/patch-nginx.sh /usr/local/libexec/open-campus-patch-nginx.sh
RUN /usr/local/libexec/open-campus-patch-nginx.sh /etc/nginx/open-campus.conf \
    && rm -f /usr/local/libexec/open-campus-patch-nginx.sh
USER 10001:10001
EXPOSE 8080
CMD ["nginx", "-c", "/etc/nginx/open-campus.conf", "-g", "daemon off;"]

FROM edge-base AS prebuilt-edge
COPY dist/ /srv/open-campus/web/

FROM docker.io/library/rust:1.98-slim-bookworm AS build-server
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY server/Cargo.toml ./server/Cargo.toml
COPY crates/campus-core/Cargo.toml ./crates/campus-core/Cargo.toml
COPY crates/campus-sync/Cargo.toml ./crates/campus-sync/Cargo.toml
COPY crates/dlxy-reader/Cargo.toml ./crates/dlxy-reader/Cargo.toml
COPY crates/xym-reader/Cargo.toml ./crates/xym-reader/Cargo.toml
RUN mkdir -p server/src crates/campus-core/src crates/campus-sync/src crates/dlxy-reader/src crates/xym-reader/src \
    && touch server/src/main.rs crates/campus-core/src/lib.rs \
             crates/campus-sync/src/main.rs crates/campus-sync/src/lib.rs \
             crates/dlxy-reader/src/lib.rs crates/xym-reader/src/lib.rs \
    && cargo fetch --locked
COPY server/src ./server/src
COPY server/templates ./server/templates
COPY crates ./crates
RUN cargo build --release --locked --offline --bin open-campus-server --bin campus-sync

FROM docker.io/library/node:24.22.1-bookworm-slim AS build-web
WORKDIR /src/social-app
ENV CI=true EXPO_NO_TELEMETRY=1 NODE_OPTIONS=--max-old-space-size=4096
ARG PNPM_VERSION=12.16.1
RUN pnpm_version="${PNPM_VERSION}" \
    && npm install --global --allow-scripts=pnpm "pnpm@$pnpm_version" \
        "@pnpm/exe.linux-$(node -p 'process.arch')@$pnpm_version"
COPY social-app ./
COPY deploy/closed/nginx.conf /src/deploy/closed/nginx.conf
COPY scripts/web-env.sh scripts/build-web.sh scripts/check-closed-web.sh scripts/check-brand-links.sh /src/scripts/
RUN pnpm install --frozen-lockfile && pnpm intl:compile
ARG OPEN_CAMPUS_PUBLIC_URL=http://localhost:8080
ARG OPEN_CAMPUS_DOMAIN=campus.local
ARG EXPO_PUBLIC_OPEN_CAMPUS_SUPPORT_EMAIL=
RUN /src/scripts/build-web.sh --tree-shake --source-maps

FROM docker.io/library/golang:1.26-alpine AS build-relay
WORKDIR /src
COPY push-relay/go.mod push-relay/*.go ./
RUN CGO_ENABLED=0 go build -trimpath -o /out/open-campus-push-relay .

FROM server-base AS server
COPY --from=build-server /src/target/release/open-campus-server /usr/local/bin/open-campus-server

FROM ${BASE_IMAGE} AS push-relay
RUN DEBIAN_FRONTEND=noninteractive apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build-relay /out/open-campus-push-relay /usr/local/bin/
USER 10001:10001
ENTRYPOINT ["open-campus-push-relay"]

FROM sync-base AS sync
COPY --from=build-server /src/target/release/campus-sync /usr/local/bin/campus-sync
COPY crates/campus-sync/sources.example.toml /usr/share/doc/campus-sync/

FROM edge-base AS edge
COPY --from=build-web /src/social-app/dist/ /srv/open-campus/web/
