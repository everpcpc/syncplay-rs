//! Async runtime: TCP listeners, per-connection I/O tasks, and a single actor
//! task that owns [`ServerState`].
//!
//! All room/watcher mutations happen on the actor task so ordering matches
//! upstream's single-threaded Twisted reactor.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::{SinkExt, StreamExt};
use syncplay_core::network::messages::{ChatMessage, ProtocolMessage};
use syncplay_core::network::protocol::SyncplayCodec;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio_rustls::TlsAcceptor;
use tokio_util::codec::Framed;

use crate::config::ServerConfig;
use crate::constants::{SERVER_STATE_INTERVAL_SECS, SERVER_STATS_SNAPSHOT_INTERVAL_SECS};
use crate::db::{RoomDb, StatsDb};
use crate::state::{DbOp, Effect, ServerSettings, ServerState, WatcherId};
use crate::tls::TlsState;
use crate::util::{generate_server_salt, md5_hex};

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

enum ServerEvent {
    Message {
        id: WatcherId,
        message: ProtocolMessage,
    },
    DecodeError {
        id: WatcherId,
        error: String,
    },
    Disconnected {
        id: WatcherId,
    },
}

enum ConnCommand {
    Send(Box<ProtocolMessage>),
    StartTls(TlsAcceptor),
    Close,
}

enum Transport {
    Plain(Box<Framed<TcpStream, SyncplayCodec>>),
    Tls(Box<Framed<tokio_rustls::server::TlsStream<TcpStream>, SyncplayCodec>>),
    Empty,
}

impl Transport {
    async fn send(&mut self, message: ProtocolMessage) -> anyhow::Result<()> {
        match self {
            Transport::Plain(framed) => framed.send(message).await?,
            Transport::Tls(framed) => framed.send(message).await?,
            Transport::Empty => anyhow::bail!("transport unavailable"),
        }
        Ok(())
    }

    async fn next_message(&mut self) -> Option<anyhow::Result<ProtocolMessage>> {
        match self {
            Transport::Plain(framed) => framed.next().await,
            Transport::Tls(framed) => framed.next().await,
            Transport::Empty => None,
        }
    }

    async fn upgrade_tls(&mut self, acceptor: TlsAcceptor) -> anyhow::Result<()> {
        match std::mem::replace(self, Transport::Empty) {
            Transport::Plain(framed) => {
                let stream = framed.into_inner();
                let tls_stream = acceptor.accept(stream).await?;
                *self = Transport::Tls(Box::new(Framed::new(tls_stream, SyncplayCodec::new())));
                Ok(())
            }
            other => {
                *self = other;
                anyhow::bail!("TLS upgrade requested on non-plain transport")
            }
        }
    }
}

/// Handle to a running server; dropping it does not stop the server, call
/// [`ServerHandle::shutdown`].
pub struct ServerHandle {
    pub addrs: Vec<SocketAddr>,
    shutdown_tx: Option<oneshot::Sender<()>>,
    task: JoinHandle<()>,
}

impl ServerHandle {
    pub fn port(&self) -> u16 {
        self.addrs.first().map(|a| a.port()).unwrap_or(0)
    }

    pub async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        let _ = self.task.await;
    }
}

