//! SQLite persistence compatible with upstream `RoomDBManager` and `StatsDBManager`.
//!
//! Schemas are identical to the Python server so an existing `rooms.db` /
//! `stats.db` can be reused directly.

use std::path::Path;

use rusqlite::{params, Connection};

use crate::util::{list_to_multiline, multiline_to_list};

#[derive(Debug, Clone, PartialEq)]
pub struct PersistedRoom {
    pub name: String,
    pub playlist: Vec<String>,
    pub playlist_index: Option<usize>,
    pub position: f64,
    pub last_saved_update: i64,
}

pub struct RoomDb {
    conn: Connection,
}

impl RoomDb {
    pub fn open(path: impl AsRef<Path>) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute(
            "create table if not exists persistent_rooms (\
                name STRING PRIMARY KEY, \
                playlist STRING, \
                playlistIndex INTEGER, \
                position REAL, \
                lastSavedUpdate INTEGER)",
            [],
        )?;
        Ok(Self { conn })
    }

    pub fn save_room(
        &self,
        name: &str,
        playlist: &[String],
        playlist_index: Option<usize>,
        position: f64,
        last_saved_update: i64,
    ) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO persistent_rooms VALUES (?, ?, ?, ?, ?)",
            params![
                name,
                list_to_multiline(playlist),
                playlist_index.map(|i| i as i64),
                position,
                last_saved_update
            ],
        )?;
        Ok(())
    }

    pub fn delete_room(&self, name: &str) -> rusqlite::Result<()> {
        self.conn
            .execute("DELETE FROM persistent_rooms where name = ?", params![name])?;
        Ok(())
    }

    pub fn load_rooms(&self) -> rusqlite::Result<Vec<PersistedRoom>> {
        let mut stmt = self.conn.prepare(
            "SELECT name, playlist, playlistIndex, position, lastSavedUpdate FROM persistent_rooms",
        )?;
        let rows = stmt.query_map([], |row| {
            let playlist: Option<String> = row.get(1)?;
            let playlist_index: Option<i64> = row.get(2)?;
            Ok(PersistedRoom {
                name: row.get(0)?,
                playlist: multiline_to_list(playlist.as_deref().unwrap_or_default()),
                playlist_index: playlist_index.and_then(|i| usize::try_from(i).ok()),
                position: row.get::<_, Option<f64>>(3)?.unwrap_or(0.0),
                last_saved_update: row.get::<_, Option<i64>>(4)?.unwrap_or(0),
            })
        })?;
        rows.collect()
    }
}

pub struct StatsDb {
    conn: Connection,
}

impl StatsDb {
    pub fn open(path: impl AsRef<Path>) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute(
            "create table if not exists clients_snapshots (snapshot_time INTEGER, version STRING)",
            [],
        )?;
        Ok(Self { conn })
    }

    pub fn add_version_log(&self, timestamp: i64, version: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO clients_snapshots VALUES (?, ?)",
            params![timestamp, version],
        )?;
        Ok(())
    }

    #[cfg(test)]
    pub fn snapshot_count(&self) -> i64 {
        self.conn
            .query_row("SELECT COUNT(*) FROM clients_snapshots", [], |r| r.get(0))
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persistent_rooms_roundtrip_uses_upstream_schema() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rooms.db");
        let db = RoomDb::open(&path).unwrap();
        db.save_room(
            "room",
            &["a.mkv".to_string(), "b.mkv".to_string()],
            Some(1),
            42.5,
            1234,
        )
        .unwrap();
        db.save_room("noidx", &[], None, 0.0, 0).unwrap();

        let mut rooms = db.load_rooms().unwrap();
        rooms.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(
            rooms,
            vec![
                PersistedRoom {
                    name: "noidx".to_string(),
                    playlist: vec![],
                    playlist_index: None,
                    position: 0.0,
                    last_saved_update: 0,
                },
                PersistedRoom {
                    name: "room".to_string(),
                    playlist: vec!["a.mkv".to_string(), "b.mkv".to_string()],
                    playlist_index: Some(1),
                    position: 42.5,
                    last_saved_update: 1234,
                },
            ]
        );

        // Verify the raw on-disk format matches upstream (`\n`-joined playlist).
        let raw: String = db
            .conn
            .query_row(
                "SELECT playlist FROM persistent_rooms WHERE name = 'room'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(raw, "a.mkv\nb.mkv");

        db.delete_room("room").unwrap();
        assert_eq!(db.load_rooms().unwrap().len(), 1);
    }

    #[test]
    fn stats_db_records_version_snapshots() {
        let dir = tempfile::tempdir().unwrap();
        let db = StatsDb::open(dir.path().join("stats.db")).unwrap();
        db.add_version_log(100, "1.7.5").unwrap();
        db.add_version_log(100, "1.7.7").unwrap();
        assert_eq!(db.snapshot_count(), 2);
    }
}
