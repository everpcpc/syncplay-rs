//! Desktop process lifecycle and the NSH boundary. All player and protocol
//! operations run on the one Tokio runtime, independently of the JS engine.
mod actions;
mod bookmarks;
mod cli;
mod feed;
mod picker;

use feed::Feed;
use nsh_core::prelude::*;
use serde_json::json;
use std::sync::{Arc, OnceLock};
use syncplay_core::{app_state::AppState, config, player::controller::spawn_player_state_loop};
use tokio::runtime::Runtime;
use tracing_subscriber::{
    EnvFilter, Registry as TracingRegistry, layer::SubscriberExt, reload, util::SubscriberInitExt,
};

static LOG_FILTER: OnceLock<reload::Handle<EnvFilter, TracingRegistry>> = OnceLock::new();

fn log_filter(debug: bool) -> EnvFilter {
    // An explicit `RUST_LOG` always wins over the in-app debug setting.
    EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        if debug {
            EnvFilter::new("warn,syncplay_core=debug,syncplay_native=debug")
        } else {
            EnvFilter::new("warn")
        }
    })
}

/// Apply the `debug` setting (and `-d/--debug`) to the log filter at runtime.
fn apply_log_filter(debug: bool) {
    if std::env::var_os("RUST_LOG").is_some() {
        return;
    }
    if let Some(handle) = LOG_FILTER.get() {
        let _ = handle.reload(log_filter(debug));
    }
}

struct Desktop {
    runtime: Runtime,
    core: Arc<AppState>,
    feed: Arc<Feed>,
    first_run: bool,
    auto_connect: bool,
    started: std::sync::atomic::AtomicBool,
    initial: tokio::sync::Mutex<Option<String>>,
    settings: tokio::sync::Mutex<()>,
}

fn desktop() -> &'static Desktop {
    static INSTANCE: OnceLock<Desktop> = OnceLock::new();
    INSTANCE.get_or_init(|| {
        let ephemeral = std::env::var_os("SYNCPLAY_EPHEMERAL").is_some();
        let launch = if ephemeral || std::env::var_os("NSH_APP_DIR").is_some() {
            cli::LaunchOptions::default()
        } else {
            match cli::parse_env() {
                Ok(cli::ParseOutcome::Launch(opts)) => opts,
                Ok(cli::ParseOutcome::Exit(code)) => {
                    std::process::exit(if code == std::process::ExitCode::SUCCESS {
                        0
                    } else {
                        1
                    })
                }
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(1)
                }
            }
        };
        let persist = !ephemeral && !launch.no_store();
        let first_run = ephemeral
            || if persist {
                !config::has_saved_config()
            } else {
                !config::has_saved_config_read_only()
            };
        let mut cfg = if ephemeral {
            config::SyncplayConfig::default()
        } else {
            config::load_config_with_default_persistence(persist).unwrap_or_default()
        };
        launch.apply(&mut cfg);
        let auto_connect = launch.should_autoconnect() || cfg.user.auto_connect;
        let (filter, handle) = reload::Layer::new(log_filter(cfg.user.debug));
        let _ = tracing_subscriber::registry()
            .with(filter)
            .with(tracing_subscriber::fmt::layer())
            .try_init();
        let _ = LOG_FILTER.set(handle);
        let runtime = Runtime::new().expect("Tokio runtime");
        syncplay_core::set_runtime_handle(runtime.handle().clone());
        let core = AppState::new();
        core.set_config_persistence(persist);
        *core.config.lock() = cfg.clone();
        core.sync_engine.lock().update_from_config(&cfg.user);
        let feed = Arc::new(Feed::new());
        core.set_event_sink(Arc::new({
            let feed = feed.clone();
            let external = launch.external;
            move |name, data| feed.emit(name, data, external)
        }));
        core.emit_event("config-updated", cfg.clone());
        core.media_index.update_settings(
            cfg.player.media_directories.clone(),
            cfg.player.media_index_timeout_seconds,
        );
        core.media_index.clone().spawn_indexer(core.clone());
        if !cfg.player.media_directories.is_empty() {
            core.media_index.clone().request_refresh(core.clone());
        }
        let state = core.clone();
        runtime.spawn(async move { spawn_player_state_loop(state) });
        Desktop {
            runtime,
            core,
            feed,
            first_run,
            auto_connect,
            started: false.into(),
            initial: tokio::sync::Mutex::new(launch.media),
            settings: tokio::sync::Mutex::new(()),
        }
    })
}

#[native_module("syncplay-native")]
fn native(registry: &mut Registry) {
    registry.module::<Syncplay>();
}

/// Access the process-wide Syncplay session.
#[module]
pub struct Syncplay;

#[module]
impl Syncplay {
    /// Current state and the cursor to use for the next read.
    pub fn bootstrap() -> String {
        let app = desktop();
        let mut value = app.feed.read(0);
        let start = !app.started.swap(true, std::sync::atomic::Ordering::SeqCst);
        value["firstRun"] = json!(start && app.first_run);
        value["autoConnect"] = json!(start && app.auto_connect);
        value["version"] = json!(env!("CARGO_PKG_VERSION"));
        value["persistent"] = json!(app.core.config_persistence_enabled());
        value.to_string()
    }
    /// Wait for changes without polling or blocking the UI thread.
    pub async fn next(cursor: u32) -> Result<String, String> {
        Ok(desktop().feed.next(cursor).await.to_string())
    }
    /// Dispatch a typed desktop action. Failures reject the caller's promise.
    pub async fn request(command: String) -> Result<String, String> {
        let action = serde_json::from_str(&command).map_err(|e| e.to_string())?;
        let app = desktop();
        app.runtime
            .spawn(app.execute(action))
            .await
            .map_err(|e| e.to_string())?
            .map(|v| v.to_string())
    }
}
