//! End-to-end sync regression tests running our client core against the real
//! Rust Syncplay server (`syncplay-server`) in-process.
//!
//! Fault-injection and wire-sequence tests continue to use `FakeSyncplayServer`;
//! these tests verify emergent multi-client behavior (room pause convergence and
//! traffic amplification) against a real protocol peer.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use syncplay_server::{start_server, ServerConfig, ServerHandle};

use crate::app_state::AppState;
use crate::client::playback::CommittedMedia;
use crate::commands::connection::connect_to_server_state;
use crate::config::UnpauseAction;
use crate::player::backend::{PlayerBackend, PlayerKind};
use crate::player::controller::{send_committed_file_update, spawn_player_state_loop};
use crate::player::properties::PlayerState;

#[derive(Clone)]
enum SimMpvCmd {
    Poll,
    SetPaused(bool, Arc<tokio::sync::Notify>),
    SetPos(f64),
}

struct SimMpvInner {
    actual_position: f64,
    actual_paused: bool,
    last_advance: Instant,
    state: PlayerState,
    command_delay: Duration,
    hold_seeks: bool,
    pending: Vec<SimMpvCmd>,
}

impl SimMpvInner {
    fn advance(&mut self) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_advance).as_secs_f64();
        self.last_advance = now;
        if !self.actual_paused {
            self.actual_position += elapsed;
        }
    }

    fn observe(&mut self) {
        self.advance();
        self.state.observe_position(Some(self.actual_position));
        self.state.observe_paused(Some(self.actual_paused));
    }
}

/// Simulates mpv behind `MpvIpc`'s LIFO queue + 50ms send cooldown, with an
/// optional extra command-response delay to model a congested player.
struct SimMpv {
    inner: Arc<Mutex<SimMpvInner>>,
}

impl SimMpv {
    fn new(position: f64, paused: bool) -> Arc<Self> {
        let mut state = PlayerState {
            filename: Some("movie.mkv".to_string()),
            duration: Some(600.0),
            path: Some("/tmp/movie.mkv".to_string()),
            ..Default::default()
        };
        state.observe_position(Some(position));
        state.observe_paused(Some(paused));
        let inner = Arc::new(Mutex::new(SimMpvInner {
            actual_position: position,
            actual_paused: paused,
            last_advance: Instant::now(),
            state,
            command_delay: Duration::ZERO,
            hold_seeks: false,
            pending: Vec::new(),
        }));
        let worker_inner = inner.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_millis(10));
            let mut next_send_at: Option<Instant> = None;
            loop {
                ticker.tick().await;
                if next_send_at.is_some_and(|deadline| Instant::now() < deadline) {
                    continue;
                }
                let cmd = {
                    let mut guard = worker_inner.lock();
                    if guard.hold_seeks
                        && matches!(guard.pending.last(), Some(SimMpvCmd::SetPos(_)))
                    {
                        None
                    } else {
                        guard.pending.pop()
                    }
                };
                let Some(cmd) = cmd else { continue };
                next_send_at = Some(Instant::now() + Duration::from_millis(50));
                let mut guard = worker_inner.lock();
                guard.advance();
                match cmd {
                    SimMpvCmd::Poll => guard.observe(),
                    SimMpvCmd::SetPaused(paused, done) => {
                        guard.actual_paused = paused;
                        drop(guard);
                        done.notify_one();
                    }
                    SimMpvCmd::SetPos(position) => guard.actual_position = position,
                }
            }
        });
        Arc::new(Self { inner })
    }

    fn set_command_delay(&self, delay: Duration) {
        self.inner.lock().command_delay = delay;
    }

    /// Hold queued seek commands in the simulated player queue, modelling an
    /// IPC backlog that delays a remote seek past later room state updates.
    fn set_hold_seeks(&self, hold: bool) {
        self.inner.lock().hold_seeks = hold;
    }

    fn user_set_paused(&self, paused: bool) {
        let mut inner = self.inner.lock();
        inner.advance();
        inner.actual_paused = paused;
    }

    fn actual_paused(&self) -> bool {
        self.inner.lock().actual_paused
    }

    /// What the client has actually polled from the player (as opposed to the
    /// player's internal state, which can flip between two polls).
    fn observed_paused(&self) -> Option<bool> {
        self.inner.lock().state.observed_paused
    }
}

#[async_trait::async_trait]
impl PlayerBackend for SimMpv {
    fn kind(&self) -> PlayerKind {
        PlayerKind::Mpv
    }

