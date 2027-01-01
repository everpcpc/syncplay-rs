//! Serialized, coalescing executor for remote playback corrections.
//!
//! Upstream Syncplay (`syncplay/protocols.py:SyncClientProtocol.handleState`)
//! replies to every inbound `State` with exactly one `State`, in order, after
//! updating its view of the global playstate. Blocking the network receive loop
//! on player IPC breaks that contract: a delayed reply carries a stale
//! `paused`/`position` that the server applies after newer updates, which can
//! flip room pause state back and forth and amplify traffic across the room.
//!
//! The receive loop therefore registers each correction synchronously in
//! `LocalPlaybackState` (so the immediate `State` reply already reflects the new
//! global state) and hands the actual player IPC commands to this worker. Work
//! is executed serially and coalesced to the latest target per axis, so a slow
//! player converges to the newest server state instead of replaying a backlog
//! of stale pause/seek commands.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;
use tokio::sync::Notify;

use crate::app_state::AppState;
use crate::client::local_state::LocalPlaybackState;
use crate::player::backend::PlayerBackend;

/// Run `operation` against `LocalPlaybackState` only while `player` is still
/// the installed backend, so a stale snapshot cannot cross a player swap.
pub(crate) fn with_current_player_local_state<R>(
    state: &Arc<AppState>,
    player: &Arc<dyn PlayerBackend>,
    operation: impl FnOnce(&mut LocalPlaybackState) -> R,
) -> Option<R> {
    let player_slot = state.player.lock();
    if !player_slot
        .as_ref()
        .is_some_and(|current| Arc::ptr_eq(current, player))
    {
        return None;
    }
    let mut local_state = state.local_playback_state.lock();
    Some(operation(&mut local_state))
}

fn is_current_player(state: &Arc<AppState>, player: &Arc<dyn PlayerBackend>) -> bool {
    state
        .player
        .lock()
        .as_ref()
        .is_some_and(|current| Arc::ptr_eq(current, player))
}

struct PositionWork {
    player: Arc<dyn PlayerBackend>,
    position: f64,
    token: u64,
    context: &'static str,
}

struct PauseWork {
    player: Arc<dyn PlayerBackend>,
    paused: bool,
    token: u64,
    context: &'static str,
}

struct SpeedWork {
    player: Arc<dyn PlayerBackend>,
    speed: f64,
}

#[derive(Default)]
struct PendingWork {
    position: Option<PositionWork>,
    paused: Option<PauseWork>,
    speed: Option<SpeedWork>,
    poll: Option<Arc<dyn PlayerBackend>>,
}

impl PendingWork {
    fn is_empty(&self) -> bool {
        self.position.is_none()
            && self.paused.is_none()
            && self.speed.is_none()
            && self.poll.is_none()
    }
}

struct QueueInner {
    pending: Mutex<PendingWork>,
    notify: Notify,
    started: AtomicBool,
    #[cfg(test)]
    busy: AtomicBool,
}

pub struct PlayerSyncQueue {
    inner: Arc<QueueInner>,
}

impl Default for PlayerSyncQueue {
    fn default() -> Self {
        Self {
            inner: Arc::new(QueueInner {
                pending: Mutex::new(PendingWork::default()),
                notify: Notify::new(),
                started: AtomicBool::new(false),
                #[cfg(test)]
                busy: AtomicBool::new(false),
            }),
        }
    }
}

impl PlayerSyncQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Drop all queued corrections without touching in-flight commands. Their
    /// completion tokens are already invalidated by the caller.
    pub fn clear(&self) {
        *self.inner.pending.lock() = PendingWork::default();
    }

    pub fn enqueue_position(
        &self,
        state: &Arc<AppState>,
        player: Arc<dyn PlayerBackend>,
        position: f64,
        token: u64,
        context: &'static str,
    ) {
        self.inner.pending.lock().position = Some(PositionWork {
            player,
            position,
            token,
            context,
        });
        self.wake(state);
    }

    pub fn enqueue_paused(
        &self,
        state: &Arc<AppState>,
        player: Arc<dyn PlayerBackend>,
        paused: bool,
        token: u64,
        context: &'static str,
    ) {
        self.inner.pending.lock().paused = Some(PauseWork {
            player,
            paused,
            token,
            context,
        });
        self.wake(state);
    }

    pub fn enqueue_speed(&self, state: &Arc<AppState>, player: Arc<dyn PlayerBackend>, speed: f64) {
        self.inner.pending.lock().speed = Some(SpeedWork { player, speed });
        self.wake(state);
    }

    pub fn enqueue_poll(&self, state: &Arc<AppState>, player: Arc<dyn PlayerBackend>) {
        self.inner.pending.lock().poll = Some(player);
        self.wake(state);
    }

    fn wake(&self, state: &Arc<AppState>) {
        self.ensure_started(state);
        self.inner.notify.notify_one();
    }

    fn ensure_started(&self, state: &Arc<AppState>) {
        if self
            .inner
            .started
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let inner = self.inner.clone();
        let state = state.clone();
        crate::runtime::spawn(async move {
            run_worker(state, inner).await;
        });
    }

    #[cfg(test)]
    pub(crate) async fn flush(&self) {
        loop {
            let empty = self.inner.pending.lock().is_empty();
            if empty && !self.inner.busy.load(Ordering::Acquire) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }
}

