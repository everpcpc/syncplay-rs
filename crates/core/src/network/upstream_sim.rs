//! Test-only in-process model of the upstream Python Syncplay server
//! (`syncplay/server.py` + `syncplay/protocols.py`), used to regression-test
//! server-visible State / `ignoringOnTheFly` behavior.
//!
//! The model mirrors the upstream pieces that matter for playback sync:
//! per-watcher `serverIgnoringOnTheFly` / `clientIgnoringOnTheFly`, the
//! `SERVER_STATE_INTERVAL` (1s) periodic State, `Watcher.updateState`, and
//! `forcePositionUpdate` broadcasting a forced State to the whole room whenever
//! a client reports `doSeek` or a pause change.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures::{SinkExt, StreamExt};
use parking_lot::Mutex;
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_util::codec::Framed;

use crate::network::messages::{
    FileInfo, HelloMessage, IgnoringInfo, PingInfo, PlayState, PlaylistChange, PlaylistIndexUpdate,
    ProtocolMessage, ReadyState, RoomInfo, SetMessage, StateMessage, UserInfo, UserUpdate,
};
use crate::network::protocol::SyncplayCodec;

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

struct WatcherConn {
    name: String,
    tx: mpsc::UnboundedSender<ProtocolMessage>,
    logged: bool,
    server_ignoring: u32,
    client_ignoring: u32,
    client_latency_calc: f64,
    client_latency_arrival: f64,
    file: Option<FileInfo>,
    ready: Option<bool>,
    position: Option<f64>,
    last_updated_on: f64,
}

struct RoomState {
    playing: bool,
    set_by: Option<String>,
    position: f64,
    last_update: f64,
    playlist: Vec<String>,
    playlist_index: Option<usize>,
    watchers: Vec<usize>,
}

#[derive(Default)]
struct ServerInner {
    watchers: HashMap<usize, WatcherConn>,
    rooms: HashMap<String, RoomState>,
    watcher_room: HashMap<usize, String>,
    next_id: usize,
    /// Counts `ignoringOnTheFly.server` echoes that arrive when the server has
    /// no outstanding forced update (i.e. duplicate/stale echoes).
    unexpected_server_ignore_echoes: usize,
}

impl ServerInner {
    fn watcher_position(&self, id: usize) -> Option<f64> {
        let watcher = self.watchers.get(&id)?;
        let position = watcher.position?;
        let room = self.rooms.get(self.watcher_room.get(&id)?)?;
        let passed = if room.playing {
            now_secs() - watcher.last_updated_on
        } else {
            0.0
        };
        Some(position + passed)
    }

    fn room_position(&mut self, room_name: &str) -> f64 {
        let age = now_secs() - self.rooms[room_name].last_update;
        let watchers = self.rooms[room_name].watchers.clone();
        if !watchers.is_empty() && age > 1.0 {
            let mut best: Option<(usize, f64)> = None;
            for id in &watchers {
                if self.watchers[id].file.is_none() {
                    continue;
                }
                let Some(pos) = self.watcher_position(*id) else {
                    continue;
                };
                if best.is_none_or(|(_, best_pos)| pos < best_pos) {
                    best = Some((*id, pos));
                }
            }
            if let Some((id, pos)) = best {
                let room = self.rooms.get_mut(room_name).unwrap();
                room.set_by = Some(self.watchers[&id].name.clone());
                room.position = pos;
                room.last_update = now_secs();
                return pos;
            }
        }
        let room = &self.rooms[room_name];
        room.position + if room.playing { age } else { 0.0 }
    }

