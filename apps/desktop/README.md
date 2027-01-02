# Syncplay desktop

Use the root Makefile for development, linting, tests and local builds. NSH generates the host and TypeScript configuration under `.nsh/`. The native extension has its own Cargo workspace and lockfile.

- `App.tsx` mounts the window. `src/session.ts` reads the initial snapshot, waits for updates and dispatches commands.
- `ext/syncplay-native/src/lib.rs` creates the runtime and attaches the event sink. Keep `actions.rs`, `feed.rs` and the TypeScript types in sync when changing this boundary.
- `SYNCPLAY_EPHEMERAL=1` starts with defaults, ignores CLI arguments, disables automatic update checks and skips configuration writes. The packaged `--no-store` option still reads saved settings.

For an integration test, start a Syncplay server on loopback port 18998 (either upstream `syncplayServer.py` or `cargo run -p syncplay-server -- --port 18998` from the repository root) and put mpv on PATH. From this directory run

```sh
SYNCPLAY_EPHEMERAL=1 nsh test App.tsx < tests/session.js
# Exercise the macOS host as well
SYNCPLAY_EPHEMERAL=1 nsh test --target macos --headless App.tsx < tests/session.js
```

The test joins a room, changes room, toggles readiness, sends a message, waits for it in the chat and disconnects.
