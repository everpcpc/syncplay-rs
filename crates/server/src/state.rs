//! Pure server domain state, mirroring upstream `syncplay/server.py`.
//!
//! No I/O happens here: handlers mutate state and append outbound [`Effect`]s
//! and [`DbOp`]s that the async runtime executes in order. Keeping this layer
//! synchronous preserves Twisted's single-threaded reactor ordering semantics
//! (which `ignoringOnTheFly`, forced State broadcasts, and watcher position
//! clock selection all depend on) and makes upstream parity directly testable.

use std::collections::HashMap;

use serde_json::{json, Value};
use syncplay_core::network::messages::{
    ControllerAuth, FileInfo, HelloMessage, IgnoringInfo, NewControlledRoom, PingInfo, PlayState,
    PlaylistChange, PlaylistIndexUpdate, ProtocolMessage, ReadyState, RoomInfo, SetMessage,
    StateMessage, UserEvent, UserInfo, UserUpdate,
};
use syncplay_core::network::ping::PingService;

use crate::constants::{
    CHAT_MIN_VERSION, CONSOLE_UI_MODE, CONTROLLED_ROOMS_MIN_VERSION, FALLBACK_ASSUMED_UI_MODE,
    GRAPHICAL_UI_MODE, MAX_CHAT_MESSAGE_LENGTH, MAX_FILENAME_LENGTH, MAX_ROOM_NAME_LENGTH,
    MAX_USERNAME_LENGTH, PROTOCOL_TIMEOUT_SECS, RECENT_CLIENT_THRESHOLD,
    SERVER_MAX_TEMPLATE_LENGTH, SERVER_VERSION, SHARED_PLAYLIST_MIN_VERSION, UNKNOWN_UI_MODE,
    USER_READY_MIN_VERSION, WARN_OLD_CLIENTS, WATCHER_STATE_TIMER_START_DELAY_SECS,
};
use crate::db::PersistedRoom;
use crate::util::{
    meets_min_version, playlist_is_valid, truncate_text, version_ge, ControllerAuthError,
    RoomPasswordProvider,
};

pub type WatcherId = u64;

#[derive(Debug, Clone)]
pub enum Effect {
    Send {
        target: WatcherId,
        message: ProtocolMessage,
    },
    /// Close the connection after flushing already-queued effects.
    Drop { target: WatcherId },
    /// Upgrade the connection to TLS after flushing already-queued effects.
    StartTls { target: WatcherId },
}

#[derive(Debug, Clone, PartialEq)]
pub enum DbOp {
    Save {
        name: String,
        playlist: Vec<String>,
        playlist_index: Option<usize>,
        position: f64,
        last_saved_update: i64,
    },
    Delete {
        name: String,
    },
}

#[derive(Debug, Clone)]
pub struct ServerSettings {
    pub password_md5: Option<String>,
    pub salt: String,
    pub motd_template: Option<String>,
    pub isolate_rooms: bool,
    pub disable_ready: bool,
    pub disable_chat: bool,
    pub max_chat_message_length: usize,
    pub max_username_length: usize,
    pub persistent_rooms: bool,
    pub permanent_rooms: Vec<String>,
    pub tls_enabled: bool,
}