    fn send_state_to(
        &mut self,
        id: usize,
        position: f64,
        paused: bool,
        do_seek: Option<bool>,
        set_by: Option<String>,
        forced: bool,
    ) {
        let Some(watcher) = self.watchers.get_mut(&id) else {
            return;
        };
        if !watcher.logged {
            return;
        }
        let processing_time = if watcher.client_latency_arrival > 0.0 {
            now_secs() - watcher.client_latency_arrival
        } else {
            0.0
        };
        let mut ping = PingInfo {
            latency_calculation: Some(now_secs()),
            client_latency_calculation: None,
            client_rtt: None,
            server_rtt: Some(0.01),
        };
        if watcher.client_latency_calc != 0.0 {
            ping.client_latency_calculation = Some(watcher.client_latency_calc + processing_time);
            watcher.client_latency_calc = 0.0;
        }
        if forced {
            watcher.server_ignoring += 1;
        }
        let ignoring = if watcher.server_ignoring != 0 || watcher.client_ignoring != 0 {
            let info = IgnoringInfo {
                server: (watcher.server_ignoring != 0).then_some(watcher.server_ignoring),
                client: (watcher.client_ignoring != 0).then_some(watcher.client_ignoring),
            };
            watcher.client_ignoring = 0;
            Some(info)
        } else {
            None
        };
        if watcher.server_ignoring == 0 || forced {
            let _ = watcher.tx.send(ProtocolMessage::State {
                State: StateMessage {
                    playstate: Some(PlayState {
                        position,
                        paused,
                        do_seek,
                        set_by,
                    }),
                    ping: Some(ping),
                    ignoring_on_the_fly: ignoring,
                },
            });
        }
    }

    fn periodic_state(&mut self, id: usize) {
        let Some(room_name) = self.watcher_room.get(&id).cloned() else {
            return;
        };
        let position = self.room_position(&room_name);
        let room = &self.rooms[&room_name];
        let paused = !room.playing;
        let set_by = room.set_by.clone();
        self.send_state_to(id, position, paused, Some(false), set_by, false);
    }

    fn force_position_update(&mut self, watcher_id: usize, do_seek: Option<bool>) {
        let Some(room_name) = self.watcher_room.get(&watcher_id).cloned() else {
            return;
        };
        let paused = !self.rooms[&room_name].playing;
        let position = self.watcher_position(watcher_id).unwrap_or(0.0);
        let set_by = self.watchers[&watcher_id].name.clone();
        {
            let room = self.rooms.get_mut(&room_name).unwrap();
            room.position = position;
            room.set_by = Some(set_by.clone());
        }
        let watchers = self.rooms[&room_name].watchers.clone();
        for id in &watchers {
            if let Some(watcher) = self.watchers.get_mut(id) {
                watcher.position = Some(position);
            }
        }
        for id in watchers {
            self.send_state_to(id, position, paused, do_seek, Some(set_by.clone()), true);
        }
    }

    fn broadcast_room(&self, room_name: &str, msg: ProtocolMessage) {
        for id in &self.rooms[room_name].watchers {
            if let Some(watcher) = self.watchers.get(id) {
                let _ = watcher.tx.send(msg.clone());
            }
        }
    }

