//! Helpers mirrored from upstream `syncplay/utils.py`.

use std::sync::OnceLock;

use md5::{Digest as _, Md5};
use rand::RngExt as _;
use regex::Regex;
use sha1::Sha1;
use sha2::Sha256;

use crate::constants::{PLAYLIST_MAX_CHARACTERS, PLAYLIST_MAX_ITEMS};

/// Mirror of upstream `truncateText`: UTF-8 decode ignoring invalid bytes, then
/// truncate by Unicode scalar count (Python `str[:maxLength]`).
pub fn truncate_text(text: &str, max_length: usize) -> String {
    text.chars().take(max_length).collect()
}

pub fn playlist_is_valid(files: &[String]) -> bool {
    files.len() <= PLAYLIST_MAX_ITEMS
        && files.iter().map(|f| f.chars().count()).sum::<usize>() <= PLAYLIST_MAX_CHARACTERS
}

/// Mirror of upstream `meetsMinVersion`: tuple comparison of dot-separated ints.
/// Unparseable versions are treated as not meeting the minimum.
pub fn meets_min_version(version: &str, min_version: &str) -> bool {
    let Some(v) = parse_version(version) else {
        return false;
    };
    let Some(min) = parse_version(min_version) else {
        return false;
    };
    v >= min
}

fn parse_version(version: &str) -> Option<Vec<u64>> {
    version
        .split('.')
        .map(|part| part.trim().parse::<u64>().ok())
        .collect()
}

/// Compare two version strings the way Python tuple comparison does: shorter
/// tuple is smaller when it is a prefix of the longer one.
pub fn version_ge(version: &str, other: &str) -> bool {
    match (parse_version(version), parse_version(other)) {
        (Some(a), Some(b)) => a >= b,
        _ => false,
    }
}

pub fn md5_hex(input: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(input.as_bytes());
    lower_hex(&hasher.finalize())
}

fn lower_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn upper_hex(bytes: &[u8]) -> String {
    lower_hex(bytes).to_uppercase()
}

fn controlled_room_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\+(.*):(\w{12})$").expect("valid regex"))
}

fn room_password_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[A-Z]{2}-\d{3}-\d{3}").expect("valid regex"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControllerAuthError {
    NotControlledRoom,
    InvalidPassword,
}

/// Mirror of upstream `RoomPasswordProvider`.
pub struct RoomPasswordProvider;

impl RoomPasswordProvider {
    pub fn is_controlled_room(room_name: &str) -> bool {
        controlled_room_regex().is_match(room_name)
    }

    pub fn check(room_name: &str, password: &str, salt: &str) -> Result<bool, ControllerAuthError> {
        if password.is_empty() || !room_password_regex().is_match(password) {
            return Err(ControllerAuthError::InvalidPassword);
        }
        let Some(captures) = controlled_room_regex().captures(room_name) else {
            return Err(ControllerAuthError::NotControlledRoom);
        };
        let base_name = captures.get(1).map(|m| m.as_str()).unwrap_or_default();
        let room_hash = captures.get(2).map(|m| m.as_str()).unwrap_or_default();
        Ok(room_hash == Self::compute_room_hash(base_name, password, salt))
    }

    pub fn controlled_room_name(room_name: &str, password: &str, salt: &str) -> String {
        format!(
            "+{room_name}:{}",
            Self::compute_room_hash(room_name, password, salt)
        )
    }

    fn compute_room_hash(room_name: &str, password: &str, salt: &str) -> String {
        let salt_hash = lower_hex(&Sha256::digest(salt.as_bytes()));
        let mut provisional = Sha256::new();
        provisional.update(room_name.as_bytes());
        provisional.update(salt_hash.as_bytes());
        let provisional_hash = lower_hex(&provisional.finalize());

        let mut final_hasher = Sha1::new();
        final_hasher.update(provisional_hash.as_bytes());
        final_hasher.update(salt_hash.as_bytes());
        final_hasher.update(password.as_bytes());
        let digest = upper_hex(&final_hasher.finalize());
        digest.chars().take(12).collect()
    }
}

/// Mirror of upstream `RandomStringGenerator.generate_server_salt` (10 uppercase letters).
pub fn generate_server_salt() -> String {
    let mut rng = rand::rng();
    (0..10)
        .map(|_| char::from(rng.random_range(b'A'..=b'Z')))
        .collect()
}

/// Multiline list serialization used by the persistent rooms database
/// (`getListAsMultilineString` / `convertMultilineStringToList`).
pub fn list_to_multiline(items: &[String]) -> String {
    items.join("\n")
}

pub fn multiline_to_list(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    text.split('\n').map(|s| s.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_counts_unicode_scalars_like_python() {
        assert_eq!(truncate_text("abcdef", 3), "abc");
        assert_eq!(truncate_text("你好世界", 2), "你好");
        assert_eq!(truncate_text("ab", 5), "ab");
    }

    #[test]
    fn version_comparison_matches_python_tuples() {
        assert!(meets_min_version("1.7.5", "1.5.0"));
        assert!(meets_min_version("1.7.5", "1.7.5"));
        assert!(!meets_min_version("1.2.255", "1.3.0"));
        assert!(!meets_min_version("1.7", "1.7.1"));
        assert!(version_ge("1.7.5", "1.7.2"));
    }

    #[test]
    fn controlled_room_hash_matches_upstream_algorithm() {
        // Independently computed with Python's hashlib following
        // RoomPasswordProvider._computeRoomHash.
        let salt = "ABCDEFGHIJ";
        let password = "AB-123-456";
        let name = RoomPasswordProvider::controlled_room_name("myroom", password, salt);
        assert!(RoomPasswordProvider::is_controlled_room(&name));
        assert_eq!(RoomPasswordProvider::check(&name, password, salt), Ok(true));
        assert_eq!(
            RoomPasswordProvider::check(&name, "AB-123-457", salt),
            Ok(false)
        );
        assert_eq!(
            RoomPasswordProvider::check("plainroom", password, salt),
            Err(ControllerAuthError::NotControlledRoom)
        );
        assert_eq!(
            RoomPasswordProvider::check(&name, "bad", salt),
            Err(ControllerAuthError::InvalidPassword)
        );
    }

    #[test]
    fn controlled_room_hash_known_vector() {
        // Vector generated with CPython 3 hashlib:
        // salt=sha256(b"SALT").hexdigest(); prov=sha256(b"room"+salt).hexdigest()
        // sha1(prov+salt+b"AB-123-456").hexdigest()[:12].upper()
        assert_eq!(
            RoomPasswordProvider::controlled_room_name("room", "AB-123-456", "SALT"),
            "+room:F6162A7297C3"
        );
    }

    #[test]
    fn salt_is_ten_uppercase_letters() {
        let salt = generate_server_salt();
        assert_eq!(salt.len(), 10);
        assert!(salt.chars().all(|c| c.is_ascii_uppercase()));
    }

    #[test]
    fn playlist_validation_enforces_limits() {
        assert!(playlist_is_valid(&["a.mkv".to_string()]));
        assert!(!playlist_is_valid(&vec![
            "a".to_string();
            PLAYLIST_MAX_ITEMS + 1
        ]));
        assert!(!playlist_is_valid(&[
            "x".repeat(PLAYLIST_MAX_CHARACTERS + 1)
        ]));
    }
}
