use super::{Desktop, bookmarks, cli};
use serde::Deserialize;
use serde_json::{Value, json};
use syncplay_core::{
    commands::{chat, config, connection, player, playlist, room},
    config::{ServerConfig, SyncplayConfig},
    player::detection::{player_path_resolves, resolve_player_executable},
    utils::parse_controlled_room_input,
};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Action {
    Connect {
        address: String,
        username: String,
        room: String,
        password: Option<String>,
    },
    AutoConnect,
    Disconnect,
    Chat {
        text: String,
    },
    Ready {
        ready: bool,
    },
    Join {
        room: String,
    },
    Manage {
        room: String,
    },
    Authenticate {
        password: String,
    },
    Bookmark {
        room: String,
        action: String,
    },
    Playlist {
        action: String,
        file: Option<String>,
        items: Option<Vec<String>>,
    },
    Check {
        items: Vec<String>,
    },
    Refresh,
    Detect,
    Pick {
        kind: String,
    },
    Paths {
        uris: Vec<String>,
    },
    Player {
        path: String,
    },
    Settings {
        section: String,
        patch: serde_json::Map<String, Value>,
    },
}

fn patch_config(
    cfg: SyncplayConfig,
    section: &str,
    patch: serde_json::Map<String, Value>,
) -> Result<SyncplayConfig, String> {
    let mut value = json!(cfg);
    if !matches!(section, "user" | "player") {
        return Err("Unknown settings section".into());
    }
    for (key, v) in patch {
        if value[section].get(&key).is_none()
            || matches!(key.as_str(), "room_list" | "default_room")
        {
            return Err(format!("Unknown setting: {key}"));
        }
        value[section][key] = v;
    }
    serde_json::from_value(value).map_err(|e| e.to_string())
}

impl Desktop {
    async fn configure(
        &self,
        edit: impl FnOnce(&mut SyncplayConfig) -> Result<(), String>,
    ) -> Result<(), String> {
        let _guard = self.settings.lock().await;
        let mut cfg = self.core.config.lock().clone();
        edit(&mut cfg)?;
        let debug = cfg.user.debug;
        config::update_config(cfg, &self.core).await?;
        super::apply_log_filter(debug);
        Ok(())
    }

    async fn connect(&self, cfg: SyncplayConfig) -> Result<(), String> {
        let mut initial = self.initial.try_lock().map_err(|_| "Already connecting")?;
        let room = bookmarks::resolve(&cfg, &cfg.user.default_room);
        connection::connect_to_server_state(
            cfg.server.host,
            cfg.server.port,
            cfg.user.username,
            room,
            cfg.server.password,
            &self.core,
        )
        .await?;
        if let Some(path) = initial.take() {
            playlist::queue_initial_media(&self.core, path);
            playlist::open_initial_media_if_ready(&self.core).await;
        }
        Ok(())
    }