    fn handle_message(&mut self, id: usize, msg: ProtocolMessage, pause_flips: &AtomicUsize) {
        match msg {
            ProtocolMessage::TLS { .. } => {
                if let Some(watcher) = self.watchers.get(&id) {
                    let _ = watcher.tx.send(ProtocolMessage::TLS {
                        TLS: crate::network::messages::TLSMessage {
                            start_tls: Some("unsupported".to_string()),
                        },
                    });
                }
            }
            ProtocolMessage::Hello { Hello } => {
                let room_name = Hello
                    .room
                    .as_ref()
                    .map(|room| room.name.clone())
                    .unwrap_or_else(|| "default".to_string());
                if let Some(watcher) = self.watchers.get_mut(&id) {
                    watcher.name = Hello.username.clone();
                    watcher.logged = true;
                    let _ = watcher.tx.send(ProtocolMessage::Hello {
                        Hello: HelloMessage {
                            username: Hello.username.clone(),
                            password: None,
                            room: Some(RoomInfo {
                                name: room_name.clone(),
                                password: None,
                            }),
                            version: "1.7.5".to_string(),
                            realversion: "1.7.5".to_string(),
                            features: Some(serde_json::json!({
                                "isolateRooms": false,
                                "readiness": true,
                                "managedRooms": true,
                                "persistentRooms": false,
                                "chat": true,
                                "setOthersReadiness": true
                            })),
                            motd: None,
                        },
                    });
                }
                self.rooms
                    .entry(room_name.clone())
                    .or_insert_with(|| RoomState {
                        playing: false,
                        set_by: None,
                        position: 0.0,
                        last_update: now_secs(),
                        playlist: Vec::new(),
                        playlist_index: None,
                        watchers: Vec::new(),
                    })
                    .watchers
                    .push(id);
                self.watcher_room.insert(id, room_name.clone());
                if let Some(watcher) = self.watchers.get(&id) {
                    let _ = watcher.tx.send(ProtocolMessage::Set {
                        Set: Box::new(SetMessage {
                            room: None,
                            file: None,
                            user: None,
                            ready: None,
                            playlist_index: None,
                            playlist_change: Some(PlaylistChange {
                                user: None,
                                files: Vec::new(),
                            }),
                            controller_auth: None,
                            new_controlled_room: None,
                            features: None,
                        }),
                    });
                    let _ = watcher.tx.send(ProtocolMessage::Set {
                        Set: Box::new(SetMessage {
                            room: None,
                            file: None,
                            user: None,
                            ready: None,
                            playlist_index: Some(PlaylistIndexUpdate {
                                user: None,
                                index: None,
                            }),
                            playlist_change: None,
                            controller_auth: None,
                            new_controlled_room: None,
                            features: None,
                        }),
                    });
                }
                let position = self.room_position(&room_name);
                let paused = !self.rooms[&room_name].playing;
                let set_by = self.rooms[&room_name].set_by.clone();
                self.send_state_to(id, position, paused, Some(true), set_by, true);
            }
            ProtocolMessage::List { .. } => {
                let mut list: HashMap<String, HashMap<String, UserInfo>> = HashMap::new();
                for (room_name, room) in &self.rooms {
                    let mut users = HashMap::new();
                    for watcher_id in &room.watchers {
                        let watcher = &self.watchers[watcher_id];
                        users.insert(
                            watcher.name.clone(),
                            UserInfo {
                                file: watcher.file.clone(),
                                controller: Some(false),
                                is_ready: watcher.ready,
                                features: None,
                            },
                        );
                    }
                    list.insert(room_name.clone(), users);
                }
                if let Some(watcher) = self.watchers.get(&id) {
                    let _ = watcher.tx.send(ProtocolMessage::List { List: Some(list) });
                }
            }
            ProtocolMessage::Set { Set } => {
                let Some(room_name) = self.watcher_room.get(&id).cloned() else {
                    return;
                };
                let username = self.watchers[&id].name.clone();
                if let Some(file) = Set.file {
                    if let Some(watcher) = self.watchers.get_mut(&id) {
                        watcher.file = Some(file.clone());
                    }
                    self.broadcast_room(
                        &room_name,
                        ProtocolMessage::Set {
                            Set: Box::new(SetMessage {
                                room: None,
                                file: None,
                                user: Some(HashMap::from([(
                                    username.clone(),
                                    UserUpdate {
                                        room: Some(RoomInfo {
                                            name: room_name.clone(),
                                            password: None,
                                        }),
                                        file: Some(file),
                                        event: None,
                                        is_ready: None,
                                        controller: None,
                                        features: None,
                                    },
                                )])),
                                ready: None,
                                playlist_index: None,
                                playlist_change: None,
                                controller_auth: None,
                                new_controlled_room: None,
                                features: None,
                            }),
                        },
                    );
                }
                if let Some(ready) = Set.ready {
                    let is_ready = ready.is_ready.unwrap_or(false);
                    if let Some(watcher) = self.watchers.get_mut(&id) {
                        watcher.ready = Some(is_ready);
                    }
                    self.broadcast_room(
                        &room_name,
                        ProtocolMessage::Set {
                            Set: Box::new(SetMessage {
                                room: None,
                                file: None,
                                user: None,
                                ready: Some(ReadyState {
                                    username: Some(username),
                                    is_ready: Some(is_ready),
                                    manually_initiated: ready.manually_initiated,
                                    set_by: None,
                                }),
                                playlist_index: None,
                                playlist_change: None,
                                controller_auth: None,
                                new_controlled_room: None,
                                features: None,
                            }),
                        },
                    );
                }
            }
            ProtocolMessage::State { State } => {
                let mut position = None;
                let mut paused = None;
                let mut do_seek = None;
                {
                    let Some(watcher) = self.watchers.get_mut(&id) else {
                        return;
                    };
                    if let Some(ignore) = State.ignoring_on_the_fly.as_ref() {
                        if let Some(server) = ignore.server {
                            if watcher.server_ignoring == server {
                                watcher.server_ignoring = 0;
                            } else {
                                self.unexpected_server_ignore_echoes += 1;
                            }
                        }
                        if let Some(client) = ignore.client {
                            watcher.client_ignoring = client;
                        }
                    }
                    if let Some(playstate) = State.playstate.as_ref() {
                        position = Some(playstate.position);
                        paused = Some(playstate.paused);
                        do_seek = playstate.do_seek;
                    }
                    if let Some(ping) = State.ping.as_ref() {
                        watcher.client_latency_calc =
                            ping.client_latency_calculation.unwrap_or(0.0);
                        watcher.client_latency_arrival = now_secs();
                    }
                }
                if self.watchers[&id].server_ignoring != 0 {
                    return;
                }
                let Some(room_name) = self.watcher_room.get(&id).cloned() else {
                    return;
                };
                let room_paused = !self.rooms[&room_name].playing;
                let pause_changed = paused.is_some_and(|paused| room_paused != paused);
                self.watchers.get_mut(&id).unwrap().last_updated_on = now_secs();
                if pause_changed {
                    pause_flips.fetch_add(1, Ordering::SeqCst);
                    let room = self.rooms.get_mut(&room_name).unwrap();
                    room.playing = !paused.unwrap();
                    room.set_by = Some(self.watchers[&id].name.clone());
                }
                if let Some(position) = position {
                    self.watchers.get_mut(&id).unwrap().position = Some(position);
                }
                if do_seek.unwrap_or(false) || pause_changed {
                    self.force_position_update(id, do_seek);
                }
            }
            _ => {}
        }
    }
}

