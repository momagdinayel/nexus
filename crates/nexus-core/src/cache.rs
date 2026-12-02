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

/// What is remembered about one image file (judged the same way: size and mtime must match).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageRow {
    pub size: u64,
    pub mtime: i64,
    /// 0 = hashed; 1 = nearly one flat colour (a hash would match everything); 2 = could not be
    /// read as an image (damaged, unsupported or too large).
    pub status: u8,
    pub hash: u64,
    pub width: u32,
    pub height: u32,
}

/// SQLite-backed hash cache keyed on path + size + mtime.
/// A cached hash is only trusted while size and mtime are unchanged.
pub struct HashCache {
    conn: Option<Connection>,
    rows: HashMap<String, CachedRow>,
    dirty: HashSet<String>,
    images: HashMap<String, ImageRow>,
    images_dirty: HashSet<String>,
}

impl HashCache {
    /// In-memory only; nothing is persisted.
    pub fn memory() -> Self {
        Self {
            conn: None,
            rows: HashMap::new(),
            dirty: HashSet::new(),
            images: HashMap::new(),
            images_dirty: HashSet::new(),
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
               full TEXT);
             CREATE TABLE IF NOT EXISTS images(
               path TEXT PRIMARY KEY,
               size INTEGER NOT NULL,
               mtime INTEGER NOT NULL,
               status INTEGER NOT NULL,
               hash INTEGER NOT NULL,
               width INTEGER NOT NULL,
               height INTEGER NOT NULL);",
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
        let mut images = HashMap::new();
        {
            let mut stmt = conn.prepare("SELECT path,size,mtime,status,hash,width,height FROM images")?;
            let iter = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    ImageRow {
                        size: r.get::<_, i64>(1)? as u64,
                        mtime: r.get(2)?,
                        status: r.get::<_, i64>(3)? as u8,
                        hash: r.get::<_, i64>(4)? as u64,
                        width: r.get::<_, i64>(5)? as u32,
                        height: r.get::<_, i64>(6)? as u32,
                    },
                ))
            })?;
            for row in iter.flatten() {
                images.insert(row.0, row.1);
            }
        }
        Ok(Self {
            conn: Some(conn),
            rows,
            dirty: HashSet::new(),
            images,
            images_dirty: HashSet::new(),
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

    /// The remembered answer for an image, only while its size and date are unchanged.
    pub fn image_lookup(&self, e: &FileEntry) -> Option<ImageRow> {
        self.images
            .get(e.path.to_string_lossy().as_ref())
            .filter(|r| r.size == e.size && r.mtime == e.mtime)
            .copied()
    }

    pub fn image_record(&mut self, e: &FileEntry, status: u8, hash: u64, width: u32, height: u32) {
        let key = e.path.to_string_lossy().into_owned();
        self.images.insert(key.clone(), ImageRow { size: e.size, mtime: e.mtime, status, hash, width, height });
        self.images_dirty.insert(key);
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
        {
            let mut stmt = tx.prepare(
                "INSERT INTO images(path,size,mtime,status,hash,width,height) VALUES(?1,?2,?3,?4,?5,?6,?7)
                 ON CONFLICT(path) DO UPDATE SET
                   size=excluded.size, mtime=excluded.mtime, status=excluded.status,
                   hash=excluded.hash, width=excluded.width, height=excluded.height",
            )?;
            for key in &self.images_dirty {
                if let Some(r) = self.images.get(key) {
                    stmt.execute(params![key, r.size as i64, r.mtime, i64::from(r.status), r.hash as i64, i64::from(r.width), i64::from(r.height)])?;
                }
            }
        }
        tx.commit()?;
        self.dirty.clear();
        self.images_dirty.clear();
        Ok(())
    }
}