    pub async fn execute(&self, action: Action) -> Result<Value, String> {
        let core = &self.core;
        match action {
            Action::AutoConnect => {
                let cfg = core.config.lock().clone();
                self.connect(cfg).await?;
            }
            Action::Connect {
                address,
                username,
                room,
                password,
            } => {
                let (host, port) = cli::split_host(address.trim(), 8999)?;
                if host.is_empty() || port == 0 || username.trim().is_empty() {
                    return Err("Invalid server or username".into());
                }
                self.configure(|c| {
                    let password = password
                        .or_else(|| bookmarks::for_server(c, &host, port))
                        .filter(|p| !p.is_empty());
                    let room = bookmarks::resolve(c, room.trim());
                    c.server = ServerConfig {
                        host,
                        port,
                        password,
                    };
                    c.add_recent_server(c.server.clone());
                    c.user.username = username.trim().to_string();
                    c.user.room_list = bookmarks::add_room_to_list(&c.user.room_list, room.clone());
                    c.user.default_room = room;
                    Ok(())
                })
                .await?;
                let cfg = core.config.lock().clone();
                self.connect(cfg).await?;
            }
            Action::Disconnect => connection::disconnect_from_server_state(core).await?,
            Action::Chat { text } => chat::send_chat_message_inner(core, &text).await?,
            Action::Ready { ready } => room::set_ready(ready, core).await?,
            Action::Join { room } => {
                let name = bookmarks::resolve(&core.config.lock(), room.trim());
                room::change_room(name, core).await?;
            }
            Action::Manage { room } => room::create_managed_room(room, core).await?,
            Action::Authenticate { password } => {
                room::identify_as_controller(password, core).await?
            }
            Action::Bookmark { room, action } => {
                self.configure(|c| {
                    let room = bookmarks::resolve(c, room.trim());
                    let id = parse_controlled_room_input(&room).0;
                    match action.as_str() {
                        "remove" => c
                            .user
                            .room_list
                            .retain(|r| parse_controlled_room_input(r).0 != id),
                        "save" => {
                            c.user.room_list = bookmarks::add_room_to_list(&c.user.room_list, room)
                        }
                        "default" => c.user.default_room = room,
                        _ => return Err("Unknown bookmark operation".into()),
                    }
                    Ok(())
                })
                .await?
            }
            Action::Playlist {
                action,
                file,
                items,
            } => {
                if !matches!(
                    action.as_str(),
                    "add"
                        | "select"
                        | "remove"
                        | "previous"
                        | "next"
                        | "clear"
                        | "reorder"
                        | "undo"
                        | "shuffle"
                        | "shuffle_remaining"
                ) {
                    return Err("Unknown playlist operation".into());
                }
                playlist::update_playlist(action, file, items, core).await?;
            }
            Action::Check { items } => {
                return Ok(json!(
                    playlist::check_playlist_items(items, core)
                        .await?
                        .iter()
                        .map(|i| i.available)
                        .collect::<Vec<_>>()
                ));
            }
            Action::Refresh => config::refresh_media_index(core).await?,
            Action::Detect => {
                let state = core.clone();
                let players =
                    tokio::task::spawn_blocking(move || player::refresh_player_detection(&state))
                        .await
                        .map_err(|e| e.to_string())?
                        .players;
                if let Some(first) = players.first() {
                    let path = core.config.lock().player.player_path.clone();
                    if matches!(path.as_str(), "" | "mpv" | "custom")
                        && !player_path_resolves(&path)
                    {
                        self.configure(|c| {
                            if c.player.player_path == path {
                                c.player.player_path = first.path.clone();
                            }
                            Ok(())
                        })
                        .await?;
                    }
                }
                core.emit_event("players", players);
            }
            Action::Player { path } => {
                let p = resolve_player_executable(std::path::Path::new(&path))
                    .ok_or("Invalid player executable")?;
                self.configure(|c| {
                    c.player.player_path = p.to_string_lossy().into_owned();
                    Ok(())
                })
                .await?;
            }
            Action::Pick { kind } => {
                if kind == "media" {
                    let player = core.config.lock().player.clone();
                    let paths = super::picker::choose(&player).await?;
                    if let Some(path) = paths.first() {
                        let directory = super::picker::parent_directory(&path.to_string_lossy());
                        self.configure(|c| {
                            c.player.last_add_directory = directory;
                            Ok(())
                        })
                        .await?;
                    }
                    return Ok(json!(paths));
                }
                let picker = rfd::AsyncFileDialog::new();
                let picked: Vec<_> = match kind.as_str() {
                    "folder" => picker.pick_folder().await.into_iter().collect(),
                    "player" => picker.pick_file().await.into_iter().collect(),
                    _ => return Err("Invalid picker type".into()),
                };
                return Ok(json!(picked.iter().map(|f| f.path()).collect::<Vec<_>>()));
            }
            Action::Paths { uris } => {
                return Ok(json!(
                    uris.iter()
                        .filter_map(|s| url::Url::parse(s).ok()?.to_file_path().ok())
                        .collect::<Vec<_>>()
                ));
            }
            Action::Settings { section, patch } => {
                self.configure(|c| {
                    *c = patch_config(c.clone(), &section, patch)?;
                    Ok(())
                })
                .await?
            }
        }
        Ok(Value::Null)
    }
}
