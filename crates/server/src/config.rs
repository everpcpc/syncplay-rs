//! Command-line configuration mirroring upstream `ConfigurationGetter`.

use std::net::IpAddr;
use std::path::PathBuf;

use clap::Parser;

use crate::constants::{
    DEFAULT_PORT, MAX_CHAT_MESSAGE_LENGTH, MAX_USERNAME_LENGTH, SERVER_VERSION,
};

#[derive(Debug, Clone, Parser)]
#[command(
    name = "syncplay-server",
    version = SERVER_VERSION,
    about = "Syncplay server (Rust implementation compatible with upstream Syncplay)"
)]
pub struct CliArgs {
    /// Port to listen on.
    #[arg(long)]
    pub port: Option<u16>,

    /// Server password (clients must supply its MD5 hex digest, as upstream does).
    #[arg(long, env = "SYNCPLAY_PASSWORD")]
    pub password: Option<String>,

    /// Isolate rooms from each other (no cross-room user list or join/left notices).
    #[arg(long = "isolate-rooms")]
    pub isolate_rooms: bool,

    /// Disable readiness feature.
    #[arg(long = "disable-ready")]
    pub disable_ready: bool,

    /// Disable chat feature.
    #[arg(long = "disable-chat")]
    pub disable_chat: bool,

    /// Salt used for controlled-room operator password hashes.
    #[arg(long, env = "SYNCPLAY_SALT")]
    pub salt: Option<String>,

    /// Path to a Message of the Day template file.
    #[arg(long = "motd-file")]
    pub motd_file: Option<PathBuf>,

    /// Path to the SQLite database used for persistent rooms.
    #[arg(long = "rooms-db-file")]
    pub rooms_db_file: Option<PathBuf>,

    /// Path to a file listing permanent room names (one per line).
    #[arg(long = "permanent-rooms-file")]
    pub permanent_rooms_file: Option<PathBuf>,

    /// Maximum chat message length.
    #[arg(long = "max-chat-message-length", default_value_t = MAX_CHAT_MESSAGE_LENGTH)]
    pub max_chat_message_length: usize,

    /// Maximum username length.
    #[arg(long = "max-username-length", default_value_t = MAX_USERNAME_LENGTH)]
    pub max_username_length: usize,

    /// Path to the SQLite database used for client version statistics.
    #[arg(long = "stats-db-file")]
    pub stats_db_file: Option<PathBuf>,

    /// Directory containing privkey.pem, cert.pem and chain.pem for startTLS.
    #[arg(long = "tls")]
    pub tls: Option<PathBuf>,

    /// Listen only on IPv4.
    #[arg(long = "ipv4-only")]
    pub ipv4_only: bool,

    /// Listen only on IPv6.
    #[arg(long = "ipv6-only")]
    pub ipv6_only: bool,

    /// IPv4 interface to bind.
    #[arg(long = "interface-ipv4", default_value = "0.0.0.0")]
    pub interface_ipv4: IpAddr,

    /// IPv6 interface to bind.
    #[arg(long = "interface-ipv6", default_value = "::")]
    pub interface_ipv6: IpAddr,
}

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub port: u16,
    pub password: Option<String>,
    pub isolate_rooms: bool,
    pub disable_ready: bool,
    pub disable_chat: bool,
    pub salt: Option<String>,
    pub motd_file: Option<PathBuf>,
    pub rooms_db_file: Option<PathBuf>,
    pub permanent_rooms_file: Option<PathBuf>,
    pub max_chat_message_length: usize,
    pub max_username_length: usize,
    pub stats_db_file: Option<PathBuf>,
    pub tls_dir: Option<PathBuf>,
    pub listen_ipv4: Option<IpAddr>,
    pub listen_ipv6: Option<IpAddr>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            password: None,
            isolate_rooms: false,
            disable_ready: false,
            disable_chat: false,
            salt: None,
            motd_file: None,
            rooms_db_file: None,
            permanent_rooms_file: None,
            max_chat_message_length: MAX_CHAT_MESSAGE_LENGTH,
            max_username_length: MAX_USERNAME_LENGTH,
            stats_db_file: None,
            tls_dir: None,
            listen_ipv4: Some(IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED)),
            listen_ipv6: Some(IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED)),
        }
    }
}

impl From<CliArgs> for ServerConfig {
    fn from(args: CliArgs) -> Self {
        let listen_ipv4 = (!args.ipv6_only).then_some(args.interface_ipv4);
        let listen_ipv6 = (!args.ipv4_only).then_some(args.interface_ipv6);
        Self {
            port: args.port.unwrap_or(DEFAULT_PORT),
            password: args.password.filter(|p| !p.is_empty()),
            isolate_rooms: args.isolate_rooms,
            disable_ready: args.disable_ready,
            disable_chat: args.disable_chat,
            salt: args.salt.filter(|s| !s.is_empty()),
            motd_file: args.motd_file,
            rooms_db_file: args.rooms_db_file,
            permanent_rooms_file: args.permanent_rooms_file,
            max_chat_message_length: args.max_chat_message_length,
            max_username_length: args.max_username_length,
            stats_db_file: args.stats_db_file,
            tls_dir: args.tls,
            listen_ipv4,
            listen_ipv6,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_upstream_flag_names() {
        let args = CliArgs::try_parse_from([
            "syncplay-server",
            "--port",
            "8998",
            "--password",
            "pw",
            "--isolate-rooms",
            "--disable-ready",
            "--disable-chat",
            "--salt",
            "ABCDEFGHIJ",
            "--max-chat-message-length",
            "200",
            "--ipv4-only",
        ])
        .unwrap();
        let config = ServerConfig::from(args);
        assert_eq!(config.port, 8998);
        assert_eq!(config.password.as_deref(), Some("pw"));
        assert!(config.isolate_rooms);
        assert!(config.disable_ready);
        assert!(config.disable_chat);
        assert_eq!(config.salt.as_deref(), Some("ABCDEFGHIJ"));
        assert_eq!(config.max_chat_message_length, 200);
        assert!(config.listen_ipv4.is_some());
        assert!(config.listen_ipv6.is_none());
    }

    #[test]
    fn default_port_matches_upstream() {
        let args = CliArgs::try_parse_from(["syncplay-server"]).unwrap();
        let config = ServerConfig::from(args);
        assert_eq!(config.port, DEFAULT_PORT);
        assert!(config.listen_ipv4.is_some());
        assert!(config.listen_ipv6.is_some());
    }
}
