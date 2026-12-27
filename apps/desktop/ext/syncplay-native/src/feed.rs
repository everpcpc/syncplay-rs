//! Each field has its own revision, so a stalled renderer can catch up without
//! retaining every player tick. Chat is a bounded log with the same cursor.
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use syncplay_core::utils::parse_controlled_room_input;
use tokio::sync::watch;

#[derive(Default)]
struct State {
    seq: u32,
    fields: BTreeMap<&'static str, (u32, Value)>,
    messages: VecDeque<(u32, Value)>,
}

fn redact_config(mut config: Value, external: bool) -> Value {
    let strip = |server: &mut Value| {
        let saved = server["password"].is_string();
        server.as_object_mut().unwrap().remove("password");
        server["saved"] = json!(saved);
    };
    strip(&mut config["server"]);
    for server in config["recent_servers"].as_array_mut().unwrap() {
        strip(server);
    }
    let user = &mut config["user"];
    for room in user["room_list"].as_array_mut().unwrap() {
        *room = json!(parse_controlled_room_input(room.as_str().unwrap_or_default()).0);
    }
    user["default_room"] =
        json!(parse_controlled_room_input(user["default_room"].as_str().unwrap_or_default()).0);
    if external {
        config["player"]["player_arguments"] = json!([]);
    }
    config
}

impl State {
    fn put(&mut self, key: &'static str, value: Value) {
        self.fields.insert(key, (self.seq, value));
    }
    fn apply(&mut self, name: &str, data: Value, external: bool) {
        self.seq += 1;
        match name {
            "config-updated" => self.put("config", redact_config(data, external)),
            "connection-status-changed" => {
                if data["connected"] == false {
                    self.put("users", json!([]));
                    self.put("rooms", json!([]));
                    self.put("playlist", json!({"items": [], "current_index": null}));
                    self.put(
                        "features",
                        json!({"managedRooms": false, "persistentRooms": false}),
                    );
                    self.put("player", json!({}));
                }
                self.put("connection", data);
                self.put("offset", Value::Null);
                self.put("rtt", Value::Null);
            }
            "user-list-updated" => {
                if let Some(list) = data.get("rooms") {
                    self.put("rooms", list.clone());
                }
                self.put("users", data["users"].clone());
            }
            "chat-message-received" => {
                if self.messages.len() == 1000 {
                    self.messages.pop_front();
                }
                self.messages.push_back((self.seq, data));
            }
            "player-state-changed" => {
                if data["filename"].is_null() {
                    self.put("offset", Value::Null);
                }
                self.put("player", data);
            }
            "tls-status-changed" => self.put("tls", data["status"].clone()),
            "server-features-updated" => self.put("features", data),
            "playlist-updated" => self.put("playlist", data),
            "sync-offset-updated" => self.put("offset", data["offsetSeconds"].clone()),
            "ping-updated" => self.put("rtt", data["rttMs"].clone()),
            "media-index-updated" => self.put("index", data["timestamp"].clone()),
            "media-index-refreshing" => self.put("refreshing", data["refreshing"].clone()),
            "players" => self.put("players", data),
            _ => {}
        }
    }
    fn batch(&self, cursor: u32) -> Value {
        let mut out = json!({"cursor":self.seq});
        for (name, (seq, data)) in &self.fields {
            if *seq > cursor {
                out[*name] = data.clone();
            }
        }
        let messages: Vec<_> = self
            .messages
            .iter()
            .filter(|(seq, _)| *seq > cursor)
            .map(|(_, v)| v)
            .collect();
        if !messages.is_empty() {
            out["messages"] = json!(messages);
        }
        out
    }
}

pub struct Feed {
    state: std::sync::Mutex<State>,
    rev: watch::Sender<u32>,
}
impl Feed {
    pub fn new() -> Self {
        Self {
            state: Default::default(),
            rev: watch::channel(0).0,
        }
    }
    pub fn emit(&self, name: &str, data: Value, external: bool) {
        let mut s = self.state.lock().unwrap();
        s.apply(name, data, external);
        self.rev.send_replace(s.seq);
    }
    pub fn read(&self, cursor: u32) -> Value {
        self.state.lock().unwrap().batch(cursor)
    }
    pub async fn next(&self, cursor: u32) -> Value {
        let mut rx = self.rev.subscribe();
        let _ = rx.wait_for(|r| *r != cursor).await;
        self.read(cursor)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn stalled_reader_catches_up_and_keeps_room_list() {
        let feed = Feed::new();
        feed.emit(
            "user-list-updated",
            json!({"users":[],"rooms":["a"]}),
            false,
        );
        for i in 0..1100 {
            feed.emit("chat-message-received", json!(i), false);
            feed.emit("ping-updated", json!({"rttMs":i}), false);
        }
        feed.emit("user-list-updated", json!({"users":[1]}), false);
        let batch = feed.next(0).await;
        assert_eq!(batch["messages"].as_array().unwrap().len(), 1000);
        assert_eq!(batch["messages"][0], 100);
        assert_eq!(batch["rtt"], 1099);
        assert_eq!(batch["rooms"], json!(["a"]));
        feed.emit(
            "connection-status-changed",
            json!({"connected":false}),
            false,
        );
        let delta = feed.next(batch["cursor"].as_u64().unwrap() as u32).await;
        assert!(delta.get("messages").is_none());
        assert!(delta["rtt"].is_null());
        assert_eq!(delta["rooms"], json!([]));
        assert_eq!(delta["playlist"]["items"], json!([]));
    }
    #[test]
    fn secrets_stay_native() {
        let mut c = syncplay_core::config::SyncplayConfig::default();
        c.server.password = Some("secret".into());
        c.recent_servers.push(c.server.clone());
        c.user.default_room = "+room:95D00F6E447B:AJ-107-331".into();
        c.user.room_list.push(c.user.default_room.clone());
        c.player.player_arguments.push("secret".into());
        let view = redact_config(json!(c), true).to_string();
        assert!(!view.contains("secret") && !view.contains("AJ-107"));
    }
}