async fn run_worker(state: Arc<AppState>, inner: Arc<QueueInner>) {
    loop {
        let work = {
            let mut pending = inner.pending.lock();
            if pending.is_empty() {
                None
            } else {
                Some(std::mem::take(&mut *pending))
            }
        };
        let Some(work) = work else {
            #[cfg(test)]
            inner.busy.store(false, Ordering::Release);
            inner.notify.notified().await;
            continue;
        };
        #[cfg(test)]
        inner.busy.store(true, Ordering::Release);

        if let Some(cmd) = work.position {
            execute_position(&state, cmd).await;
        }
        if let Some(cmd) = work.paused {
            execute_paused(&state, cmd).await;
        }
        if let Some(cmd) = work.speed {
            if is_current_player(&state, &cmd.player) {
                if let Err(error) = cmd.player.set_speed(cmd.speed).await {
                    tracing::warn!("Failed to set speed: {}", error);
                }
            }
        }
        if let Some(player) = work.poll {
            execute_poll(&state, &player).await;
        }
    }
}

async fn execute_position(state: &Arc<AppState>, cmd: PositionWork) {
    if !is_current_player(state, &cmd.player) {
        return;
    }
    if let Err(error) = cmd.player.set_position(cmd.position).await {
        with_current_player_local_state(state, &cmd.player, |local_state| {
            local_state.cancel_remote_position(cmd.token);
        });
        tracing::warn!("Failed to set position ({}): {}", cmd.context, error);
        return;
    }
    let global = state.effective_global_state();
    with_current_player_local_state(state, &cmd.player, |local_state| {
        let snapshot = cmd.player.get_state();
        local_state.complete_remote_position(cmd.token);
        if let (Some(position), Some(paused)) = (snapshot.position, snapshot.paused) {
            local_state.update_from_player(
                position,
                paused,
                snapshot.observed_position,
                snapshot.observed_paused,
                snapshot.position_observation_generation,
                snapshot.paused_observation_generation,
                global.position,
                global.paused,
            );
        }
    });
}

async fn execute_paused(state: &Arc<AppState>, cmd: PauseWork) {
    if !is_current_player(state, &cmd.player) {
        return;
    }
    if let Err(error) = cmd.player.set_paused(cmd.paused).await {
        with_current_player_local_state(state, &cmd.player, |local_state| {
            local_state.cancel_remote_pause(cmd.token);
        });
        tracing::warn!("Failed to set paused ({}): {}", cmd.context, error);
        return;
    }
    let global = state.effective_global_state();
    with_current_player_local_state(state, &cmd.player, |local_state| {
        let snapshot = cmd.player.get_state();
        local_state.complete_remote_pause(cmd.token);
        if let (Some(position), Some(paused)) = (snapshot.position, snapshot.paused) {
            local_state.update_from_player(
                position,
                paused,
                snapshot.observed_position,
                snapshot.observed_paused,
                snapshot.position_observation_generation,
                snapshot.paused_observation_generation,
                global.position,
                global.paused,
            );
        }
    });
}

