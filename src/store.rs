use anyhow::Result;
use rusqlite::{params, Connection};
use std::sync::Mutex;

#[derive(Clone, Debug)]
pub struct Radio {
    pub name: String,
    pub stream_url: String,
}

pub struct RadioStore {
    connection: Mutex<Connection>,
}

impl RadioStore {
    pub fn open(path: &str) -> Result<Self> {
        if let Some(parent) = std::path::Path::new(path).parent() {
            std::fs::create_dir_all(parent)?;
        }
        Ok(Self { connection: Mutex::new(Connection::open(path)?) })
    }

    pub fn initialize(&self) -> Result<()> {
        self.connection.lock().expect("sqlite mutex poisoned").execute_batch(
            "CREATE TABLE IF NOT EXISTS radios (
                name TEXT PRIMARY KEY COLLATE NOCASE,
                stream_url TEXT NOT NULL,
                created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
            );
            CREATE TABLE IF NOT EXISTS radio_state (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                active_name TEXT NOT NULL,
                active_url TEXT NOT NULL
            );"
        )?;
        Ok(())
    }

    pub fn add(&self, radio: &Radio) -> Result<()> {
        self.connection.lock().expect("sqlite mutex poisoned").execute(
            "INSERT INTO radios(name, stream_url) VALUES (?1, ?2)
             ON CONFLICT(name) DO UPDATE SET stream_url = excluded.stream_url",
            params![radio.name.trim(), radio.stream_url.trim()],
        )?;
        Ok(())
    }

    pub fn get(&self, name: &str) -> Result<Option<Radio>> {
        let connection = self.connection.lock().expect("sqlite mutex poisoned");
        let mut statement = connection.prepare("SELECT name, stream_url FROM radios WHERE name = ?1")?;
        let mut rows = statement.query(params![name.trim()])?;
        match rows.next()? {
            Some(row) => Ok(Some(Radio { name: row.get(0)?, stream_url: row.get(1)? })),
            None => Ok(None),
        }
    }

    pub fn list(&self) -> Result<Vec<Radio>> {
        let connection = self.connection.lock().expect("sqlite mutex poisoned");
        let mut statement = connection.prepare("SELECT name, stream_url FROM radios ORDER BY name COLLATE NOCASE")?;
        let rows = statement.query_map([], |row| Ok(Radio { name: row.get(0)?, stream_url: row.get(1)? }))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn set_active(&self, radio: &Radio) -> Result<()> {
        self.connection.lock().expect("sqlite mutex poisoned").execute(
            "INSERT INTO radio_state(id, active_name, active_url) VALUES (1, ?1, ?2)
             ON CONFLICT(id) DO UPDATE SET active_name = excluded.active_name, active_url = excluded.active_url",
            params![radio.name, radio.stream_url],
        )?;
        Ok(())
    }

    pub fn active(&self) -> Result<Option<Radio>> {
        let connection = self.connection.lock().expect("sqlite mutex poisoned");
        let mut statement = connection.prepare("SELECT active_name, active_url FROM radio_state WHERE id = 1")?;
        let mut rows = statement.query([])?;
        match rows.next()? {
            Some(row) => Ok(Some(Radio { name: row.get(0)?, stream_url: row.get(1)? })),
            None => Ok(None),
        }
    }

    pub fn clear_active(&self) -> Result<()> {
        self.connection.lock().expect("sqlite mutex poisoned")
            .execute("DELETE FROM radio_state WHERE id = 1", [])?;
        Ok(())
    }
}