pub struct UpstreamSimServer {
    inner: Arc<Mutex<ServerInner>>,
    port: u16,
    pub state_received: Arc<AtomicUsize>,
    pub state_sent: Arc<AtomicUsize>,
    pub pause_flips: Arc<AtomicUsize>,
}

impl UpstreamSimServer {
    pub async fn start() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let inner = Arc::new(Mutex::new(ServerInner::default()));
        let state_received = Arc::new(AtomicUsize::new(0));
        let state_sent = Arc::new(AtomicUsize::new(0));
        let pause_flips = Arc::new(AtomicUsize::new(0));

        let inner_accept = inner.clone();
        let received_accept = state_received.clone();
        let sent_accept = state_sent.clone();
        let flips_accept = pause_flips.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (id, rx) = {
                    let mut guard = inner_accept.lock();
                    let id = guard.next_id;
                    guard.next_id += 1;
                    let (tx, rx) = mpsc::unbounded_channel();
                    guard.watchers.insert(
                        id,
                        WatcherConn {
                            name: String::new(),
                            tx,
                            logged: false,
                            server_ignoring: 0,
                            client_ignoring: 0,
                            client_latency_calc: 0.0,
                            client_latency_arrival: 0.0,
                            file: None,
                            ready: None,
                            position: None,
                            last_updated_on: now_secs(),
                        },
                    );
                    (id, rx)
                };
                let inner_conn = inner_accept.clone();
                let received_conn = received_accept.clone();
                let sent_conn = sent_accept.clone();
                let flips_conn = flips_accept.clone();
                tokio::spawn(async move {
                    let mut framed = Framed::new(stream, SyncplayCodec::new());
                    let mut rx = rx;
                    loop {
                        tokio::select! {
                            outbound = rx.recv() => {
                                let Some(msg) = outbound else { break };
                                if matches!(msg, ProtocolMessage::State { .. }) {
                                    sent_conn.fetch_add(1, Ordering::SeqCst);
                                }
                                if framed.send(msg).await.is_err() {
                                    break;
                                }
                            }
                            inbound = framed.next() => {
                                match inbound {
                                    Some(Ok(msg)) => {
                                        if matches!(msg, ProtocolMessage::State { .. }) {
                                            received_conn.fetch_add(1, Ordering::SeqCst);
                                        }
                                        inner_conn.lock().handle_message(id, msg, &flips_conn);
                                    }
                                    _ => break,
                                }
                            }
                        }
                    }
                });
            }
        });

        let inner_tick = inner.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(1));
            ticker.tick().await;
            loop {
                ticker.tick().await;
                let mut guard = inner_tick.lock();
                let ids: Vec<usize> = guard
                    .watchers
                    .iter()
                    .filter(|(_, watcher)| watcher.logged)
                    .map(|(id, _)| *id)
                    .collect();
                for id in ids {
                    guard.periodic_state(id);
                }
            }
        });

        Self {
            inner,
            port,
            state_received,
            state_sent,
            pause_flips,
        }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn room_paused(&self, room: &str) -> Option<bool> {
        self.inner.lock().rooms.get(room).map(|room| !room.playing)
    }

    pub fn unexpected_server_ignore_echoes(&self) -> usize {
        self.inner.lock().unexpected_server_ignore_echoes
    }

    pub fn reset_counters(&self) {
        self.state_received.store(0, Ordering::SeqCst);
        self.state_sent.store(0, Ordering::SeqCst);
        self.pause_flips.store(0, Ordering::SeqCst);
        self.inner.lock().unexpected_server_ignore_echoes = 0;
    }
}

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
    state: crate::player::properties::PlayerState,
    command_delay: Duration,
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
pub struct SimMpv {
    inner: Arc<Mutex<SimMpvInner>>,
}

