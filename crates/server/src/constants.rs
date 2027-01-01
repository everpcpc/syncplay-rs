//! Protocol constants mirrored from upstream `syncplay/constants.py`.

pub const SERVER_VERSION: &str = "1.7.6";
pub const DEFAULT_PORT: u16 = 8999;

pub const PROTOCOL_TIMEOUT_SECS: f64 = 12.5;
pub const SERVER_STATE_INTERVAL_SECS: f64 = 1.0;
pub const WATCHER_STATE_TIMER_START_DELAY_SECS: f64 = 0.1;
pub const SERVER_STATS_SNAPSHOT_INTERVAL_SECS: u64 = 3600;

pub const PLAYLIST_MAX_CHARACTERS: usize = 10000;
pub const PLAYLIST_MAX_ITEMS: usize = 250;

pub const MAX_CHAT_MESSAGE_LENGTH: usize = 150;
pub const MAX_USERNAME_LENGTH: usize = 16;
pub const MAX_ROOM_NAME_LENGTH: usize = 35;
pub const MAX_FILENAME_LENGTH: usize = 250;

pub const SERVER_MAX_TEMPLATE_LENGTH: usize = 10000;
pub const TLS_CERT_ROTATION_MAX_RETRIES: u32 = 10;

pub const RECENT_CLIENT_THRESHOLD: &str = "1.7.6";
pub const WARN_OLD_CLIENTS: bool = true;

pub const CONTROLLED_ROOMS_MIN_VERSION: &str = "1.3.0";
pub const USER_READY_MIN_VERSION: &str = "1.3.0";
pub const SHARED_PLAYLIST_MIN_VERSION: &str = "1.4.0";
pub const CHAT_MIN_VERSION: &str = "1.5.0";

pub const CONSOLE_UI_MODE: &str = "CLI";
pub const GRAPHICAL_UI_MODE: &str = "GUI";
pub const UNKNOWN_UI_MODE: &str = "Unknown";
pub const FALLBACK_ASSUMED_UI_MODE: &str = GRAPHICAL_UI_MODE;
