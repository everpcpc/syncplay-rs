# syncplay-server

A Rust implementation of the [Syncplay](https://syncplay.pl) server, wire- and
behavior-compatible with the upstream Python `syncplayServer.py`. Ships as a
single static binary with no Python/Twisted runtime dependency, and reuses the
protocol codec from `syncplay-core`.

## Build & run

```bash
cargo build --release -p syncplay-server
./target/release/syncplay-server --port 8999
```

Run `./target/release/syncplay-server --help` for all options.

## Compatibility

Command-line flags and environment variables (`SYNCPLAY_PASSWORD`,
`SYNCPLAY_SALT`) match upstream `syncplayServer.py`:

| Flag | Notes |
| --- | --- |
| `--port` | Defaults to `8999` |
| `--password` | Plaintext; clients send its MD5 hex digest, as upstream |
| `--salt` | Salt for controlled-room operator password hashes. Auto-generated and logged if omitted — set it explicitly so operator passwords survive restarts |
| `--isolate-rooms` | Hide other rooms from `List` and join/left notices |
| `--disable-ready` / `--disable-chat` | Feature toggles |
| `--motd-file` | `string.Template`-style MOTD (`$version`, `$userIp`, `$username`, `$room`, `$$`) |
| `--rooms-db-file` | SQLite persistent rooms; schema matches upstream so an existing `rooms.db` can be reused directly |
| `--permanent-rooms-file` | Newline-separated room names that are never deleted |
| `--stats-db-file` | SQLite client-version snapshots (hourly) |
| `--tls` | Directory containing `privkey.pem`, `cert.pem` and optional `chain.pem` (Let's Encrypt layout). Certificates hot-reload when `cert.pem` changes |
| `--ipv4-only` / `--ipv6-only` / `--interface-ipv4` / `--interface-ipv6` | Listener binding (defaults to dual-stack) |

Behavioral parity notes:

- Rooms ending in `-temp` (or containing `-temp:`) are not persisted.
- Controlled rooms (`+name:HASH`) use the exact upstream hash
  (`SHA1(SHA256(room + SHA256(salt)) + SHA256(salt) + password)[:12].upper()`).
- All room/watcher state is mutated on a single actor task, preserving the
  ordering semantics of upstream's single-threaded Twisted reactor
  (`ignoringOnTheFly`, forced State broadcasts, watcher position clock).
- Server messages and logs are English-only.

## systemd example

```ini
[Unit]
Description=Syncplay server
After=network.target

[Service]
ExecStart=/usr/local/bin/syncplay-server --port 8999 --salt YOURSALT --rooms-db-file /var/lib/syncplay/rooms.db --tls /etc/letsencrypt/live/example.com
Restart=on-failure
DynamicUser=yes
StateDirectory=syncplay

[Install]
WantedBy=multi-user.target
```

## Logging

Uses `tracing`; set `RUST_LOG=debug` for verbose protocol logging.
