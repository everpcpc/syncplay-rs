use syncplay_core::{config::SyncplayConfig, utils::parse_controlled_room_input};
pub fn add_room_to_list(rooms: &[String], room: String) -> Vec<String> {
    let trimmed = room.trim();
    if trimmed.is_empty() {
        return rooms.to_vec();
    }
    let (identity, password) = parse_controlled_room_input(trimmed);
    // A plain re-join must not demote a bookmark that still carries the
    // operator password.
    let entry = if password.is_none() {
        rooms
            .iter()
            .find(|entry| {
                let (existing, existing_password) = parse_controlled_room_input(entry);
                existing == identity && existing_password.is_some()
            })
            .cloned()
            .unwrap_or_else(|| trimmed.to_string())
    } else {
        trimmed.to_string()
    };
    let mut next: Vec<String> = rooms
        .iter()
        .filter(|entry| parse_controlled_room_input(entry).0 != identity)
        .cloned()
        .collect();
    next.insert(0, entry);
    next
}

// Only send a stored password back to the exact server it belongs to.
pub fn for_server(c: &SyncplayConfig, host: &str, port: u16) -> Option<String> {
    std::iter::once(&c.server)
        .chain(&c.recent_servers)
        .find(|s| s.host == host && s.port == port)
        .and_then(|s| s.password.clone())
}

pub fn resolve(c: &SyncplayConfig, room: &str) -> String {
    std::iter::once(&c.user.default_room)
        .chain(&c.user.room_list)
        .find(|s| {
            let (id, secret) = parse_controlled_room_input(s);
            id == room && secret.is_some()
        })
        .cloned()
        .unwrap_or_else(|| room.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_room_to_list_dedupes_by_room_identity() {
        let rooms = vec!["+test:95D00F6E447B".to_string(), "plain".to_string()];
        let next = add_room_to_list(&rooms, "+test:95D00F6E447B:AJ-107-331".to_string());
        assert_eq!(
            next,
            vec![
                "+test:95D00F6E447B:AJ-107-331".to_string(),
                "plain".to_string()
            ]
        );
    }

    #[test]
    fn add_room_to_list_plain_join_keeps_operator_bookmark() {
        let rooms = vec!["+test:95D00F6E447B:AJ-107-331".to_string()];
        let next = add_room_to_list(&rooms, "+test:95D00F6E447B".to_string());
        assert_eq!(next, vec!["+test:95D00F6E447B:AJ-107-331".to_string()]);
    }

    #[test]
    fn add_room_to_list_moves_plain_room_to_front() {
        let rooms = vec!["a".to_string(), "b".to_string()];
        assert_eq!(
            add_room_to_list(&rooms, "b".to_string()),
            vec!["b".to_string(), "a".to_string()]
        );
    }
}
