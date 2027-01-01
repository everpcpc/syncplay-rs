<div align="center">

<img src="icon.svg" alt="Syncplay Icon" width="128" height="128">

# Syncplay

Watch videos together with synchronized playback, a shared playlist and room chat. Built with a Rust core and [NSH](https://nsh.dev/) TSX.

[![Latest release](https://img.shields.io/github/v/release/everpcpc/syncplay-rs)](https://github.com/everpcpc/syncplay-rs/releases/latest)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/dark.png">
  <img src="docs/screenshots/light.png" alt="Syncplay room with users, shared playlist and chat" width="800">
</picture>

</div>

## Installation

**Moving from 0.x to 1.0?** Quit the old client and install the new desktop app manually from [GitHub Releases](https://github.com/everpcpc/syncplay-rs/releases). You can keep using 0.x. The two versions use the same settings location.

| Platform | Install |
| --- | --- |
| macOS 14+ | Choose `Syncplay-arm64.dmg` for Apple silicon or `Syncplay-x86_64.dmg` for Intel. Copy Syncplay to Applications. |
| Windows x64 | Run `Syncplay-setup.exe` for a per-user installation or extract the complete portable ZIP. Windows may warn about the unsigned executable. |
| Linux x86_64 and ARM64 | Install the matching `.deb` or `.rpm`, or extract the tarball and run `./syncplay` alongside its `nsh` directory. Builds target Ubuntu 24.04 with GTK 4 and WebKitGTK 6. Version 1.0.0 only provides the x86_64 tarball. ARM64 and system packages start with the next release. |

Install a supported player such as [mpv](https://mpv.io/). Select it on first launch, then enter a Syncplay server, username and room. Everyone in the room needs access to the media. Add your local folders under **Settings → Player** to resolve shared playlist entries.

### Updates

The 1.x desktop app checks GitHub Releases on startup when enabled. You can also check from the status bar. Download the update and confirm the restart to replace the full application. For system installs such as Linux `.deb` and `.rpm`, open the release page from the app and install the matching package.

The updater checks the archive size and SHA-256 against `latest.json`. Clients built after 1.0.0 also verify `latest.json.sig` with the embedded public key. The first upgrade from 1.0.0 uses the original checksum-only updater.

Starting with the release after 1.0.0, portable downloads have stable names under `https://github.com/everpcpc/syncplay-rs/releases/latest/download/`. Use `Syncplay-linux-x64.tar.gz`, `Syncplay-linux-arm64.tar.gz` or `Syncplay-windows-x64.zip`. Download `SHA256SUMS` alongside the file to check it with `sha256sum --ignore-missing -c SHA256SUMS`.

## Development

Install stable Rust (1.97+), [NSH 0.10.1](https://nsh.dev/docs/installation/), Make, and [cargo-nextest](https://nexte.st/). See the [CI setup](.github/actions/setup-nsh/action.yml) for native dependencies.

```sh
make run     # Launch the development host
make lint    # Rust formatting, Clippy and NSH checks
make test    # Core, native extension and headless UI tests
make build   # Package the local platform under apps/desktop/.nsh/out
```

### Architecture

- [syncplay-core](crates/core) implements the Syncplay 1.7.x protocol, synchronization, media indexing, configuration and player backends for mpv, VLC, MPlayer and MPC.
- [syncplay-native](apps/desktop/ext/syncplay-native) owns the session, Tokio runtime, CLI, file pickers and the asynchronous bridge to NSH.
- [The desktop app](apps/desktop) renders TSX and manages local input, navigation and updates.
- [syncplay-server](crates/server) is a standalone Rust Syncplay server compatible with upstream `syncplayServer.py`.

## External Launchers

Applications can pass media and player arguments using the standard Syncplay
command-line form. For example, `ani-cli -s` launches this client with a stream
URL and mpv options:

```bash
syncplay "https://example.com/video.m3u8" -- \
  --referrer="https://example.com/" --force-media-title="Episode 1"
```

The saved server, room, username, and player settings are used to connect
automatically. Arguments after `--` are passed to the player without shell
re-parsing, so audio, subtitle, and title options are preserved. These
launch-specific overrides are not saved. Run `syncplay --help` for connection
and player overrides.

The Windows installer adds the application directory to the current user's
`PATH`. Start a new terminal after installation so `ani-cli` can find
`syncplay.exe`. The macOS app uses the same executable path as the official
client: `/Applications/Syncplay.app/Contents/MacOS/syncplay`.

## Server

`syncplay-server` is a drop-in Rust replacement for the upstream Python `syncplayServer.py`, sharing the same CLI flags, wire protocol, controlled-room hashing, and SQLite `rooms.db` schema:

```sh
cargo build --release -p syncplay-server
./target/release/syncplay-server --port 8999 --salt YOURSALT --rooms-db-file rooms.db
```

See [crates/server/README.md](crates/server/README.md) for all options, TLS setup, and a systemd example. Prebuilt Linux x64/ARM64 tarballs are attached to each release.

## Known Limitations

- **CJK input in mpv's chat line (macOS)**: mpv implements IME text input (`input-ime`) only on Windows and Wayland, so the chat line opened with Enter inside mpv cannot use system input methods on macOS. Use the app's built-in chat box instead.

## License

Apache-2.0

## Acknowledgments

- Original Syncplay project: https://syncplay.pl/
- [NSH](https://nsh.dev/)
- [mpv](https://mpv.io/)
- [Lucide icons](https://lucide.dev/) · [License](apps/desktop/assets/lucide/LICENSE)