impl SimMpv {
    pub fn new(position: f64, paused: bool) -> Arc<Self> {
        let mut state = crate::player::properties::PlayerState {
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
                let cmd = worker_inner.lock().pending.pop();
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

    pub fn set_command_delay(&self, delay: Duration) {
        self.inner.lock().command_delay = delay;
    }

    pub fn user_set_paused(&self, paused: bool) {
        let mut inner = self.inner.lock();
        inner.advance();
        inner.actual_paused = paused;
    }

    pub fn actual_paused(&self) -> bool {
        self.inner.lock().actual_paused
    }
}

#[async_trait::async_trait]
impl crate::player::backend::PlayerBackend for SimMpv {
    fn kind(&self) -> crate::player::backend::PlayerKind {
        crate::player::backend::PlayerKind::Mpv
    }

    fn name(&self) -> &'static str {
        "SimMpv"
    }

    fn get_state(&self) -> crate::player::properties::PlayerState {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_state::AppState;
    use crate::client::playback::CommittedMedia;
    use crate::commands::connection::connect_to_server_state;
    use crate::player::backend::PlayerBackend;
    use crate::player::controller::{send_committed_file_update, spawn_player_state_loop};

    async fn spawn_client(server: &UpstreamSimServer, name: &str) -> (Arc<AppState>, Arc<SimMpv>) {
        let state = AppState::new();
        {
            let mut config = state.config.lock();
            config.user.autoplay_enabled = false;
            config.user.unpause_action = crate::config::UnpauseAction::Always;
        }
        let player = SimMpv::new(10.0, true);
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
        tokio::time::sleep(Duration::from_millis(300)).await;
        send_committed_file_update(
            &state,
            &CommittedMedia::new("movie.mkv", Some(1), Some(600.0)),
        )
        .unwrap();
        (state, player)
    }

    /// Regression test for the pause/play storm: when both clients have a
    /// congested player IPC and one user toggles pause twice in quick
    /// succession, the room must settle after exactly those two flips without
    /// amplifying State traffic or echoing stale `ignoringOnTheFly.server`.
    ///
    /// Previously the transport acked every State immediately (clearing the
    /// server's `serverIgnoringOnTheFly`) while the application reply waited on
    /// mpv IPC, so a stale `paused` arrived afterwards and flipped the room
    /// back and forth indefinitely.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn congested_clients_pause_toggle_does_not_loop_or_amplify_traffic() {
        let server = UpstreamSimServer::start().await;
        let (_alice_state, alice) = spawn_client(&server, "alice").await;
        let (_bob_state, bob) = spawn_client(&server, "bob").await;
        // Both players respond slowly to pause commands, as happens when mpv's
        // IPC queue is congested.
        alice.set_command_delay(Duration::from_millis(800));
        bob.set_command_delay(Duration::from_millis(800));
        tokio::time::sleep(Duration::from_millis(1500)).await;

        // Start playing and let both clients settle.
        alice.user_set_paused(false);
        tokio::time::sleep(Duration::from_millis(2500)).await;
        assert_eq!(server.room_paused("room"), Some(false));

        server.reset_counters();
        // Bob pauses, then unpauses 350ms later while both players are busy.
        bob.user_set_paused(true);
        tokio::time::sleep(Duration::from_millis(350)).await;
        bob.user_set_paused(false);
        tokio::time::sleep(Duration::from_millis(6000)).await;

        let flips = server.pause_flips.load(Ordering::SeqCst);
        let received = server.state_received.load(Ordering::SeqCst);
        let sent = server.state_sent.load(Ordering::SeqCst);
        assert_eq!(
            flips, 2,
            "room pause state must flip only for Bob's two intentional toggles \
             (received={received}, sent={sent})"
        );
        assert_eq!(
            server.unexpected_server_ignore_echoes(),
            0,
            "ignoringOnTheFly.server must be echoed exactly once per forced State"
        );
        // Two clients over ~6s: ~12 periodic States + forced States. Each must
        // get exactly one reply (plus Bob's 2 local change States).
        assert!(
            received <= sent + 4,
            "State replies must not be amplified: received={received}, sent={sent}"
        );
        assert_eq!(server.room_paused("room"), Some(false));
        assert!(!alice.actual_paused(), "alice must converge to playing");
        assert!(!bob.actual_paused(), "bob must converge to playing");
    }

    /// Even with a slow player, a remote pause must still be applied and the
    /// room must stay paused without repeated retries flipping the room.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn slow_player_remote_pause_converges_without_extra_flips() {
        let server = UpstreamSimServer::start().await;
        let (_alice_state, alice) = spawn_client(&server, "alice").await;
        let (_bob_state, bob) = spawn_client(&server, "bob").await;
        bob.set_command_delay(Duration::from_millis(600));
        tokio::time::sleep(Duration::from_millis(1500)).await;

        alice.user_set_paused(false);
        tokio::time::sleep(Duration::from_millis(2000)).await;
        assert_eq!(server.room_paused("room"), Some(false));

        server.reset_counters();
        alice.user_set_paused(true);
        tokio::time::sleep(Duration::from_millis(4000)).await;

        assert_eq!(server.pause_flips.load(Ordering::SeqCst), 1);
        assert_eq!(server.room_paused("room"), Some(true));
        assert!(alice.actual_paused());
        assert!(bob.actual_paused());
    }
}
