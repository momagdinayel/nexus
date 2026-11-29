use crate::walk::FileEntry;
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone)]
pub(crate) struct CachedRow {
    pub size: u64,
    pub mtime: i64,
    pub partial: Option<String>,
    pub full: Option<String>,
}

/// SQLite-backed hash cache keyed on path + size + mtime.
/// A cached hash is only trusted while size and mtime are unchanged.
pub struct HashCache {
    conn: Option<Connection>,
    rows: HashMap<String, CachedRow>,
    dirty: HashSet<String>,
}

impl HashCache {
    /// In-memory only; nothing is persisted.
    pub fn memory() -> Self {
        Self {
            conn: None,
            rows: HashMap::new(),
            dirty: HashSet::new(),
        }
    }

    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS files(
               path TEXT PRIMARY KEY,
               size INTEGER NOT NULL,
               mtime INTEGER NOT NULL,
               partial TEXT,
               full TEXT);",
        )?;
        let mut rows = HashMap::new();
        {
            let mut stmt = conn.prepare("SELECT path,size,mtime,partial,full FROM files")?;
            let iter = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    CachedRow {
                        size: r.get::<_, i64>(1)? as u64,
                        mtime: r.get(2)?,
                        partial: r.get(3)?,
                        full: r.get(4)?,
                    },
                ))
            })?;
            for row in iter.flatten() {
                rows.insert(row.0, row.1);
            }
        }
        Ok(Self {
            conn: Some(conn),
            rows,
            dirty: HashSet::new(),
        })
    }

    pub(crate) fn lookup(&self, e: &FileEntry) -> Option<&CachedRow> {
        self.rows
            .get(e.path.to_string_lossy().as_ref())
            .filter(|r| r.size == e.size && r.mtime == e.mtime)
    }

    pub(crate) fn record(&mut self, e: &FileEntry, full: bool, hash: String) {
        let key = e.path.to_string_lossy().into_owned();
        let row = self.rows.entry(key.clone()).or_insert(CachedRow {
            size: e.size,
            mtime: e.mtime,
            partial: None,
            full: None,
        });
        if row.size != e.size || row.mtime != e.mtime {
            *row = CachedRow {
                size: e.size,
                mtime: e.mtime,
                partial: None,
                full: None,
            };
        }
        if full {
            row.full = Some(hash);
        } else {
            row.partial = Some(hash);
        }
        self.dirty.insert(key);
    }

    /// Persist new/changed rows. No-op for an in-memory cache.
    pub fn flush(&mut self) -> rusqlite::Result<()> {
        let Some(conn) = self.conn.as_mut() else {
            return Ok(());
        };
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO files(path,size,mtime,partial,full) VALUES(?1,?2,?3,?4,?5)
                 ON CONFLICT(path) DO UPDATE SET
                   size=excluded.size, mtime=excluded.mtime,
                   partial=excluded.partial, full=excluded.full",
            )?;
            for key in &self.dirty {
                if let Some(r) = self.rows.get(key) {
                    stmt.execute(params![key, r.size as i64, r.mtime, r.partial, r.full])?;
                }
            }
        }
        tx.commit()?;
        self.dirty.clear();
        Ok(())
    }
}
