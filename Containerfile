FROM docker.io/library/rust:1.98-slim-bookworm AS build-server
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY server/Cargo.toml ./server/Cargo.toml
COPY crates/campus-sync/Cargo.toml ./crates/campus-sync/Cargo.toml
COPY crates/dlxy-reader/Cargo.toml ./crates/dlxy-reader/Cargo.toml
COPY crates/xym-reader/Cargo.toml ./crates/xym-reader/Cargo.toml
RUN mkdir -p server/src crates/campus-sync/src crates/dlxy-reader/src crates/xym-reader/src \
    && touch server/src/main.rs crates/campus-sync/src/main.rs crates/campus-sync/src/lib.rs \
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
COPY scripts/web-env.sh scripts/check-closed-web.sh /src/scripts/
RUN pnpm install --frozen-lockfile && pnpm intl:compile
ARG OPEN_CAMPUS_PUBLIC_URL=http://localhost:8080
ARG OPEN_CAMPUS_DOMAIN=campus.local
ARG EXPO_PUBLIC_OPEN_CAMPUS_SUPPORT_EMAIL=
RUN EXPO_PUBLIC_OPEN_CAMPUS_SERVICE="$OPEN_CAMPUS_PUBLIC_URL" \
    /src/scripts/web-env.sh pnpm build-web \
    && /src/scripts/check-closed-web.sh --dist

FROM docker.io/library/golang:1.26-alpine AS build-relay
WORKDIR /src
COPY push-relay/go.mod push-relay/*.go ./
RUN CGO_ENABLED=0 go build -trimpath -o /out/open-campus-push-relay .

FROM docker.io/library/debian:bookworm-slim AS server
RUN apt-get update \
    && apt-get install -y --no-install-recommends curl ffmpeg \
    && rm -rf /var/lib/apt/lists/* \
    && install -d -o 10001 -g 10001 -m 0770 /var/lib/open-campus
COPY --from=build-server /src/target/release/open-campus-server /usr/local/bin/
ENV OPEN_CAMPUS_DATA_DIR=/var/lib/open-campus OPEN_CAMPUS_PORT=3000 OPEN_CAMPUS_TRUSTED_PROXIES="127.0.0.1/32,::1/128,10.89.0.0/24"
WORKDIR /var/lib/open-campus
USER 10001:10001
EXPOSE 3000
CMD ["open-campus-server"]

FROM docker.io/library/debian:bookworm-slim AS push-relay
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build-relay /out/open-campus-push-relay /usr/local/bin/
USER 10001:10001
ENTRYPOINT ["open-campus-push-relay"]

FROM docker.io/library/debian:bookworm-slim AS sync
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && install -d -o 10001 -g 10001 -m 0770 /var/lib/open-campus
COPY --from=build-server /src/target/release/campus-sync /usr/local/bin/
COPY crates/campus-sync/sources.example.toml /usr/share/doc/campus-sync/
WORKDIR /var/lib/open-campus
USER 10001:10001
ENTRYPOINT ["campus-sync"]
CMD ["daemon", "--config", "/etc/open-campus/sources.toml", "--db", "/var/lib/open-campus/open-campus.db", "--blob-dir", "/var/lib/open-campus/blobs"]

FROM docker.io/library/debian:bookworm-slim AS edge
RUN apt-get update \
    && apt-get install -y --no-install-recommends nginx ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && install -d -o 10001 -g 10001 -m 0750 /run/open-campus /var/lib/open-campus-edge
COPY deploy/closed/nginx.conf /etc/nginx/open-campus.conf
COPY deploy/podman/relay.conf /etc/nginx/open-campus-relay.conf
COPY deploy/podman/resend.conf /etc/nginx/open-campus-resend.conf
RUN sed -i -e 's/listen 80;/listen 8080;/' \
    -e 's|proxy_pass http://127.0.0.1:3000;|proxy_pass http://open-campus-api:3000;|' \
    -e '/^http {/a\  include /etc/nginx/open-campus-relay.conf;' \
    -e '/^http {/a\  include /etc/nginx/open-campus-resend.conf;' /etc/nginx/open-campus.conf
COPY --from=build-web /src/social-app/dist/ /srv/open-campus/web/
USER 10001:10001
EXPOSE 8080
CMD ["nginx", "-c", "/etc/nginx/open-campus.conf", "-g", "daemon off;"]