async fn execute_poll(state: &Arc<AppState>, player: &Arc<dyn PlayerBackend>) {
    if !is_current_player(state, player) {
        return;
    }
    if let Err(error) = player.poll_state().await {
        tracing::warn!("Failed to refresh player state after update: {}", error);
        return;
    }
    let refreshed_state = player.get_state();
    let global = state.effective_global_state();
    with_current_player_local_state(state, player, |local_state| {
        if let (Some(position), Some(paused)) = (refreshed_state.position, refreshed_state.paused) {
            local_state.update_from_player(
                position,
                paused,
                refreshed_state.observed_position,
                refreshed_state.observed_paused,
                refreshed_state.position_observation_generation,
                refreshed_state.paused_observation_generation,
                global.position,
                global.paused,
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::backend::PlayerKind;
    use crate::player::properties::PlayerState;
    use std::time::Duration;

    struct GatedPlayer {
        state: Mutex<PlayerState>,
        applied: Mutex<Vec<bool>>,
        entered: Notify,
        release: Notify,
        gate_next: AtomicBool,
    }

    impl GatedPlayer {
        fn new() -> Arc<Self> {
            let mut state = PlayerState {
                filename: Some("movie.mkv".to_string()),
                ..Default::default()
            };
            state.observe_position(Some(10.0));
            state.observe_paused(Some(false));
            Arc::new(Self {
                state: Mutex::new(state),
                applied: Mutex::new(Vec::new()),
                entered: Notify::new(),
                release: Notify::new(),
                gate_next: AtomicBool::new(false),
            })
        }
    }

    #[async_trait::async_trait]
    impl PlayerBackend for GatedPlayer {
        fn kind(&self) -> PlayerKind {
            PlayerKind::Mpv
        }
        fn name(&self) -> &'static str {
            "GatedPlayer"
        }
        fn get_state(&self) -> PlayerState {
            self.state.lock().clone()
        }
        async fn poll_state(&self) -> anyhow::Result<()> {
            Ok(())
        }
        async fn set_position(&self, position: f64) -> anyhow::Result<()> {
            self.state.lock().position = Some(position);
            Ok(())
        }
        async fn set_paused(&self, paused: bool) -> anyhow::Result<()> {
            if self.gate_next.swap(false, Ordering::SeqCst) {
                self.entered.notify_one();
                self.release.notified().await;
            }
            self.applied.lock().push(paused);
            self.state.lock().paused = Some(paused);
            Ok(())
        }
        async fn set_speed(&self, _speed: f64) -> anyhow::Result<()> {
            Ok(())
        }
        async fn load_file(&self, _path: &str) -> anyhow::Result<()> {
            Ok(())
        }
        fn show_osd(&self, _text: &str, _duration_ms: Option<u64>) -> anyhow::Result<()> {
            Ok(())
        }
    }

    fn state_with_player(player: Arc<GatedPlayer>) -> (Arc<AppState>, Arc<dyn PlayerBackend>) {
        let state = AppState::new();
        let backend: Arc<dyn PlayerBackend> = player;
        *state.player.lock() = Some(backend.clone());
        (state, backend)
    }

    #[tokio::test]
    async fn queued_pause_commands_coalesce_to_the_latest_target() {
        let player = GatedPlayer::new();
        let (state, backend) = state_with_player(player.clone());

        // Occupy the worker with a gated command so later ones queue up.
        player.gate_next.store(true, Ordering::SeqCst);
        let first = state
            .local_playback_state
            .lock()
            .begin_remote_pause(true, 0);
        state
            .player_sync
            .enqueue_paused(&state, backend.clone(), true, first, "test");
        tokio::time::timeout(Duration::from_secs(1), player.entered.notified())
            .await
            .unwrap();

        // While the worker is busy, two newer targets arrive; only the last
        // should be sent to the player once the gate opens.
        let second = state
            .local_playback_state
            .lock()
            .begin_remote_pause(false, 0);
        state
            .player_sync
            .enqueue_paused(&state, backend.clone(), false, second, "test");
        let third = state
            .local_playback_state
            .lock()
            .begin_remote_pause(true, 0);
        state
            .player_sync
            .enqueue_paused(&state, backend.clone(), true, third, "test");

        player.release.notify_one();
        state.player_sync.flush().await;

        assert_eq!(*player.applied.lock(), vec![true, true]);
    }

    #[tokio::test]
    async fn stale_inflight_completion_does_not_clear_a_newer_correction() {
        let player = GatedPlayer::new();
        let (state, backend) = state_with_player(player.clone());

        player.gate_next.store(true, Ordering::SeqCst);
        let first = state
            .local_playback_state
            .lock()
            .begin_remote_pause(true, 0);
        state
            .player_sync
            .enqueue_paused(&state, backend.clone(), true, first, "test");
        tokio::time::timeout(Duration::from_secs(1), player.entered.notified())
            .await
            .unwrap();

        // A newer global state supersedes the in-flight correction.
        let second = state
            .local_playback_state
            .lock()
            .begin_remote_pause(false, 0);
        state
            .player_sync
            .enqueue_paused(&state, backend.clone(), false, second, "test");

        // Let only the first command finish by gating the second as well.
        player.gate_next.store(true, Ordering::SeqCst);
        player.release.notify_one();
        tokio::time::timeout(Duration::from_secs(1), player.entered.notified())
            .await
            .unwrap();

        // The first command completed, but the newer correction stays pending,
        // so the reported protocol state still matches the newest global state.
        assert_eq!(
            state
                .local_playback_state
                .lock()
                .protocol_state(10.0, false),
            Some((10.0, false))
        );

        player.release.notify_one();
        state.player_sync.flush().await;
        assert_eq!(*player.applied.lock(), vec![true, false]);
    }

    #[tokio::test]
    async fn commands_for_a_replaced_player_are_skipped() {
        let old_player = GatedPlayer::new();
        let (state, old_backend) = state_with_player(old_player.clone());

        old_player.gate_next.store(true, Ordering::SeqCst);
        let first = state
            .local_playback_state
            .lock()
            .begin_remote_pause(true, 0);
        state
            .player_sync
            .enqueue_paused(&state, old_backend.clone(), true, first, "test");
        tokio::time::timeout(Duration::from_secs(1), old_player.entered.notified())
            .await
            .unwrap();

        // Queue another command, then swap in a new player before it runs.
        state
            .player_sync
            .enqueue_paused(&state, old_backend.clone(), false, first, "test");
        let new_player = GatedPlayer::new();
        *state.player.lock() = Some(new_player.clone() as Arc<dyn PlayerBackend>);

        old_player.release.notify_one();
        state.player_sync.flush().await;

        assert_eq!(*old_player.applied.lock(), vec![true]);
        assert!(new_player.applied.lock().is_empty());
    }
}