fn load_permanent_rooms(config: &ServerConfig) -> Vec<String> {
    let Some(path) = config.permanent_rooms_file.as_ref().filter(|p| p.is_file()) else {
        return Vec::new();
    };
    std::fs::read_to_string(path)
        .map(|content| content.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

fn load_motd_template(config: &ServerConfig) -> Option<String> {
    let path = config.motd_file.as_ref().filter(|p| p.is_file())?;
    let bytes = std::fs::read(path).ok()?;
    // Mirror Python's `utf-8-sig` decoding (strip a leading BOM if present).
    let text = String::from_utf8_lossy(&bytes);
    Some(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string())
}

/// Bind listeners and start the server actor.
pub async fn start_server(config: ServerConfig) -> anyhow::Result<ServerHandle> {
    let mut listeners = Vec::new();
    let mut addrs = Vec::new();
    if let Some(ip) = config.listen_ipv6 {
        match TcpListener::bind(SocketAddr::new(ip, config.port)).await {
            Ok(listener) => {
                addrs.push(listener.local_addr()?);
                listeners.push(listener);
            }
            Err(error) => {
                tracing::warn!("IPv6 listening failed on {}:{}: {}", ip, config.port, error);
            }
        }
    }
    if let Some(ip) = config.listen_ipv4 {
        let port = addrs.first().map(|a| a.port()).unwrap_or(config.port);
        match TcpListener::bind(SocketAddr::new(ip, port)).await {
            Ok(listener) => {
                addrs.push(listener.local_addr()?);
                listeners.push(listener);
            }
            Err(error) => {
                if listeners.is_empty() {
                    anyhow::bail!("IPv4 listening failed on {}:{}: {}", ip, port, error);
                }
                tracing::warn!("IPv4 listening failed on {}:{}: {}", ip, port, error);
            }
        }
    }
    anyhow::ensure!(
        !listeners.is_empty(),
        "Unable to listen using either IPv4 and IPv6 protocols."
    );

    let salt = config.salt.clone().unwrap_or_else(|| {
        let generated = generate_server_salt();
        tracing::info!(
            "PLEASE NOTE: To allow room operator passwords generated by this server instance to \
             still work when the server is restarted, please add --salt {}",
            generated
        );
        generated
    });

    let room_db = match config.rooms_db_file.as_ref() {
        Some(path) => match RoomDb::open(path) {
            Ok(db) => Some(db),
            Err(error) => {
                tracing::error!(
                    "Failed to open rooms database {}: {}",
                    path.display(),
                    error
                );
                None
            }
        },
        None => None,
    };
    let persisted = room_db
        .as_ref()
        .and_then(|db| match db.load_rooms() {
            Ok(rooms) => Some(rooms),
            Err(error) => {
                tracing::error!("Failed to load persistent rooms: {}", error);
                None
            }
        })
        .unwrap_or_default();

    let stats_db = match config.stats_db_file.as_ref() {
        Some(path) => match StatsDb::open(path) {
            Ok(db) => Some(db),
            Err(error) => {
                tracing::error!(
                    "Failed to open stats database {}: {}",
                    path.display(),
                    error
                );
                None
            }
        },
        None => None,
    };

    let mut tls = match config.tls_dir.as_ref() {
        Some(dir) => TlsState::load(dir),
        None => TlsState::disabled(),
    };

    let settings = ServerSettings {
        password_md5: config.password.as_deref().map(md5_hex),
        salt,
        motd_template: load_motd_template(&config),
        isolate_rooms: config.isolate_rooms,
        disable_ready: config.disable_ready,
        disable_chat: config.disable_chat,
        max_chat_message_length: config.max_chat_message_length,
        max_username_length: config.max_username_length,
        persistent_rooms: room_db.is_some(),
        permanent_rooms: load_permanent_rooms(&config),
        tls_enabled: tls.is_enabled(),
    };

    let (event_tx, mut event_rx) = mpsc::unbounded_channel::<ServerEvent>();
    let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();
    let port = addrs[0].port();

    let task = tokio::spawn(async move {
        let mut state = ServerState::new(settings, persisted, now_secs());
        let mut connections: HashMap<WatcherId, mpsc::UnboundedSender<ConnCommand>> =
            HashMap::new();

        // Accept loop tasks forward connections into the actor via a channel.
        let (accept_tx, mut accept_rx) = mpsc::unbounded_channel::<(TcpStream, SocketAddr)>();
        for listener in listeners {
            let accept_tx = accept_tx.clone();
            tokio::spawn(async move {
                while let Ok((stream, peer)) = listener.accept().await {
                    let _ = stream.set_nodelay(true);
                    if accept_tx.send((stream, peer)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(accept_tx);

        let mut state_ticker =
            tokio::time::interval(Duration::from_secs_f64(SERVER_STATE_INTERVAL_SECS));
        state_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        // Mirror upstream `statsDelay = 5 * (port % 10 + 1)`.
        let stats_delay = Duration::from_secs(5 * (u64::from(port % 10) + 1));
        let stats_start = tokio::time::Instant::now() + stats_delay;
        let mut stats_ticker = tokio::time::interval_at(
            stats_start,
            Duration::from_secs(SERVER_STATS_SNAPSHOT_INTERVAL_SECS),
        );

        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                accepted = accept_rx.recv() => {
                    let Some((stream, peer)) = accepted else { break };
                    let id = state.add_connection(peer.ip().to_string(), now_secs());
                    let (conn_tx, conn_rx) = mpsc::unbounded_channel();
                    connections.insert(id, conn_tx);
                    spawn_connection(id, stream, conn_rx, event_tx.clone());
                }
                Some(event) = event_rx.recv() => {
                    let now = now_secs();
                    match event {
                        ServerEvent::Message { id, message } => {
                            handle_protocol_message(&mut state, &mut tls, id, message, now);
                        }
                        ServerEvent::DecodeError { id, error } => {
                            state.drop_with_error(id, error);
                        }
                        ServerEvent::Disconnected { id } => {
                            state.remove_connection(id);
                            connections.remove(&id);
                        }
                    }
                }
                _ = state_ticker.tick() => {
                    state.tick(now_secs());
                }
                _ = stats_ticker.tick(), if stats_db.is_some() => {
                    if let Some(db) = stats_db.as_ref() {
                        let ts = now_secs() as i64;
                        for version in state.client_versions_snapshot() {
                            let _ = db.add_version_log(ts, &version);
                        }
                    }
                }
            }

            flush_effects(&mut state, &mut tls, &connections);
            if let Some(db) = room_db.as_ref() {
                for op in state.take_db_ops() {
                    let result = match op {
                        DbOp::Save {
                            name,
                            playlist,
                            playlist_index,
                            position,
                            last_saved_update,
                        } => db.save_room(
                            &name,
                            &playlist,
                            playlist_index,
                            position,
                            last_saved_update,
                        ),
                        DbOp::Delete { name } => db.delete_room(&name),
                    };
                    if let Err(error) = result {
                        tracing::warn!("Persistent rooms DB write failed: {}", error);
                    }
                }
            }
        }
    });

    Ok(ServerHandle {
        addrs,
        shutdown_tx: Some(shutdown_tx),
        task,
    })
}

fn handle_protocol_message(
    state: &mut ServerState,
    tls: &mut TlsState,
    id: WatcherId,
    message: ProtocolMessage,
    now: f64,
) {
    match message {
        ProtocolMessage::Hello { Hello } => state.handle_hello(id, Hello, now),
        ProtocolMessage::Set { Set } => state.handle_set(id, *Set, now),
        ProtocolMessage::List { .. } => state.handle_list(id),
        ProtocolMessage::State { State } => state.handle_state(id, State, now),
        ProtocolMessage::Chat { Chat } => {
            let text = match Chat {
                ChatMessage::Text(text) => text,
                ChatMessage::Entry { message, .. } => message,
            };
            state.handle_chat(id, text);
        }
        ProtocolMessage::Error { Error } => state.drop_with_error(id, Error.message),
        ProtocolMessage::TLS { TLS } => {
            // Pick up hot-rotated certificates before answering, like upstream's
            // `checkLastEditCertTime` / `updateTLSContextFactory`.
            let wants_tls = TLS.start_tls.as_deref().is_some_and(|i| i.contains("send"));
            let logged = state.watchers.get(&id).is_some_and(|w| w.logged);
            let allow = wants_tls && !logged && tls.acceptor_for_new_connection().is_some();
            state.handle_tls(id, allow);
        }
    }
}

fn flush_effects(
    state: &mut ServerState,
    tls: &mut TlsState,
    connections: &HashMap<WatcherId, mpsc::UnboundedSender<ConnCommand>>,
) {
    for effect in state.take_effects() {
        match effect {
            Effect::Send { target, message } => {
                if let Some(tx) = connections.get(&target) {
                    let _ = tx.send(ConnCommand::Send(Box::new(message)));
                }
            }
            Effect::StartTls { target } => {
                if let (Some(tx), Some(acceptor)) =
                    (connections.get(&target), tls.acceptor_for_new_connection())
                {
                    let _ = tx.send(ConnCommand::StartTls(acceptor));
                }
            }
            Effect::Drop { target } => {
                if let Some(tx) = connections.get(&target) {
                    let _ = tx.send(ConnCommand::Close);
                }
            }
        }
    }
}

fn spawn_connection(
    id: WatcherId,
    stream: TcpStream,
    mut conn_rx: mpsc::UnboundedReceiver<ConnCommand>,
    event_tx: mpsc::UnboundedSender<ServerEvent>,
) {
    tokio::spawn(async move {
        let mut transport = Transport::Plain(Box::new(Framed::new(stream, SyncplayCodec::new())));
        let mut reading = true;
        loop {
            tokio::select! {
                command = conn_rx.recv() => {
                    match command {
                        Some(ConnCommand::Send(message)) => {
                            if transport.send(*message).await.is_err() {
                                break;
                            }
                        }
                        Some(ConnCommand::StartTls(acceptor)) => {
                            if let Err(error) = transport.upgrade_tls(acceptor).await {
                                tracing::debug!("TLS handshake failed: {}", error);
                                break;
                            }
                        }
                        Some(ConnCommand::Close) | None => break,
                    }
                }
                inbound = transport.next_message(), if reading => {
                    match inbound {
                        Some(Ok(message)) => {
                            if event_tx.send(ServerEvent::Message { id, message }).is_err() {
                                break;
                            }
                        }
                        Some(Err(error)) => {
                            if error
                                .chain()
                                .any(|cause| cause.downcast_ref::<std::io::Error>().is_some())
                            {
                                // Transport-level failure (e.g. peer reset): treat
                                // as a normal disconnect, like Twisted's connectionLost.
                                break;
                            }
                            // Stop reading a broken frame stream, but keep the
                            // socket open until the actor flushes its Error.
                            reading = false;
                            let _ = event_tx.send(ServerEvent::DecodeError {
                                id,
                                error: format!("Not a json encoded string {error}"),
                            });
                        }
                        None => break,
                    }
                }
            }
        }
        let _ = event_tx.send(ServerEvent::Disconnected { id });
    });
}
