use anyhow::Result;
use rusqlite::{params, Connection};
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Radio {
    pub name: String,
    pub stream_url: String,
    pub is_hls: bool,
}

pub struct RadioStore {
    connection: Mutex<Connection>,
}

impl RadioStore {
    pub fn open(path: &str) -> Result<Self> {
        if let Some(parent) = std::path::Path::new(path).parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        Ok(Self {
            connection: Mutex::new(Connection::open(path)?),
        })
    }

    pub fn initialize(&self) -> Result<()> {
        let connection = self.connection.lock().expect("sqlite mutex poisoned");
        connection.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS radios (
                name TEXT PRIMARY KEY COLLATE NOCASE,
                stream_url TEXT NOT NULL,
                created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
                is_hls INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS radio_state (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                active_name TEXT NOT NULL,
                active_url TEXT NOT NULL,
                active_hls INTEGER NOT NULL DEFAULT 0
             );",
        )?;

        // Upgrade existing databases without deleting manually registered stations.
        let radios_has_hls: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('radios') WHERE name = 'is_hls')",
            [],
            |row| row.get(0),
        )?;
        if !radios_has_hls {
            connection.execute(
                "ALTER TABLE radios ADD COLUMN is_hls INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }

        let state_has_hls: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('radio_state') WHERE name = 'active_hls')",
            [],
            |row| row.get(0),
        )?;
        if !state_has_hls {
            connection.execute(
                "ALTER TABLE radio_state ADD COLUMN active_hls INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }
        Ok(())
    }

    pub fn add(&self, radio: &Radio) -> Result<()> {
        self.connection.lock().expect("sqlite mutex poisoned").execute(
            "INSERT INTO radios(name, stream_url, is_hls) VALUES (?1, ?2, ?3)
             ON CONFLICT(name) DO UPDATE SET
                stream_url = excluded.stream_url,
                is_hls = excluded.is_hls",
            params![radio.name.trim(), radio.stream_url.trim(), radio.is_hls],
        )?;
        Ok(())
    }

    pub fn get(&self, name: &str) -> Result<Option<Radio>> {
        let connection = self.connection.lock().expect("sqlite mutex poisoned");
        let mut statement = connection.prepare(
            "SELECT name, stream_url, is_hls FROM radios WHERE name = ?1",
        )?;
        let mut rows = statement.query(params![name.trim()])?;
        match rows.next()? {
            Some(row) => Ok(Some(Radio {
                name: row.get(0)?,
                stream_url: row.get(1)?,
                is_hls: row.get::<_, i64>(2)? != 0,
            })),
            None => Ok(None),
        }
    }

    pub fn list(&self) -> Result<Vec<Radio>> {
        let connection = self.connection.lock().expect("sqlite mutex poisoned");
        let mut statement = connection.prepare(
            "SELECT name, stream_url, is_hls FROM radios ORDER BY name COLLATE NOCASE",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Radio {
                name: row.get(0)?,
                stream_url: row.get(1)?,
                is_hls: row.get::<_, i64>(2)? != 0,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn set_active(&self, radio: &Radio) -> Result<()> {
        self.connection.lock().expect("sqlite mutex poisoned").execute(
            "INSERT INTO radio_state(id, active_name, active_url, active_hls)
             VALUES (1, ?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET
                active_name = excluded.active_name,
                active_url = excluded.active_url,
                active_hls = excluded.active_hls",
            params![radio.name, radio.stream_url, radio.is_hls],
        )?;
        Ok(())
    }

    pub fn active(&self) -> Result<Option<Radio>> {
        let connection = self.connection.lock().expect("sqlite mutex poisoned");
        let mut statement = connection.prepare(
            "SELECT active_name, active_url, active_hls FROM radio_state WHERE id = 1",
        )?;
        let mut rows = statement.query([])?;
        match rows.next()? {
            Some(row) => Ok(Some(Radio {
                name: row.get(0)?,
                stream_url: row.get(1)?,
                is_hls: row.get::<_, i64>(2)? != 0,
            })),
            None => Ok(None),
        }
    }

    pub fn clear_active(&self) -> Result<()> {
        self.connection
            .lock()
            .expect("sqlite mutex poisoned")
            .execute("DELETE FROM radio_state WHERE id = 1", [])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Radio, RadioStore};

    #[test]
    fn migrates_existing_database_without_losing_radio_state() {
        let path = std::env::temp_dir().join(format!(
            "misters-radio-store-migration-{}.sqlite3",
            std::process::id()
        ));
        let path = path.to_string_lossy().to_string();
        let _ = std::fs::remove_file(&path);

        {
            let legacy = rusqlite::Connection::open(&path).unwrap();
            legacy.execute_batch(
                "CREATE TABLE radios (
                    name TEXT PRIMARY KEY COLLATE NOCASE,
                    stream_url TEXT NOT NULL,
                    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
                 );
                 CREATE TABLE radio_state (
                    id INTEGER PRIMARY KEY CHECK (id = 1),
                    active_name TEXT NOT NULL,
                    active_url TEXT NOT NULL
                 );
                 INSERT INTO radios(name, stream_url) VALUES ('Radio antiga', 'https://example.com/live.mp3');
                 INSERT INTO radio_state(id, active_name, active_url)
                    VALUES (1, 'Radio antiga', 'https://example.com/live.mp3');",
            ).unwrap();
        }

        let store = RadioStore::open(&path).unwrap();
        store.initialize().unwrap();
        let migrated = Radio {
            name: "Radio antiga".into(),
            stream_url: "https://example.com/live.mp3".into(),
            is_hls: false,
        };
        assert_eq!(store.get("Radio antiga").unwrap(), Some(migrated.clone()));
        assert_eq!(store.active().unwrap(), Some(migrated));
        drop(store);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{path}-shm"));
        let _ = std::fs::remove_file(format!("{path}-wal"));
    }

    #[test]
    fn persists_hls_flag_and_keeps_manual_station() {
        let path = std::env::temp_dir().join(format!(
            "misters-radio-store-{}-{}.sqlite3",
            std::process::id(),
            std::thread::current().name().unwrap_or("test")
        ));
        let path = path.to_string_lossy().to_string();
        let _ = std::fs::remove_file(&path);

        let store = RadioStore::open(&path).unwrap();
        store.initialize().unwrap();
        let radio = Radio {
            name: "Teste HLS".into(),
            stream_url: "https://radio.example/live.m3u8".into(),
            is_hls: true,
        };
        store.add(&radio).unwrap();
        store.set_active(&radio).unwrap();

        assert_eq!(store.get("Teste HLS").unwrap(), Some(radio.clone()));
        assert_eq!(store.active().unwrap(), Some(radio));
        drop(store);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{path}-shm"));
        let _ = std::fs::remove_file(format!("{path}-wal"));
    }
}