impl Default for ServerSettings {
    fn default() -> Self {
        Self {
            password_md5: None,
            salt: "SALT".to_string(),
            motd_template: None,
            isolate_rooms: false,
            disable_ready: false,
            disable_chat: false,
            max_chat_message_length: MAX_CHAT_MESSAGE_LENGTH,
            max_username_length: MAX_USERNAME_LENGTH,
            persistent_rooms: false,
            permanent_rooms: Vec::new(),
            tls_enabled: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Watcher {
    pub id: WatcherId,
    pub peer_ip: String,
    pub connected_at: f64,
    pub logged: bool,
    pub name: String,
    pub version: String,
    pub features: Value,
    pub room: Option<String>,
    pub file: Option<FileInfo>,
    pub ready: Option<bool>,
    pub position: Option<f64>,
    pub last_updated_on: f64,
    pub state_timer_active: bool,
    pub server_ignoring: u32,
    pub client_ignoring: u32,
    pub client_latency_calc: f64,
    pub client_latency_arrival: f64,
    pub ping: PingService,
}

impl Watcher {
    fn new(id: WatcherId, peer_ip: String, now: f64) -> Self {
        Self {
            id,
            peer_ip,
            connected_at: now,
            logged: false,
            name: String::new(),
            version: String::new(),
            features: Value::Object(Default::default()),
            room: None,
            file: None,
            ready: None,
            position: None,
            last_updated_on: now,
            state_timer_active: false,
            server_ignoring: 0,
            client_ignoring: 0,
            client_latency_calc: 0.0,
            client_latency_arrival: 0.0,
            ping: PingService::default(),
        }
    }

    pub fn supports_feature(&self, feature: &str) -> bool {
        self.features
            .get(feature)
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    pub fn is_gui_user(&self) -> bool {
        let mut ui_mode = self
            .features
            .get("uiMode")
            .and_then(Value::as_str)
            .unwrap_or(UNKNOWN_UI_MODE);
        if ui_mode == UNKNOWN_UI_MODE {
            ui_mode = FALLBACK_ASSUMED_UI_MODE;
        }
        ui_mode == GRAPHICAL_UI_MODE
    }

    pub fn has_file(&self) -> bool {
        self.file
            .as_ref()
            .is_some_and(|f| f.name.is_some() || f.size.is_some() || f.duration.is_some())
    }
}

#[derive(Debug, Clone)]
pub struct Room {
    pub name: String,
    pub playing: bool,
    pub set_by: Option<WatcherId>,
    pub position: f64,
    pub last_update: f64,
    pub last_saved_update: i64,
    pub playlist: Vec<String>,
    pub playlist_index: Option<usize>,
    pub permanent: bool,
    pub controlled: bool,
    pub controllers: Vec<WatcherId>,
    pub watchers: Vec<WatcherId>,
}

impl Room {
    fn new(name: String, controlled: bool, now: f64) -> Self {
        Self {
            name,
            playing: false,
            set_by: None,
            position: 0.0,
            last_update: now,
            last_saved_update: 0,
            playlist: Vec::new(),
            playlist_index: None,
            permanent: false,
            controlled,
            controllers: Vec::new(),
            watchers: Vec::new(),
        }
    }

    pub fn is_marked_as_temporary(&self) -> bool {
        let lower = self.name.to_lowercase();
        lower.ends_with("-temp") || lower.contains("-temp:")
    }

    pub fn is_persistent(&self, rooms_db_enabled: bool) -> bool {
        rooms_db_enabled && !self.is_marked_as_temporary()
    }

    pub fn can_control(&self, watcher: Option<WatcherId>) -> bool {
        if !self.controlled {
            return true;
        }
        watcher.is_some_and(|id| self.controllers.contains(&id))
    }
}

pub struct ServerState {
    pub settings: ServerSettings,
    pub watchers: HashMap<WatcherId, Watcher>,
    pub rooms: HashMap<String, Room>,
    pub effects: Vec<Effect>,
    pub db_ops: Vec<DbOp>,
    next_watcher_id: WatcherId,
}

impl ServerState {
    pub fn new(settings: ServerSettings, persisted: Vec<PersistedRoom>, now: f64) -> Self {
        let mut state = Self {
            settings,
            watchers: HashMap::new(),
            rooms: HashMap::new(),
            effects: Vec::new(),
            db_ops: Vec::new(),
            next_watcher_id: 1,
        };
        state.load_persisted_rooms(persisted, now);
        state
    }

    fn load_persisted_rooms(&mut self, persisted: Vec<PersistedRoom>, now: f64) {
        let permanent = self.settings.permanent_rooms.clone();
        let mut loaded = Vec::new();
        for entry in persisted {
            let name = truncate_text(&entry.name, MAX_ROOM_NAME_LENGTH);
            let mut room = Room::new(
                name.clone(),
                RoomPasswordProvider::is_controlled_room(&name),
                now,
            );
            room.playlist = entry.playlist;
            room.playlist_index = entry.playlist_index;
            room.position = entry.position;
            room.last_saved_update = entry.last_saved_update;
            if permanent.contains(&name) {
                room.permanent = true;
            }
            self.rooms.insert(name.clone(), room);
            loaded.push(name);
        }
        for name in permanent {
            if !loaded.contains(&name) {
                let mut room = Room::new(
                    name.clone(),
                    RoomPasswordProvider::is_controlled_room(&name),
                    now,
                );
                room.permanent = true;
                self.rooms.insert(name, room);
            }
        }
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    pub fn take_db_ops(&mut self) -> Vec<DbOp> {
        std::mem::take(&mut self.db_ops)
    }

    // ---- connection lifecycle ----

    pub fn add_connection(&mut self, peer_ip: String, now: f64) -> WatcherId {
        let id = self.next_watcher_id;
        self.next_watcher_id += 1;
        self.watchers.insert(id, Watcher::new(id, peer_ip, now));
        id
    }

    pub fn remove_connection(&mut self, id: WatcherId) {
        if self.watchers.get(&id).is_some_and(|w| w.logged) {
            self.remove_watcher(id);
        }
        self.watchers.remove(&id);
    }

    pub fn drop_with_error(&mut self, id: WatcherId, error: impl Into<String>) {
        let error = error.into();
        let peer = self
            .watchers
            .get(&id)
            .map(|w| w.peer_ip.clone())
            .unwrap_or_default();
        tracing::warn!("Client drop: {} -- {}", peer, error);
        self.send(
            id,
            ProtocolMessage::Error {
                Error: syncplay_core::network::messages::ErrorMessage { message: error },
            },
        );
        self.effects.push(Effect::Drop { target: id });
    }

    // ---- outbound helpers ----

    fn send(&mut self, target: WatcherId, message: ProtocolMessage) {
        if self.watchers.contains_key(&target) {
            self.effects.push(Effect::Send { target, message });
        }
    }

    fn send_set(&mut self, target: WatcherId, set: SetMessage) {
        self.send(target, ProtocolMessage::Set { Set: Box::new(set) });
    }

    fn room_watchers(&self, room_name: &str) -> Vec<WatcherId> {
        self.rooms
            .get(room_name)
            .map(|r| r.watchers.clone())
            .unwrap_or_default()
    }

    fn broadcast_targets(&self, sender: WatcherId) -> Vec<WatcherId> {
        if self.settings.isolate_rooms {
            let Some(room) = self.watchers.get(&sender).and_then(|w| w.room.as_deref()) else {
                return Vec::new();
            };
            self.room_watchers(room)
        } else {
            let mut out = Vec::new();
            for room in self.rooms.values() {
                out.extend(room.watchers.iter().copied());
            }
            out
        }
    }

    fn broadcast_room_targets(&self, sender: WatcherId) -> Vec<WatcherId> {
        let Some(room) = self.watchers.get(&sender).and_then(|w| w.room.as_deref()) else {
            return Vec::new();
        };
        self.room_watchers(room)
    }

    fn server_features(&self) -> Value {
        json!({
            "isolateRooms": self.settings.isolate_rooms,
            "readiness": !self.settings.disable_ready,
            "managedRooms": true,
            "persistentRooms": self.settings.persistent_rooms,
            "chat": !self.settings.disable_chat,
            "maxChatMessageLength": self.settings.max_chat_message_length,
            "maxUsernameLength": self.settings.max_username_length,
            "maxRoomNameLength": MAX_ROOM_NAME_LENGTH,
            "maxFilenameLength": MAX_FILENAME_LENGTH,
            "setOthersReadiness": true,
        })
    }

    fn default_client_features(version: &str) -> Value {
        json!({
            "sharedPlaylists": meets_min_version(version, SHARED_PLAYLIST_MIN_VERSION),
            "chat": meets_min_version(version, CHAT_MIN_VERSION),
            "featureList": false,
            "readiness": meets_min_version(version, USER_READY_MIN_VERSION),
            "managedRooms": meets_min_version(version, CONTROLLED_ROOMS_MIN_VERSION),
            "persistentRooms": false,
            "uiMode": UNKNOWN_UI_MODE,
        })
    }

    fn build_motd(
        &self,
        user_ip: &str,
        username: &str,
        room: &str,
        client_version: &str,
    ) -> String {
        let old_client =
            WARN_OLD_CLIENTS && !meets_min_version(client_version, RECENT_CLIENT_THRESHOLD);
        let old_warning = || {
            format!(
                "You are using Syncplay {} but a newer version is available from https://syncplay.pl",
                client_version
            )
        };
        let Some(template) = self.settings.motd_template.as_deref() else {
            return if old_client {
                old_warning()
            } else {
                String::new()
            };
        };
        let motd = match substitute_template(template, user_ip, username, room) {
            Ok(motd) => motd,
            Err(()) => {
                return "Message of the Day has unescaped placeholders. All $ signs should be doubled ($$)."
                    .to_string();
            }
        };
        let motd = if old_client {
            format!("{}\n{}", old_warning(), motd)
        } else {
            motd
        };
        let len = motd.chars().count();
        if len < SERVER_MAX_TEMPLATE_LENGTH {
            motd
        } else {
            format!(
                "Message of the Day is too long - maximum of {} chars, {} given.",
                SERVER_MAX_TEMPLATE_LENGTH, len
            )
        }
    }

    // ---- Hello / join / leave ----

    pub fn handle_hello(&mut self, id: WatcherId, hello: HelloMessage, now: f64) {
        let username = hello.username.trim().to_string();
        let room_name = hello
            .room
            .as_ref()
            .map(|r| r.name.trim().to_string())
            .unwrap_or_default();
        let version = if hello.realversion.is_empty() {
            hello.version.clone()
        } else {
            hello.realversion.clone()
        };
        if username.is_empty() || room_name.is_empty() || version.is_empty() {
            self.drop_with_error(id, "Not enough Hello arguments");
            return;
        }
        if let Some(expected) = self.settings.password_md5.clone() {
            match hello.password.as_deref() {
                None | Some("") => {
                    self.drop_with_error(id, "Password required");
                    return;
                }
                Some(supplied) if supplied != expected => {
                    self.drop_with_error(id, "Wrong password supplied");
                    return;
                }
                _ => {}
            }
        }

        let features = hello
            .features
            .filter(Value::is_object)
            .unwrap_or_else(|| Self::default_client_features(&version));
        let peer_ip = self.watchers[&id].peer_ip.clone();
        let free_username = self.find_free_username(&username);
        {
            let watcher = self.watchers.get_mut(&id).expect("watcher exists");
            watcher.version = version.clone();
            watcher.features = features.clone();
            watcher.name = free_username.clone();
        }

        self.set_watcher_room(id, &room_name, true, now);
        if let Some(watcher) = self.watchers.get_mut(&id) {
            watcher.logged = true;
        }

        let current_room = self.watchers[&id].room.clone().unwrap_or_default();
        let server_features = self.server_features();
        let mut motd = self.build_motd(&peer_ip, &free_username, &current_room, &version);
        let client_persistent = features
            .get("persistentRooms")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if self.settings.persistent_rooms && !client_persistent {
            let span = if motd.is_empty() { "" } else { "\n\n" };
            motd = format!(
                "NOTICE: This server uses persistent rooms, which means that the playlist information is stored between playback sessions. If you want to create a room where information is not saved then put -temp at the end of the room name.{}{}",
                span, motd
            );
        }
        self.send(
            id,
            ProtocolMessage::Hello {
                Hello: HelloMessage {
                    username: free_username,
                    password: None,
                    room: Some(RoomInfo {
                        name: current_room,
                        password: None,
                    }),
                    version,
                    realversion: SERVER_VERSION.to_string(),
                    features: Some(server_features),
                    motd: Some(motd),
                },
            },
        );
    }

    fn find_free_username(&self, username: &str) -> String {
        let mut username = truncate_text(username, self.settings.max_username_length);
        let taken: Vec<String> = self
            .watchers
            .values()
            .filter(|w| w.logged || !w.name.is_empty())
            .map(|w| w.name.to_lowercase())
            .collect();
        if taken.contains(&username.to_lowercase()) && username.ends_with('_') {
            let stripped = username.trim_end_matches('_');
            username = if stripped.is_empty() {
                "_".to_string()
            } else {
                stripped.to_string()
            };
        }
        while taken.contains(&username.to_lowercase()) {
            username.push('_');
        }
        username
    }

    pub fn set_watcher_room(&mut self, id: WatcherId, room_name: &str, as_join: bool, now: f64) {
        let room_name = truncate_text(room_name, MAX_ROOM_NAME_LENGTH);
        self.move_watcher(id, &room_name, now);

        let username = self.watchers[&id].name.clone();
        let version = self.watchers[&id].version.clone();
        let features = self.watchers[&id].features.clone();
        let is_ready = self.watcher_ready(id);
        let room_info = RoomInfo {
            name: room_name.clone(),
            password: None,
        };

        if as_join {
            let mut event_extra = HashMap::new();
            event_extra.insert("version".to_string(), Value::String(version));
            event_extra.insert("features".to_string(), features);
            let msg = user_setting_message(
                &username,
                room_info,
                None,
                Some(UserEvent {
                    joined: Some(true),
                    left: None,
                    extra: event_extra,
                }),
            );
            for target in self.broadcast_targets(id) {
                if target != id {
                    self.send_set(target, msg.clone());
                }
            }
        } else {
            let msg = user_setting_message(&username, room_info, None, None);
            for target in self.broadcast_targets(id) {
                self.send_set(target, msg.clone());
            }
        }
        for target in self.broadcast_room_targets(id) {
            self.send_set_ready(target, &username, is_ready, false, None);
        }
        if self.settings.persistent_rooms {
            for target in self.broadcast_targets(id) {
                self.send_list(target, true);
            }
        }

        let (set_by_name, playlist, playlist_index, controllers) = {
            let room = &self.rooms[&room_name];
            let set_by = room
                .set_by
                .and_then(|sb| self.watchers.get(&sb))
                .map(|w| w.name.clone());
            (
                set_by,
                room.playlist.clone(),
                room.playlist_index,
                room.controllers.clone(),
            )
        };
        self.send_set(
            id,
            SetMessage {
                playlist_change: Some(PlaylistChange {
                    user: set_by_name.clone(),
                    files: playlist,
                }),
                ..empty_set()
            },
        );
        self.send_set(
            id,
            SetMessage {
                playlist_index: Some(PlaylistIndexUpdate {
                    user: set_by_name,
                    index: playlist_index,
                }),
                ..empty_set()
            },
        );
        if RoomPasswordProvider::is_controlled_room(&room_name) {
            for controller in controllers {
                let controller_name = self.watchers[&controller].name.clone();
                self.send_controller_auth_status(id, true, &controller_name, &room_name);
            }
        }
    }

    fn move_watcher(&mut self, id: WatcherId, room_name: &str, now: f64) {
        if self.settings.isolate_rooms {
            if let Some(old_room) = self.watchers[&id].room.clone() {
                let username = self.watchers[&id].name.clone();
                let msg = user_setting_message(
                    &username,
                    RoomInfo {
                        name: old_room,
                        password: None,
                    },
                    None,
                    Some(UserEvent {
                        joined: None,
                        left: Some(true),
                        extra: HashMap::new(),
                    }),
                );
                for target in self.broadcast_targets(id) {
                    self.send_set(target, msg.clone());
                }
            }
        }
        self.detach_from_room(id);
        self.ensure_room(room_name, now);
        let persistent = self.rooms[room_name].is_persistent(self.settings.persistent_rooms);
        let has_watchers = !self.rooms[room_name].watchers.is_empty();
        if has_watchers || persistent {
            let pos = self.room_position(room_name, now);
            if let Some(w) = self.watchers.get_mut(&id) {
                w.position = Some(pos);
            }
        }
        self.rooms.get_mut(room_name).unwrap().watchers.push(id);
        self.watcher_set_room(id, Some(room_name.to_string()), now);
        if self.settings.isolate_rooms {
            let file = self.watchers[&id].file.clone();
            self.set_watcher_file(id, file);
        }
    }

    fn detach_from_room(&mut self, id: WatcherId) {
        let Some(old_room_name) = self.watchers[&id].room.clone() else {
            return;
        };
        let persistent = self
            .rooms
            .get(&old_room_name)
            .is_some_and(|r| r.is_persistent(self.settings.persistent_rooms));
        if let Some(room) = self.rooms.get_mut(&old_room_name) {
            room.watchers.retain(|w| *w != id);
            room.controllers.retain(|w| *w != id);
            if room.watchers.is_empty() && !persistent {
                room.position = 0.0;
            }
        }
        self.watcher_set_room(id, None, 0.0);
        self.write_room_to_db(&old_room_name);
        self.delete_room_if_empty(&old_room_name);
    }

    fn ensure_room(&mut self, room_name: &str, now: f64) {
        if !self.rooms.contains_key(room_name) {
            let controlled = RoomPasswordProvider::is_controlled_room(room_name);
            self.rooms.insert(
                room_name.to_string(),
                Room::new(room_name.to_string(), controlled, now),
            );
        }
    }

    fn delete_room_if_empty(&mut self, room_name: &str) {
        let persistent = self.settings.persistent_rooms;
        let should_delete = self.rooms.get(room_name).is_some_and(|room| {
            !room.permanent
                && !(room.is_persistent(persistent) && !room.playlist.is_empty())
                && room.watchers.is_empty()
                && !room.name.is_empty()
        });
        if should_delete {
            self.rooms.remove(room_name);
        }
    }

    fn watcher_set_room(&mut self, id: WatcherId, room: Option<String>, now: f64) {
        if let Some(w) = self.watchers.get_mut(&id) {
            w.room = room.clone();
            w.state_timer_active = room.is_some();
        }
        if let Some(room_name) = room {
            let (paused, position, set_by) = self.room_state_snapshot(&room_name, now);
            self.send_state(id, position, paused, Some(true), set_by, true, now);
        }
    }

    fn remove_watcher(&mut self, id: WatcherId) {
        let Some(room_name) = self.watchers.get(&id).and_then(|w| w.room.clone()) else {
            self.detach_from_room(id);
            return;
        };
        let username = self.watchers[&id].name.clone();
        let msg = user_setting_message(
            &username,
            RoomInfo {
                name: room_name,
                password: None,
            },
            None,
            Some(UserEvent {
                joined: None,
                left: Some(true),
                extra: HashMap::new(),
            }),
        );
        for target in self.broadcast_targets(id) {
            self.send_set(target, msg.clone());
        }
        self.detach_from_room(id);
        if self.settings.persistent_rooms {
            for target in self.broadcast_targets(id) {
                self.send_list(target, true);
            }
        }
    }

    // ---- position / playstate ----

    pub fn watcher_position(&self, id: WatcherId, now: f64) -> Option<f64> {
        let watcher = self.watchers.get(&id)?;
        let position = watcher.position?;
        let playing = watcher
            .room
            .as_deref()
            .and_then(|r| self.rooms.get(r))
            .is_some_and(|r| r.playing);
        let passed = if playing {
            now - watcher.last_updated_on
        } else {
            0.0
        };
        Some(position + passed)
    }

    /// Mirror of `Watcher.__lt__` used by Python's `min()`.
    fn watcher_lt(&self, a: WatcherId, b: WatcherId, now: f64) -> bool {
        let (Some(wa), Some(wb)) = (self.watchers.get(&a), self.watchers.get(&b)) else {
            return false;
        };
        if wa.position.is_none() || !wa.has_file() {
            return false;
        }
        if wb.position.is_none() || !wb.has_file() {
            return true;
        }
        let pa = self.watcher_position(a, now).unwrap_or(0.0);
        let pb = self.watcher_position(b, now).unwrap_or(0.0);
        pa < pb
    }

    fn min_watcher(&self, ids: &[WatcherId], now: f64) -> Option<WatcherId> {
        let mut iter = ids.iter().copied();
        let mut best = iter.next()?;
        for candidate in iter {
            if self.watcher_lt(candidate, best, now) {
                best = candidate;
            }
        }
        Some(best)
    }

    pub fn room_position(&mut self, room_name: &str, now: f64) -> f64 {
        let Some(room) = self.rooms.get(room_name) else {
            return 0.0;
        };
        let age = now - room.last_update;
        let candidates = if room.controlled {
            room.controllers.clone()
        } else {
            room.watchers.clone()
        };
        if !candidates.is_empty() && age > 1.0 {
            if let Some(watcher) = self.min_watcher(&candidates, now) {
                if let Some(pos) = self.watcher_position(watcher, now) {
                    let persistent = self.settings.persistent_rooms;
                    let room = self.rooms.get_mut(room_name).unwrap();
                    room.set_by = Some(watcher);
                    room.position = pos;
                    room.last_update = now;
                    if !room.controlled {
                        room.last_saved_update = now as i64;
                    }
                    let _ = persistent;
                    return pos;
                }
            }
        }
        let room = &self.rooms[room_name];
        room.position + if room.playing { age } else { 0.0 }
    }

    fn room_state_snapshot(&mut self, room_name: &str, now: f64) -> (bool, f64, Option<String>) {
        let position = self.room_position(room_name, now);
        let room = &self.rooms[room_name];
        let set_by = room
            .set_by
            .and_then(|sb| self.watchers.get(&sb))
            .map(|w| w.name.clone());
        (!room.playing, position, set_by)
    }

    fn room_set_paused(&mut self, room_name: &str, paused: bool, set_by: WatcherId) {
        let can_control = self
            .rooms
            .get(room_name)
            .is_some_and(|r| r.can_control(Some(set_by)));
        if !can_control {
            return;
        }
        if let Some(room) = self.rooms.get_mut(room_name) {
            room.playing = !paused;
            room.set_by = Some(set_by);
        }
        self.write_room_to_db(room_name);
    }

    fn room_set_position(&mut self, room_name: &str, position: f64, set_by: WatcherId) {
        let Some(room) = self.rooms.get_mut(room_name) else {
            return;
        };
        if !room.can_control(Some(set_by)) {
            return;
        }
        room.position = position;
        let watchers = room.watchers.clone();
        for watcher_id in watchers {
            if let Some(w) = self.watchers.get_mut(&watcher_id) {
                w.position = Some(position);
            }
            if let Some(room) = self.rooms.get_mut(room_name) {
                room.set_by = Some(set_by);
            }
        }
        self.write_room_to_db(room_name);
    }

    fn write_room_to_db(&mut self, room_name: &str) {
        let persistent = self.settings.persistent_rooms;
        let Some(room) = self.rooms.get(room_name) else {
            return;
        };
        if !room.is_persistent(persistent) {
            return;
        }
        if room.playlist.is_empty() {
            self.db_ops.push(DbOp::Delete {
                name: room.name.clone(),
            });
        } else {
            self.db_ops.push(DbOp::Save {
                name: room.name.clone(),
                playlist: room.playlist.clone(),
                playlist_index: room.playlist_index,
                position: room.position,
                last_saved_update: room.last_saved_update,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn send_state(
        &mut self,
        id: WatcherId,
        position: f64,
        paused: bool,
        do_seek: Option<bool>,
        set_by: Option<String>,
        forced: bool,
        now: f64,
    ) {
        let Some(watcher) = self.watchers.get_mut(&id) else {
            return;
        };
        if watcher.logged {
            let processing_time = if watcher.client_latency_arrival > 0.0 {
                now - watcher.client_latency_arrival
            } else {
                0.0
            };
            let mut ping = PingInfo {
                latency_calculation: Some(now),
                client_latency_calculation: None,
                client_rtt: None,
                server_rtt: Some(watcher.ping.get_rtt()),
            };
            if watcher.client_latency_calc != 0.0 {
                ping.client_latency_calculation =
                    Some(watcher.client_latency_calc + processing_time);
                watcher.client_latency_calc = 0.0;
            }
            if forced {
                watcher.server_ignoring = watcher.server_ignoring.saturating_add(1);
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
                self.effects.push(Effect::Send {
                    target: id,
                    message: ProtocolMessage::State {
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
                    },
                });
            }
        }

        if now - self.watchers[&id].last_updated_on > PROTOCOL_TIMEOUT_SECS {
            self.remove_watcher(id);
            self.effects.push(Effect::Drop { target: id });
        }
    }

    pub fn handle_state(&mut self, id: WatcherId, state: StateMessage, now: f64) {
        if !self.require_logged(id) {
            return;
        }
        let mut position = None;
        let mut paused = None;
        let mut do_seek = None;
        {
            let watcher = self.watchers.get_mut(&id).expect("watcher exists");
            if let Some(ignore) = state.ignoring_on_the_fly.as_ref() {
                if let Some(server) = ignore.server {
                    if watcher.server_ignoring == server {
                        watcher.server_ignoring = 0;
                    }
                }
                if let Some(client) = ignore.client {
                    watcher.client_ignoring = client;
                }
            }
            if let Some(ps) = state.playstate.as_ref() {
                position = Some(ps.position);
                paused = Some(ps.paused);
                do_seek = ps.do_seek;
            }
            if let Some(ping) = state.ping.as_ref() {
                let latency = ping.latency_calculation.unwrap_or(0.0);
                let client_rtt = ping.client_rtt.unwrap_or(0.0);
                watcher.client_latency_calc = ping.client_latency_calculation.unwrap_or(0.0);
                watcher.client_latency_arrival = now;
                watcher.ping.receive_message(latency, client_rtt);
            }
        }
        if self.watchers[&id].server_ignoring != 0 {
            return;
        }
        let Some(room_name) = self.watchers[&id].room.clone() else {
            return;
        };
        let message_age = self.watchers[&id].ping.get_last_forward_delay();
        let room_paused = !self.rooms[&room_name].playing;
        let pause_changed = paused.is_some_and(|p| room_paused != p);
        self.watchers.get_mut(&id).unwrap().last_updated_on = now;
        if pause_changed {
            self.room_set_paused(&room_name, paused.unwrap(), id);
        }
        if let Some(mut pos) = position {
            if !paused.unwrap_or(false) {
                pos += message_age;
            }
            self.watchers.get_mut(&id).unwrap().position = Some(pos);
        }
        if do_seek.unwrap_or(false) || pause_changed {
            self.force_position_update(id, do_seek, paused.unwrap_or(false), now);
        }
    }

    fn force_position_update(
        &mut self,
        id: WatcherId,
        do_seek: Option<bool>,
        watcher_pause_state: bool,
        now: f64,
    ) {
        let Some(room_name) = self.watchers[&id].room.clone() else {
            return;
        };
        if self.rooms[&room_name].can_control(Some(id)) {
            let paused = !self.rooms[&room_name].playing;
            let position = self.watcher_position(id, now).unwrap_or(0.0);
            let set_by = self.watchers[&id].name.clone();
            self.room_set_position(&room_name, position, id);
            for target in self.room_watchers(&room_name) {
                self.send_state(
                    target,
                    position,
                    paused,
                    do_seek,
                    Some(set_by.clone()),
                    true,
                    now,
                );
            }
        } else {
            // Mirrors upstream's 1.2.x backwards-compatibility double forced State.
            let position = self.room_position(&room_name, now);
            let set_by_name = self.watchers[&id].name.clone();
            self.send_state(
                id,
                position,
                watcher_pause_state,
                Some(false),
                Some(set_by_name),
                true,
                now,
            );
            let position = self.room_position(&room_name, now);
            let (paused, _, set_by) = self.room_state_snapshot(&room_name, now);
            self.send_state(id, position, paused, Some(true), set_by, true, now);
        }
    }

    /// Periodic 1s tick mirroring each watcher's `LoopingCall(_askForStateUpdate)`.
    pub fn tick(&mut self, now: f64) {
        let ids: Vec<WatcherId> = self
            .watchers
            .iter()
            .filter(|(_, w)| {
                w.state_timer_active
                    && w.room.is_some()
                    && now - w.connected_at >= WATCHER_STATE_TIMER_START_DELAY_SECS
            })
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            let Some(room_name) = self.watchers.get(&id).and_then(|w| w.room.clone()) else {
                continue;
            };
            if !self.rooms.contains_key(&room_name) {
                continue;
            }
            let (paused, position, set_by) = self.room_state_snapshot(&room_name, now);
            self.send_state(id, position, paused, Some(false), set_by, false, now);
        }
    }

    // ---- Set handlers ----

    pub fn handle_set(&mut self, id: WatcherId, set: SetMessage, now: f64) {
        if !self.require_logged(id) {
            return;
        }
        if let Some(room) = set.room {
            self.set_watcher_room(id, &room.name, false, now);
        }
        if let Some(file) = set.file {
            self.set_watcher_file(id, Some(file));
        }
        if let Some(auth) = set.controller_auth {
            self.auth_room_controller(id, auth.password.as_deref(), auth.room.as_deref());
        }
        if let Some(ready) = set.ready {
            let is_ready = ready.is_ready.unwrap_or(false);
            let manually_initiated = ready.manually_initiated.unwrap_or(false);
            self.set_ready(id, is_ready, manually_initiated, ready.username.as_deref());
        }
        if let Some(change) = set.playlist_change {
            self.set_playlist(id, change.files);
        }
        if let Some(index) = set.playlist_index {
            self.set_playlist_index(id, index.index);
        }
        if let Some(features) = set.features {
            if features.is_object() {
                self.watchers.get_mut(&id).unwrap().features = features.clone();
                self.send_set(
                    id,
                    SetMessage {
                        features: Some(features),
                        ..empty_set()
                    },
                );
            }
        }
    }

    fn set_watcher_file(&mut self, id: WatcherId, file: Option<FileInfo>) {
        let file = file.map(|mut f| {
            if let Some(name) = f.name.take() {
                f.name = Some(truncate_text(&name, MAX_FILENAME_LENGTH));
            }
            f
        });
        if let Some(w) = self.watchers.get_mut(&id) {
            w.file = file;
        }
        if !self.watchers[&id].has_file() {
            return;
        }
        let username = self.watchers[&id].name.clone();
        let Some(room_name) = self.watchers[&id].room.clone() else {
            return;
        };
        let file = self.watchers[&id].file.clone();
        let msg = user_setting_message(
            &username,
            RoomInfo {
                name: room_name,
                password: None,
            },
            file,
            None,
        );
        for target in self.broadcast_targets(id) {
            self.send_set(target, msg.clone());
        }
    }

    fn auth_room_controller(&mut self, id: WatcherId, password: Option<&str>, room: Option<&str>) {
        let Some(current_room) = self.watchers[&id].room.clone() else {
            return;
        };
        let room_name = room.unwrap_or(&current_room).to_string();
        let password = password.unwrap_or_default();
        let username = self.watchers[&id].name.clone();
        match RoomPasswordProvider::check(&room_name, password, &self.settings.salt) {
            Ok(success) => {
                if success {
                    if let Some(r) = self.rooms.get_mut(&current_room) {
                        if !r.controllers.contains(&id) {
                            r.controllers.push(id);
                        }
                    }
                }
                for target in self.broadcast_targets(id) {
                    self.send_controller_auth_status(target, success, &username, &current_room);
                }
            }
            Err(ControllerAuthError::NotControlledRoom) => {
                let new_name = RoomPasswordProvider::controlled_room_name(
                    &room_name,
                    password,
                    &self.settings.salt,
                );
                self.send_set(
                    id,
                    SetMessage {
                        new_controlled_room: Some(NewControlledRoom {
                            password: Some(password.to_string()),
                            room_name: Some(new_name),
                        }),
                        ..empty_set()
                    },
                );
            }
            Err(ControllerAuthError::InvalidPassword) => {
                for target in self.broadcast_room_targets(id) {
                    self.send_controller_auth_status(target, false, &username, &current_room);
                }
            }
        }
    }

    fn send_controller_auth_status(
        &mut self,
        target: WatcherId,
        success: bool,
        username: &str,
        room: &str,
    ) {
        self.send_set(
            target,
            SetMessage {
                controller_auth: Some(ControllerAuth {
                    user: Some(username.to_string()),
                    room: Some(room.to_string()),
                    success: Some(success),
                    password: None,
                }),
                ..empty_set()
            },
        );
    }

    fn watcher_ready(&self, id: WatcherId) -> Option<bool> {
        if self.settings.disable_ready {
            None
        } else {
            self.watchers.get(&id).and_then(|w| w.ready)
        }
    }

    fn set_ready(
        &mut self,
        id: WatcherId,
        is_ready: bool,
        manually_initiated: bool,
        username: Option<&str>,
    ) {
        let self_name = self.watchers[&id].name.clone();
        let Some(room_name) = self.watchers[&id].room.clone() else {
            return;
        };
        if let Some(target_name) = username.filter(|name| *name != self_name) {
            if !self.rooms[&room_name].can_control(Some(id)) {
                return;
            }
            let target = self
                .room_watchers(&room_name)
                .into_iter()
                .find(|w| self.watchers[w].name == target_name);
            let Some(target) = target else {
                return;
            };
            self.watchers.get_mut(&target).unwrap().ready = Some(is_ready);
            let effective = self.watcher_ready(target);
            for receiver in self.broadcast_room_targets(id) {
                self.send_set_ready(
                    receiver,
                    target_name,
                    effective,
                    manually_initiated,
                    Some(&self_name),
                );
            }
            let text = if is_ready {
                format!("I have set {} as ready.", target_name)
            } else {
                format!("I have set {} as not ready.", target_name)
            };
            for receiver in self.broadcast_room_targets(id) {
                self.send_chat_message(receiver, &self_name, &text, Some("setOthersReadiness"));
            }
        } else {
            self.watchers.get_mut(&id).unwrap().ready = Some(is_ready);
            let effective = self.watcher_ready(id);
            for receiver in self.broadcast_room_targets(id) {
                self.send_set_ready(receiver, &self_name, effective, manually_initiated, None);
            }
        }
    }

    fn send_set_ready(
        &mut self,
        target: WatcherId,
        username: &str,
        is_ready: Option<bool>,
        manually_initiated: bool,
        set_by: Option<&str>,
    ) {
        self.send_set(
            target,
            SetMessage {
                ready: Some(ReadyState {
                    username: Some(username.to_string()),
                    is_ready,
                    manually_initiated: Some(manually_initiated),
                    set_by: set_by.map(str::to_string),
                }),
                ..empty_set()
            },
        );
    }

    fn set_playlist(&mut self, id: WatcherId, files: Vec<String>) {
        let Some(room_name) = self.watchers[&id].room.clone() else {
            return;
        };
        let username = self.watchers[&id].name.clone();
        if self.rooms[&room_name].can_control(Some(id)) && playlist_is_valid(&files) {
            let controlled = self.rooms[&room_name].controlled;
            {
                let room = self.rooms.get_mut(&room_name).unwrap();
                room.playlist = files.clone();
            }
            if !controlled {
                self.write_room_to_db(&room_name);
            }
            for target in self.room_watchers(&room_name) {
                self.send_set(
                    target,
                    SetMessage {
                        playlist_change: Some(PlaylistChange {
                            user: Some(username.clone()),
                            files: files.clone(),
                        }),
                        ..empty_set()
                    },
                );
            }
        } else {
            let (playlist, index) = {
                let room = &self.rooms[&room_name];
                (room.playlist.clone(), room.playlist_index)
            };
            self.send_set(
                id,
                SetMessage {
                    playlist_change: Some(PlaylistChange {
                        user: Some(room_name.clone()),
                        files: playlist,
                    }),
                    ..empty_set()
                },
            );
            self.send_set(
                id,
                SetMessage {
                    playlist_index: Some(PlaylistIndexUpdate {
                        user: Some(room_name),
                        index,
                    }),
                    ..empty_set()
                },
            );
        }
    }

    fn set_playlist_index(&mut self, id: WatcherId, index: Option<usize>) {
        let Some(room_name) = self.watchers[&id].room.clone() else {
            return;
        };
        let username = self.watchers[&id].name.clone();
        if self.rooms[&room_name].can_control(Some(id)) {
            let controlled = self.rooms[&room_name].controlled;
            self.rooms.get_mut(&room_name).unwrap().playlist_index = index;
            if !controlled {
                self.write_room_to_db(&room_name);
            }
            for target in self.room_watchers(&room_name) {
                self.send_set(
                    target,
                    SetMessage {
                        playlist_index: Some(PlaylistIndexUpdate {
                            user: Some(username.clone()),
                            index,
                        }),
                        ..empty_set()
                    },
                );
            }
        } else {
            let current = self.rooms[&room_name].playlist_index;
            self.send_set(
                id,
                SetMessage {
                    playlist_index: Some(PlaylistIndexUpdate {
                        user: Some(room_name),
                        index: current,
                    }),
                    ..empty_set()
                },
            );
        }
    }

    // ---- Chat / List ----

    pub fn handle_chat(&mut self, id: WatcherId, message: String) {
        if !self.require_logged(id) {
            return;
        }
        if self.settings.disable_chat {
            return;
        }
        let message = truncate_text(&message, self.settings.max_chat_message_length);
        let username = self.watchers[&id].name.clone();
        for target in self.broadcast_room_targets(id) {
            self.send_chat_message(target, &username, &message, None);
        }
    }

    fn send_chat_message(
        &mut self,
        target: WatcherId,
        username: &str,
        message: &str,
        skip_if_supports: Option<&str>,
    ) {
        let Some(watcher) = self.watchers.get(&target) else {
            return;
        };
        if !version_ge(&watcher.version, CHAT_MIN_VERSION) {
            return;
        }
        if skip_if_supports.is_some_and(|feature| watcher.supports_feature(feature)) {
            return;
        }
        self.send(
            target,
            ProtocolMessage::Chat {
                Chat: syncplay_core::network::messages::ChatMessage::Entry {
                    username: username.to_string(),
                    message: message.to_string(),
                },
            },
        );
    }

    pub fn handle_list(&mut self, id: WatcherId) {
        if !self.require_logged(id) {
            return;
        }
        self.send_list(id, false);
    }

    fn send_list(&mut self, target: WatcherId, to_gui_only: bool) {
        let Some(requester) = self.watchers.get(&target) else {
            return;
        };
        if to_gui_only && requester.is_gui_user() {
            match requester.features.get("uiMode").and_then(Value::as_str) {
                Some(mode) if mode == CONSOLE_UI_MODE => return,
                None => return,
                _ => {}
            }
        }
        let mut list: HashMap<String, HashMap<String, UserInfo>> = HashMap::new();
        for watcher_id in self.broadcast_targets(target) {
            let watcher = &self.watchers[&watcher_id];
            let Some(room_name) = watcher.room.clone() else {
                continue;
            };
            let controlled_room = RoomPasswordProvider::is_controlled_room(&room_name);
            let is_controller = controlled_room
                && self
                    .rooms
                    .get(&room_name)
                    .is_some_and(|r| r.can_control(Some(watcher_id)));
            list.entry(room_name).or_default().insert(
                watcher.name.clone(),
                UserInfo {
                    file: Some(watcher.file.clone().unwrap_or(FileInfo {
                        name: None,
                        size: None,
                        duration: None,
                    })),
                    controller: Some(is_controller),
                    is_ready: self.watcher_ready(watcher_id),
                    features: Some(watcher.features.clone()),
                },
            );
        }
        if requester.is_gui_user() {
            let persistent = self.settings.persistent_rooms;
            let empty_rooms: Vec<String> = self
                .rooms
                .values()
                .filter(|r| r.watchers.is_empty() && r.is_persistent(persistent))
                .map(|r| r.name.clone())
                .collect();
            for (idx, room_name) in empty_rooms.into_iter().enumerate() {
                list.entry(room_name).or_default().insert(
                    " ".repeat(idx + 1),
                    UserInfo {
                        file: Some(FileInfo {
                            name: None,
                            size: None,
                            duration: None,
                        }),
                        controller: Some(false),
                        is_ready: Some(true),
                        features: Some(Value::Array(Vec::new())),
                    },
                );
            }
        }
        self.send(target, ProtocolMessage::List { List: Some(list) });
    }

    // ---- TLS / stats ----

    pub fn handle_tls(&mut self, id: WatcherId, allow: bool) {
        self.send(
            id,
            ProtocolMessage::TLS {
                TLS: syncplay_core::network::messages::TLSMessage {
                    start_tls: Some(if allow { "true" } else { "false" }.to_string()),
                },
            },
        );
        if allow {
            self.effects.push(Effect::StartTls { target: id });
        }
    }

    pub fn client_versions_snapshot(&self) -> Vec<String> {
        self.watchers
            .values()
            .filter(|w| w.logged && w.room.is_some())
            .map(|w| w.version.clone())
            .collect()
    }

    fn require_logged(&mut self, id: WatcherId) -> bool {
        if self.watchers.get(&id).is_some_and(|w| w.logged) {
            true
        } else {
            self.drop_with_error(
                id,
                "You must be known to server before sending this command",
            );
            false
        }
    }
}

fn empty_set() -> SetMessage {
    SetMessage {
        room: None,
        file: None,
        user: None,
        ready: None,
        playlist_index: None,
        playlist_change: None,
        controller_auth: None,
        new_controlled_room: None,
        features: None,
    }
}

fn user_setting_message(
    username: &str,
    room: RoomInfo,
    file: Option<FileInfo>,
    event: Option<UserEvent>,
) -> SetMessage {
    let mut users = HashMap::new();
    users.insert(
        username.to_string(),
        UserUpdate {
            room: Some(room),
            file,
            event,
            controller: None,
            is_ready: None,
            features: None,
        },
    );
    SetMessage {
        user: Some(users),
        ..empty_set()
    }
}

/// Minimal `string.Template.substitute` for `$version`, `$userIp`, `$username`, `$room`.
fn substitute_template(
    template: &str,
    user_ip: &str,
    username: &str,
    room: &str,
) -> Result<String, ()> {
    let mut out = String::with_capacity(template.len());
    let chars: Vec<char> = template.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '$' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        if i + 1 >= chars.len() {
            return Err(());
        }
        if chars[i + 1] == '$' {
            out.push('$');
            i += 2;
            continue;
        }
        let (key, next) = if chars[i + 1] == '{' {
            let end = chars[i + 2..]
                .iter()
                .position(|c| *c == '}')
                .map(|p| i + 2 + p)
                .ok_or(())?;
            let key: String = chars[i + 2..end].iter().collect();
            if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return Err(());
            }
            (key, end + 1)
        } else {
            let mut end = i + 1;
            while end < chars.len() && (chars[end].is_ascii_alphanumeric() || chars[end] == '_') {
                end += 1;
            }
            if end == i + 1 || chars[i + 1].is_ascii_digit() {
                return Err(());
            }
            (chars[i + 1..end].iter().collect(), end)
        };
        let value = match key.as_str() {
            "version" => SERVER_VERSION,
            "userIp" => user_ip,
            "username" => username,
            "room" => room,
            _ => return Err(()),
        };
        out.push_str(value);
        i = next;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello(username: &str, room: &str) -> HelloMessage {
        HelloMessage {
            username: username.to_string(),
            password: None,
            room: Some(RoomInfo {
                name: room.to_string(),
                password: None,
            }),
            version: "1.7.5".to_string(),
            realversion: "1.7.5".to_string(),
            features: Some(
                json!({"uiMode": "GUI", "sharedPlaylists": true, "readiness": true, "chat": true, "setOthersReadiness": true}),
            ),
            motd: None,
        }
    }

    fn state_msg(
        position: f64,
        paused: bool,
        do_seek: Option<bool>,
        server_ign: Option<u32>,
    ) -> StateMessage {
        StateMessage {
            playstate: Some(PlayState {
                position,
                paused,
                do_seek,
                set_by: None,
            }),
            ping: Some(PingInfo {
                latency_calculation: None,
                client_latency_calculation: Some(1.0),
                client_rtt: Some(0.01),
                server_rtt: None,
            }),
            ignoring_on_the_fly: server_ign.map(|server| IgnoringInfo {
                server: Some(server),
                client: None,
            }),
        }
    }

    fn drain(state: &mut ServerState) -> Vec<Effect> {
        state.take_effects()
    }

    fn states_for(effects: &[Effect], target: WatcherId) -> Vec<(bool, Option<bool>, Option<u32>)> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::Send {
                    target: t,
                    message: ProtocolMessage::State { State },
                } if *t == target => Some((
                    State.playstate.as_ref().unwrap().paused,
                    State.playstate.as_ref().unwrap().do_seek,
                    State.ignoring_on_the_fly.as_ref().and_then(|i| i.server),
                )),
                _ => None,
            })
            .collect()
    }

    fn join(state: &mut ServerState, name: &str, room: &str, now: f64) -> WatcherId {
        let id = state.add_connection("127.0.0.1".to_string(), now);
        state.handle_hello(id, hello(name, room), now);
        drain(state);
        id
    }

    #[test]
    fn hello_sends_playlist_then_hello_and_first_state_arrives_on_tick() {
        let mut state = ServerState::new(ServerSettings::default(), vec![], 100.0);
        let id = state.add_connection("127.0.0.1".to_string(), 100.0);
        state.handle_hello(id, hello("alice", "room"), 100.0);
        let effects = drain(&mut state);
        let kinds: Vec<&str> = effects
            .iter()
            .filter_map(|e| match e {
                Effect::Send { message, .. } => Some(match message {
                    ProtocolMessage::Set { Set } if Set.playlist_change.is_some() => "playlist",
                    ProtocolMessage::Set { Set } if Set.playlist_index.is_some() => "index",
                    ProtocolMessage::Set { .. } => "set",
                    ProtocolMessage::State { .. } => "state",
                    ProtocolMessage::Hello { .. } => "hello",
                    _ => "other",
                }),
                _ => None,
            })
            .collect();
        // Upstream `Watcher.sendState` skips sending while `isLogged()` is still
        // false during `addWatcher`, so the first State arrives on the 1s tick.
        assert_eq!(kinds, vec!["set", "playlist", "index", "hello"]);

        state.tick(101.0);
        assert_eq!(states_for(&drain(&mut state), id).len(), 1);
    }

    #[test]
    fn duplicate_usernames_get_underscore_suffix() {
        let mut state = ServerState::new(ServerSettings::default(), vec![], 100.0);
        let a = join(&mut state, "alice", "room", 100.0);
        let b = join(&mut state, "Alice", "room", 100.0);
        assert_eq!(state.watchers[&a].name, "alice");
        assert_eq!(state.watchers[&b].name, "Alice_");
    }

    #[test]
    fn pause_change_broadcasts_forced_state_and_ignores_until_echoed() {
        let mut state = ServerState::new(ServerSettings::default(), vec![], 100.0);
        let a = join(&mut state, "alice", "room", 100.0);
        let b = join(&mut state, "bob", "room", 100.0);

        // Alice unpauses -> forced State to both with server=1.
        state.handle_state(a, state_msg(10.0, false, None, None), 100.0);
        let effects = drain(&mut state);
        assert!(state.rooms["room"].playing);
        assert_eq!(states_for(&effects, a), vec![(false, None, Some(1))]);
        assert_eq!(states_for(&effects, b), vec![(false, None, Some(1))]);

        // Before echoing server=1, Alice's stale paused=true State is ignored.
        state.handle_state(a, state_msg(10.0, true, None, None), 100.1);
        assert!(drain(&mut state).is_empty());
        assert!(state.rooms["room"].playing);

        // Echoing server=1 clears the guard and applies the State.
        state.handle_state(a, state_msg(10.0, false, None, Some(1)), 100.2);
        assert_eq!(state.watchers[&a].server_ignoring, 0);
        drain(&mut state);
        state.handle_state(a, state_msg(10.0, true, None, None), 100.3);
        assert!(!state.rooms["room"].playing);
    }

    #[test]
    fn periodic_state_suppressed_while_server_ignoring_outstanding() {
        let mut state = ServerState::new(ServerSettings::default(), vec![], 100.0);
        let a = join(&mut state, "alice", "room", 100.0);
        state.handle_state(a, state_msg(5.0, false, None, None), 100.0);
        drain(&mut state);
        assert_eq!(state.watchers[&a].server_ignoring, 1);

        state.tick(101.0);
        assert!(states_for(&drain(&mut state), a).is_empty());

        state.handle_state(a, state_msg(6.0, false, None, Some(1)), 101.1);
        drain(&mut state);
        state.tick(102.0);
        assert_eq!(states_for(&drain(&mut state), a).len(), 1);
    }

    #[test]
    fn timed_out_watcher_is_dropped_on_tick() {
        let mut state = ServerState::new(ServerSettings::default(), vec![], 100.0);
        let a = join(&mut state, "alice", "room", 100.0);
        state.tick(100.0 + PROTOCOL_TIMEOUT_SECS + 1.0);
        let effects = drain(&mut state);
        assert!(effects
            .iter()
            .any(|e| matches!(e, Effect::Drop { target } if *target == a)));
    }

    #[test]
    fn controlled_room_rejects_non_controller_and_sends_double_forced_state() {
        let mut state = ServerState::new(ServerSettings::default(), vec![], 100.0);
        let room = RoomPasswordProvider::controlled_room_name("r", "AB-123-456", "SALT");
        let owner = join(&mut state, "owner", &room, 100.0);
        let guest = join(&mut state, "guest", &room, 100.0);

        state.handle_set(
            owner,
            SetMessage {
                controller_auth: Some(ControllerAuth {
                    room: Some(room.clone()),
                    password: Some("AB-123-456".to_string()),
                    user: None,
                    success: None,
                }),
                ..empty_set()
            },
            100.0,
        );
        drain(&mut state);
        assert!(state.rooms[&room].can_control(Some(owner)));
        assert!(!state.rooms[&room].can_control(Some(guest)));

        // Non-controller pause attempt does not change room state, and gets two forced States.
        state.handle_state(guest, state_msg(1.0, false, None, None), 100.5);
        let effects = drain(&mut state);
        assert!(!state.rooms[&room].playing);
        assert_eq!(states_for(&effects, guest).len(), 2);
        assert!(states_for(&effects, owner).is_empty());
    }

    #[test]
    fn non_controller_playlist_change_is_corrected_privately() {
        let mut state = ServerState::new(ServerSettings::default(), vec![], 100.0);
        let room = RoomPasswordProvider::controlled_room_name("r", "AB-123-456", "SALT");
        let owner = join(&mut state, "owner", &room, 100.0);
        let guest = join(&mut state, "guest", &room, 100.0);
        state.handle_set(
            owner,
            SetMessage {
                controller_auth: Some(ControllerAuth {
                    room: Some(room.clone()),
                    password: Some("AB-123-456".to_string()),
                    user: None,
                    success: None,
                }),
                ..empty_set()
            },
            100.0,
        );
        drain(&mut state);

        state.handle_set(
            guest,
            SetMessage {
                playlist_change: Some(PlaylistChange {
                    user: None,
                    files: vec!["x.mkv".to_string()],
                }),
                ..empty_set()
            },
            100.0,
        );
        let effects = drain(&mut state);
        assert!(state.rooms[&room].playlist.is_empty());
        assert!(effects.iter().all(|e| match e {
            Effect::Send { target, .. } => *target == guest,
            _ => true,
        }));
    }

    #[test]
    fn password_protected_server_rejects_wrong_password() {
        let settings = ServerSettings {
            password_md5: Some(crate::util::md5_hex("secret")),
            ..Default::default()
        };
        let mut state = ServerState::new(settings, vec![], 100.0);
        let id = state.add_connection("127.0.0.1".to_string(), 100.0);
        state.handle_hello(id, hello("alice", "room"), 100.0);
        let effects = drain(&mut state);
        assert!(effects.iter().any(|e| matches!(
            e,
            Effect::Send { message: ProtocolMessage::Error { Error }, .. } if Error.message == "Password required"
        )));
        assert!(effects.iter().any(|e| matches!(e, Effect::Drop { .. })));
    }

    #[test]
    fn persistent_rooms_emit_db_ops_and_skip_temp_rooms() {
        let settings = ServerSettings {
            persistent_rooms: true,
            ..Default::default()
        };
        let mut state = ServerState::new(settings, vec![], 100.0);
        let a = join(&mut state, "alice", "saved", 100.0);
        let t = join(&mut state, "bob", "scratch-temp", 100.0);
        state.take_db_ops();

        for id in [a, t] {
            state.handle_set(
                id,
                SetMessage {
                    playlist_change: Some(PlaylistChange {
                        user: None,
                        files: vec!["ep1.mkv".to_string()],
                    }),
                    ..empty_set()
                },
                100.0,
            );
        }
        let ops = state.take_db_ops();
        assert_eq!(
            ops,
            vec![DbOp::Save {
                name: "saved".to_string(),
                playlist: vec!["ep1.mkv".to_string()],
                playlist_index: None,
                position: 0.0,
                last_saved_update: 0,
            }]
        );
    }

    #[test]
    fn list_includes_dummy_entries_for_empty_persistent_rooms() {
        let settings = ServerSettings {
            persistent_rooms: true,
            ..Default::default()
        };
        let persisted = vec![PersistedRoom {
            name: "empty".to_string(),
            playlist: vec!["a.mkv".to_string()],
            playlist_index: Some(0),
            position: 0.0,
            last_saved_update: 0,
        }];
        let mut state = ServerState::new(settings, persisted, 100.0);
        let a = join(&mut state, "alice", "room", 100.0);
        state.handle_list(a);
        let effects = drain(&mut state);
        let list = effects
            .iter()
            .find_map(|e| match e {
                Effect::Send {
                    message: ProtocolMessage::List { List: Some(list) },
                    ..
                } => Some(list),
                _ => None,
            })
            .expect("list response");
        assert!(list["room"].contains_key("alice"));
        assert!(list["empty"].contains_key(" "));
    }

    #[test]
    fn chat_is_truncated_and_gated_by_client_version() {
        let mut state = ServerState::new(ServerSettings::default(), vec![], 100.0);
        let a = join(&mut state, "alice", "room", 100.0);
        let old_id = state.add_connection("127.0.0.1".to_string(), 100.0);
        let mut old_hello = hello("old", "room");
        old_hello.version = "1.4.0".to_string();
        old_hello.realversion = String::new();
        state.handle_hello(old_id, old_hello, 100.0);
        drain(&mut state);

        state.handle_chat(a, "x".repeat(500));
        let effects = drain(&mut state);
        let chats: Vec<(WatcherId, usize)> = effects
            .iter()
            .filter_map(|e| match e {
                Effect::Send {
                    target,
                    message: ProtocolMessage::Chat { Chat },
                } => {
                    let msg = match Chat {
                        syncplay_core::network::messages::ChatMessage::Entry {
                            message, ..
                        } => message,
                        syncplay_core::network::messages::ChatMessage::Text(t) => t,
                    };
                    Some((*target, msg.chars().count()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(chats, vec![(a, MAX_CHAT_MESSAGE_LENGTH)]);
    }

    #[test]
    fn motd_substitutes_variables_and_flags_bad_placeholders() {
        let settings = ServerSettings {
            motd_template: Some("Hi $username in ${room} ($$)".to_string()),
            ..Default::default()
        };
        let mut state = ServerState::new(settings, vec![], 100.0);
        let a = join(&mut state, "alice", "room", 100.0);
        state.handle_list(a);
        let motd = state.build_motd("1.2.3.4", "alice", "room", "1.7.7");
        assert_eq!(motd, "Hi alice in room ($)");
        let _ = a;

        let bad = ServerSettings {
            motd_template: Some("100$".to_string()),
            ..Default::default()
        };
        let bad_state = ServerState::new(bad, vec![], 100.0);
        assert!(bad_state
            .build_motd("1.2.3.4", "a", "r", "1.7.7")
            .contains("unescaped placeholders"));
    }
}
