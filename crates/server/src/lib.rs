//! Syncplay server implemented in Rust, wire- and behavior-compatible with the
//! upstream Python server (`syncplayServer.py`).

pub mod config;
pub mod constants;
pub mod db;
pub mod server;
pub mod state;
pub mod tls;
pub mod util;

pub use config::{CliArgs, ServerConfig};
pub use server::{start_server, ServerHandle};