    fn name(&self) -> &'static str {
        "SimMpv"
    }

    fn get_state(&self) -> PlayerState {
        self.inner.lock().state.clone()
    }

    async fn poll_state(&self) -> anyhow::Result<()> {
        self.inner.lock().pending.push(SimMpvCmd::Poll);
        Ok(())
    }

    async fn set_position(&self, position: f64) -> anyhow::Result<()> {
        let mut inner = self.inner.lock();
        inner.state.position = Some(position);
        inner.pending.push(SimMpvCmd::SetPos(position));
        Ok(())
    }

    async fn set_paused(&self, paused: bool) -> anyhow::Result<()> {
        let done = Arc::new(tokio::sync::Notify::new());
        let delay = {
            let mut inner = self.inner.lock();
            if inner.state.paused == Some(paused) {
                return Ok(());
            }
            inner.state.paused = Some(paused);
            inner
                .pending
                .push(SimMpvCmd::SetPaused(paused, done.clone()));
            inner.command_delay
        };
        let _ = tokio::time::timeout(Duration::from_secs(5), done.notified()).await;
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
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

    fn reports_atomic_media_commits(&self) -> bool {
        true
    }
}

async fn start_test_server() -> ServerHandle {
    start_server(ServerConfig {
        port: 0,
        listen_ipv4: Some(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)),
        listen_ipv6: None,
        ..ServerConfig::default()
    })
    .await
    .unwrap()
}

struct TestClient {
    state: Arc<AppState>,
    player: Arc<SimMpv>,
    pause_notifications: Arc<AtomicUsize>,
    seek_notifications: Arc<AtomicUsize>,
}

impl TestClient {
    fn pause_notification_count(&self) -> usize {
        self.pause_notifications.load(Ordering::SeqCst)
    }

    fn seek_notification_count(&self) -> usize {
        self.seek_notifications.load(Ordering::SeqCst)
    }

    fn reset_pause_notifications(&self) {
        self.pause_notifications.store(0, Ordering::SeqCst);
    }

    fn reset_notifications(&self) {
        self.pause_notifications.store(0, Ordering::SeqCst);
        self.seek_notifications.store(0, Ordering::SeqCst);
    }

    fn has_global_state(&self) -> bool {
        self.state.last_global_update.lock().is_some()
    }

    fn has_pending_remote_pause(&self) -> bool {
        self.state
            .local_playback_state
            .lock()
            .has_pending_remote_pause()
    }

    fn settled_paused(&self, paused: bool) -> bool {
        self.state.client_state.get_global_state().paused == paused
            && self.player.observed_paused() == Some(paused)
            && !self.has_pending_remote_pause()
    }

    fn debug_summary(&self, name: &str) -> String {
        let global = self.state.client_state.get_global_state();
        let pending = self.has_pending_remote_pause();
        format!(
            "{name}(global_paused={} obs={:?} actual={} pending_pause={} notes={} seeks={})",
            global.paused,
            self.player.observed_paused(),
            self.player.actual_paused(),
            pending,
            self.pause_notification_count(),
            self.seek_notification_count(),
        )
    }
}

