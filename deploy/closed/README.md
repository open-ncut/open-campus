# Closed deployment

This directory contains the executable egress boundary for open-campus. The
Rust API has no route to the internet. The public edge is a trusted listener;
an optional nftables output rule keeps it from egressing, but systemd cannot
express public-in/loopback-only-out. `campus-sync` is the only application unit
allowed to fetch external content.

## Topology

```
users ──TLS──> open-campus-edge (nginx, public port)
                  ├── /            /srv/open-campus/web (Expo dist)
                  └── /xrpc,/blobs,/plc,/health -> 127.0.0.1:3000
                                                     │
                                             open-campus.service
                                             IPAddressDeny=any
                                             IPAddressAllow=localhost
                                                     │
                                     /var/lib/open-campus/{db,blobs}
                                                     │
                                             campus-sync.service
                                             (no egress restriction)
```

The API binds `127.0.0.1`. systemd's cgroup/eBPF address filter
(`IPAddressDeny=any` with `IPAddressAllow=localhost`) blocks every non-loopback
packet for the unit, so a compromised or buggy open-campus process cannot reach
the internet or the campus LAN. The edge must accept public ingress, and
systemd's IP filter applies to both directions, so the edge cannot use
`IPAddressDeny`. It is a trusted listener; when nftables is available,
`nftables-open-campus-edge.nft` drops its non-loopback output. `campus-sync` is
the only application unit intended to fetch external content, and the only one
with unrestricted systemd networking.

## Install

1. Create the service accounts and shared group:

   ```bash
   groupadd --system open-campus
   groupadd --system open-campus-edge
   useradd --system --gid open-campus --home /var/lib/open-campus --shell /usr/sbin/nologin open-campus
   useradd --system --gid open-campus --home /var/lib/open-campus --shell /usr/sbin/nologin campus-sync
   useradd --system --gid open-campus-edge --home /var/lib/open-campus-edge --shell /usr/sbin/nologin open-campus-edge
   ```

2. Build the web export against the public origin, then install binaries:

   `EXPO_PUBLIC_OPEN_CAMPUS_SERVICE` is baked into the JavaScript bundle. It
   must match the public URL and the server's `OPEN_CAMPUS_PUBLIC_URL`, or the
   browser CSP and the API's absolute Blob URLs will disagree.

   ```bash
   export EXPO_PUBLIC_OPEN_CAMPUS_SERVICE=https://campus.example.edu
   export EXPO_PUBLIC_OPEN_CAMPUS_DID=did:web:campus.example.edu
   export EXPO_PUBLIC_PLC_DIRECTORY_URL=https://campus.example.edu/plc
   export OPEN_CAMPUS_PUBLIC_URL=https://campus.example.edu

   cd social-app
   pnpm intl:compile
   pnpm build-web
   cd ..

   install -m 0755 server/target/release/open-campus-server /usr/local/bin/open-campus-server
   install -m 0755 ../campus-sync/target/release/campus-sync /usr/local/bin/campus-sync
   install -d -m 0755 /srv/open-campus/web
   cp -a social-app/dist/. /srv/open-campus/web/
   ```

   Do not ship a bundle built with the default `http://localhost:3000` service
   URL. It would point API, PLC, and Blob requests at the user's machine.

3. Install configuration:

   ```bash
   install -d -m 0750 /etc/open-campus
   install -m 0600 deploy/closed/server.env.example /etc/open-campus/server.env
   # edit OPEN_CAMPUS_PUBLIC_URL, OPEN_CAMPUS_DOMAIN, JWT_SECRET, KEY_SECRET
   install -m 0644 deploy/closed/nginx.conf /etc/open-campus/nginx.conf
   install -m 0644 ../campus-sync/sources.toml /etc/open-campus/sources.toml
   # edit [storage] domain and public_url in sources.toml
   ```

   Both `open-campus.service` and `campus-sync.service` load
   `/etc/open-campus/server.env`, so `OPEN_CAMPUS_JWT_SECRET` and
   `OPEN_CAMPUS_KEY_SECRET` are identical for both. This is required for the
   shadow users' PLC KEK. Do not give the two units different secret files.

   `campus-sync` has no domain environment override: its `[storage] domain` in
   `sources.toml` is what it uses for shadow handles. Set it to the same value
   as `OPEN_CAMPUS_DOMAIN` (for example `campus.example.edu`). The example
   `sources.toml` ships with `campus.local`, so editing it is mandatory before
   the first production sync. Also set `[storage] public_url` to
   `OPEN_CAMPUS_PUBLIC_URL`.

4. Install units:

   ```bash
   install -m 0644 deploy/closed/systemd/*.service /etc/systemd/system/
   systemctl daemon-reload
   systemctl enable --now open-campus.service
   systemctl enable --now open-campus-edge.service
   systemctl enable --now campus-sync.service
   ```

## Data and startup order

Both services share `/var/lib/open-campus`:

- `open-campus.db` (SQLite, WAL) is written by the API and by campus-sync.
- External assets are written only by campus-sync after download/verification.
- The API writes `blobs/<cid>` only for local user uploads. It never downloads
  or backfills media from an external source.

Start order is API, then edge, then sync. `campus-sync.service` has
`After=open-campus.service` and `Requires=open-campus.service` so the database
exists before the first sync. Do not run a second sync process: campus-sync is
the sole external media writer, while the API's user-upload writes still go
through SQLite locking.

## Verification

```bash
cd deploy/closed
./verify.sh
```

This runs `systemd-analyze verify` on every unit and asserts:

- open-campus has `IPAddressDeny=any` and `IPAddressAllow=localhost`
- open-campus binds `127.0.0.1`
- campus-sync has no `IPAddressDeny`/`IPAddressAllow`
- the edge has no bidirectional IP filter (public ingress must work)
- both units load `/etc/open-campus/server.env` and the example defines
  `OPEN_CAMPUS_JWT_SECRET` / `OPEN_CAMPUS_KEY_SECRET`
- nginx proxies only to `127.0.0.1:3000`, including `/.well-known/` for
  DID/handle discovery
- `nft -c -f` for both nftables files when `nft` is installed (otherwise it
  reports a skip; the systemd filter on open-campus is still enforced)

Runtime confirmation after starting the services:

```bash
systemctl show open-campus.service -p IPAddressDeny -p IPAddressAllow
systemd-analyze security open-campus.service
```

From inside the API unit, non-loopback egress fails; from campus-sync it
succeeds. There is no application-level fallback or proxy path.

## nftables fallback

`nftables-open-campus.nft` drops non-loopback egress for the `open-campus` UID;
`nftables-open-campus-edge.nft` does the same for the public edge UID. They are
optional defence-in-depth and must not be used to loosen the systemd filter.
Apply with:

```bash
nft -f deploy/closed/nftables-open-campus.nft
nft -f deploy/closed/nftables-open-campus-edge.nft
```

## Legacy Go shell

`social-app/bskyweb` is not on this deployment path. If it is revived, serve it
behind the same edge and keep its CSP/theme script in sync; it must not be given
direct internet egress.