/// Poll `condition` until it holds, panicking after `limit`. Condition-based
/// waits keep these multi-client tests reliable when nextest runs many
/// CPU-heavy tests in parallel.
async fn wait_until(what: &str, limit: Duration, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + limit;
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Toggle the local player and wait until the room reflects it.
///
/// A local toggle is only reported once the 100ms player-state loop polls it;
/// a periodic server State arriving in that window reverts the player instead
/// (upstream has the same polling window). Under heavy CI CPU contention that
/// window widens, so re-assert the toggle like a user would if it was reverted
/// before ever reaching the room.
async fn toggle_and_wait(client: &TestClient, paused: bool) {
    let notes_before = client.pause_notification_count();
    let deadline = Instant::now() + Duration::from_secs(15);
    client.player.user_set_paused(paused);
    while client.state.client_state.get_global_state().paused != paused {
        assert!(
            Instant::now() < deadline,
            "local toggle to paused={paused} never reached the room"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
        if client.state.client_state.get_global_state().paused != paused
            && client.player.actual_paused() != paused
            && client.pause_notification_count() == notes_before
        {
            client.player.user_set_paused(paused);
        }
    }
}

async fn spawn_client(server: &ServerHandle, name: &str) -> TestClient {
    spawn_client_with_player(server, name, SimMpv::new(10.0, true)).await
}

async fn spawn_client_with_player(
    server: &ServerHandle,
    name: &str,
    player: Arc<SimMpv>,
) -> TestClient {
    let state = AppState::new();
    {
        let mut config = state.config.lock();
        config.user.autoplay_enabled = false;
        config.user.unpause_action = UnpauseAction::Always;
        config.user.show_osd = false;
    }
    // Count room pause and seek transitions exactly as a user sees them in chat.
    let pause_notifications = Arc::new(AtomicUsize::new(0));
    let seek_notifications = Arc::new(AtomicUsize::new(0));
    let pause_counter = pause_notifications.clone();
    let seek_counter = seek_notifications.clone();
    state.set_event_sink(Arc::new(move |event, payload| {
        if event == "chat-message-received" {
            if let Some(message) = payload.get("message").and_then(|m| m.as_str()) {
                if message.contains(" paused at ") || message.ends_with(" unpaused") {
                    pause_counter.fetch_add(1, Ordering::SeqCst);
                }
                if message.contains(" jumped from ") {
                    seek_counter.fetch_add(1, Ordering::SeqCst);
                }
            }
        }
    }));

    *state.player.lock() = Some(player.clone() as Arc<dyn PlayerBackend>);
    connect_to_server_state(
        "127.0.0.1".to_string(),
        server.port(),
        name.to_string(),
        "room".to_string(),
        None,
        &state,
    )
    .await
    .unwrap();
    spawn_player_state_loop(state.clone());
    let connected = state.clone();
    wait_until("client login", Duration::from_secs(5), || {
        connected.is_connected()
    })
    .await;
    send_committed_file_update(
        &state,
        &CommittedMedia::new("movie.mkv", Some(1), Some(600.0)),
    )
    .unwrap();
    TestClient {
        state,
        player,
        pause_notifications,
        seek_notifications,
    }
}

/// Regression test for the pause/play storm: when both clients have a
/// congested player IPC and one user toggles pause twice in quick succession,
/// the room must settle after exactly those two flips with both clients
/// converged, instead of oscillating and flooding the server.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn congested_clients_pause_toggle_converges_without_storm() {
    let server = start_test_server().await;
    let alice = spawn_client(&server, "alice").await;
    let bob = spawn_client(&server, "bob").await;
    // Long enough that Alice is still applying Bob's pause when his unpause
    // arrives, short enough to leave generous settling headroom on 2-vCPU CI.
    alice.player.set_command_delay(Duration::from_millis(400));
    bob.player.set_command_delay(Duration::from_millis(400));

    // Local player changes are only reported after the first server State.
    wait_until("initial server State", Duration::from_secs(5), || {
        alice.has_global_state() && bob.has_global_state()
    })
    .await;

    // Start playing and wait until both clients have polled the playing state
    // and finished applying the remote unpause correction.
    toggle_and_wait(&alice, false).await;
    wait_until(
        "both clients settled playing",
        Duration::from_secs(10),
        || alice.settled_paused(false) && bob.settled_paused(false),
    )
    .await;

    alice.reset_pause_notifications();
    bob.reset_pause_notifications();

    // Bob pauses, then unpauses as soon as he observes the room pause — while
    // Alice's congested player is still applying it.
    toggle_and_wait(&bob, true).await;
    toggle_and_wait(&bob, false).await;
    let deadline = Instant::now() + Duration::from_secs(20);
    while !(alice.settled_paused(false) && bob.settled_paused(false)) {
        assert!(
            Instant::now() < deadline,
            "clients did not converge to playing: {} | {}",
            alice.debug_summary("alice"),
            bob.debug_summary("bob"),
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // Stay quiet for a couple of server State intervals to catch any late
    // oscillation before asserting.
    tokio::time::sleep(Duration::from_millis(2200)).await;

    assert_eq!(
        alice.pause_notification_count(),
        2,
        "alice must observe exactly Bob's pause and unpause"
    );
    assert_eq!(
        bob.pause_notification_count(),
        2,
        "bob must observe exactly his own pause and unpause"
    );
    assert!(!alice.state.client_state.get_global_state().paused);
    assert!(!bob.state.client_state.get_global_state().paused);
    assert!(
        !alice.player.actual_paused(),
        "alice must converge to playing"
    );
    assert!(!bob.player.actual_paused(), "bob must converge to playing");

    server.shutdown().await;
}

/// Even with a slow player, a remote pause must converge with a single room
/// pause transition and no repeated retries flipping the room.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn slow_player_remote_pause_converges_with_single_flip() {
    let server = start_test_server().await;
    let alice = spawn_client(&server, "alice").await;
    let bob = spawn_client(&server, "bob").await;
    bob.player.set_command_delay(Duration::from_millis(600));

    wait_until("initial server State", Duration::from_secs(5), || {
        alice.has_global_state() && bob.has_global_state()
    })
    .await;

    toggle_and_wait(&alice, false).await;
    let deadline = Instant::now() + Duration::from_secs(10);
    while !(alice.settled_paused(false) && bob.settled_paused(false)) {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for both clients settled playing: {} | {}",
            alice.debug_summary("alice"),
            bob.debug_summary("bob"),
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    alice.reset_pause_notifications();
    bob.reset_pause_notifications();

    toggle_and_wait(&alice, true).await;
    wait_until(
        "both clients converge to paused",
        Duration::from_secs(10),
        || alice.settled_paused(true) && bob.settled_paused(true),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(2200)).await;

    assert_eq!(alice.pause_notification_count(), 1);
    assert_eq!(bob.pause_notification_count(), 1);
    assert!(alice.state.client_state.get_global_state().paused);
    assert!(bob.state.client_state.get_global_state().paused);
    assert!(alice.player.actual_paused());
    assert!(bob.player.actual_paused());

    server.shutdown().await;
}

/// Regression test for a congested player IPC queue: while Bob's initial seek
/// to the room position is still queued in his player, Alice unpauses. Bob's
/// pre-seek observation must not confirm that queued seek, and its eventual
/// landing must not be reported as a local seek that yanks the room's position
/// and flips the room back to paused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn queued_remote_seek_is_not_reported_as_local_seek_on_unpause() {
    let server = start_test_server().await;
    let alice = spawn_client(&server, "alice").await;
    let bob_player = SimMpv::new(10.0, true);
    bob_player.set_hold_seeks(true);
    let bob = spawn_client_with_player(&server, "bob", bob_player).await;
    bob.player.set_command_delay(Duration::from_millis(600));

    wait_until("initial server State", Duration::from_secs(5), || {
        alice.has_global_state() && bob.has_global_state()
    })
    .await;

    alice.reset_notifications();
    bob.reset_notifications();

    // Alice unpauses while Bob's initial seek is still sitting in his player
    // queue; Bob polls his pre-seek position before the seek is released.
    toggle_and_wait(&alice, false).await;
    wait_until(
        "bob receives the room unpause",
        Duration::from_secs(5),
        || !bob.state.client_state.get_global_state().paused,
    )
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    bob.player.set_hold_seeks(false);

    let deadline = Instant::now() + Duration::from_secs(10);
    while !(alice.settled_paused(false) && bob.settled_paused(false)) {
        assert!(
            Instant::now() < deadline,
            "clients did not converge to playing: {} | {}",
            alice.debug_summary("alice"),
            bob.debug_summary("bob"),
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(2200)).await;

    assert_eq!(
        alice.seek_notification_count(),
        0,
        "queued remote seek must not be broadcast as a local seek"
    );
    assert_eq!(
        bob.seek_notification_count(),
        0,
        "queued remote seek must not be broadcast as a local seek"
    );
    assert_eq!(alice.pause_notification_count(), 1);
    assert_eq!(bob.pause_notification_count(), 1);
    assert!(!alice.state.client_state.get_global_state().paused);
    assert!(!bob.state.client_state.get_global_state().paused);
    assert!(!alice.player.actual_paused());
    assert!(!bob.player.actual_paused());

    server.shutdown().await;
}

/// Chat, readiness, and shared playlists work end-to-end against the Rust server.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn chat_readiness_and_playlist_work_against_rust_server() {
    let server = start_test_server().await;
    let alice = spawn_client(&server, "alice").await;
    let bob = spawn_client(&server, "bob").await;

    // Both users see each other in the room.
    wait_until("user list exchange", Duration::from_secs(5), || {
        alice
            .state
            .client_state
            .get_users_in_room("room")
            .iter()
            .any(|u| u.username == "bob")
            && bob
                .state
                .client_state
                .get_users_in_room("room")
                .iter()
                .any(|u| u.username == "alice")
    })
    .await;

    // Alice publishes a playlist; Bob receives it.
    for item in ["ep1.mkv", "ep2.mkv"] {
        crate::commands::playlist::update_playlist(
            "add".to_string(),
            Some(item.to_string()),
            None,
            &alice.state,
        )
        .await
        .unwrap();
    }
    wait_until("bob receives the playlist", Duration::from_secs(5), || {
        bob.state.playback.snapshot().playlist_items
            == vec!["ep1.mkv".to_string(), "ep2.mkv".to_string()]
    })
    .await;

    server.shutdown().await;
}
