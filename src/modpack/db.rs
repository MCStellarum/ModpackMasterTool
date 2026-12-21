use anyhow::{Context, Result};
use rusqlite::{params, Connection};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::jar::JarModInfo;

#[derive(Debug, Clone, Default)]
pub struct CachedJarScan {
    pub mod_id: String,
    pub name: Option<String>,
    pub version: Option<String>,
    pub item_ids: Vec<String>,
    pub item_names: BTreeMap<String, String>, // id -> name
    pub item_assets: BTreeMap<String, Vec<PathBuf>>, // id -> extracted/cached asset paths
}

#[derive(Debug, Clone, Default)]
pub struct DbStats {
    pub jar_scans: i64,
    pub item_rows: i64,
    pub name_rows: i64,
    pub asset_rows: i64,
    pub db_size_bytes: i64,
}

#[derive(Debug, Clone, Default)]
pub struct CachedScanRow {
    pub fingerprint: String,
    pub jar_path: String,
    pub mod_id: String,
    pub name: String,
    pub version: String,
    pub scanned_at: i64,
    pub item_count: i64,
    pub asset_count: i64,
}

pub struct ModCacheDb {
    conn: Connection,
    pub path: PathBuf,
}

impl ModCacheDb {
    pub fn open_path(path: PathBuf) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
        }
        let conn = Connection::open(&path).with_context(|| format!("open {}", path.display()))?;
        let db = Self { conn, path };
        db.init()?;
        Ok(db)
    }

    pub fn open_default() -> Result<Self> {
        let path = default_db_path().context("could not determine PackBench data directory")?;
        Self::open_path(path)
    }

    fn init(&self) -> Result<()> {
        self.conn.execute_batch(
            r#"
            PRAGMA journal_mode=WAL;
            PRAGMA synchronous=NORMAL;
            CREATE TABLE IF NOT EXISTS jar_scans (
                fingerprint TEXT PRIMARY KEY,
                jar_path TEXT NOT NULL,
                file_size INTEGER NOT NULL,
                mtime INTEGER NOT NULL,
                mod_id TEXT,
                name TEXT,
                version TEXT,
                scanned_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS jar_items (
                fingerprint TEXT NOT NULL,
                mod_id TEXT NOT NULL,
                item_id TEXT NOT NULL,
                kind TEXT NOT NULL,
                PRIMARY KEY (fingerprint, item_id)
            );
            CREATE TABLE IF NOT EXISTS jar_item_names (
                fingerprint TEXT NOT NULL,
                item_id TEXT NOT NULL,
                name TEXT NOT NULL,
                PRIMARY KEY (fingerprint, item_id)
            );
            CREATE TABLE IF NOT EXISTS jar_assets (
                fingerprint TEXT NOT NULL,
                item_id TEXT NOT NULL,
                asset_path TEXT NOT NULL,
                PRIMARY KEY (fingerprint, item_id, asset_path)
            );
            CREATE INDEX IF NOT EXISTS idx_jar_items_mod ON jar_items(mod_id);
            "#,
        )?;
        Ok(())
    }

    pub fn fingerprint_for_path(path: &Path) -> Result<String> {
        let meta = std::fs::metadata(path).with_context(|| format!("stat {}", path.display()))?;
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let size = meta.len() as i64;
        // Stable-enough fingerprint for local cache invalidation.
        Ok(format!("sz{}-mt{}-{}", size, mtime, file_name_hash(path)))
    }

    pub fn get_cached_scan(&self, fingerprint: &str) -> Result<Option<CachedJarScan>> {
        let mut stmt = self.conn.prepare(
            "SELECT mod_id, name, version FROM jar_scans WHERE fingerprint = ?1",
        )?;
        let mut rows = stmt.query(params![fingerprint])?;
        let Some(row) = rows.next()? else { return Ok(None); };
        let mod_id: String = row.get::<_, Option<String>>(0)?.unwrap_or_default();
        let name: Option<String> = row.get(1)?;
        let version: Option<String> = row.get(2)?;

        let mut scan = CachedJarScan { mod_id: mod_id.clone(), name, version, ..Default::default() };

        let mut stmt = self.conn.prepare("SELECT item_id FROM jar_items WHERE fingerprint = ?1 ORDER BY item_id")?;
        let rows = stmt.query_map(params![fingerprint], |r| r.get::<_, String>(0))?;
        for r in rows { scan.item_ids.push(r?); }

        let mut stmt = self.conn.prepare("SELECT item_id, name FROM jar_item_names WHERE fingerprint = ?1")?;
        let rows = stmt.query_map(params![fingerprint], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for r in rows { let (k,v)=r?; scan.item_names.insert(k,v); }

        let mut stmt = self.conn.prepare("SELECT item_id, asset_path FROM jar_assets WHERE fingerprint = ?1")?;
        let rows = stmt.query_map(params![fingerprint], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for r in rows {
            let (k,v)=r?;
            scan.item_assets.entry(k).or_default().push(PathBuf::from(v));
        }

        Ok(Some(scan))
    }

    pub fn store_scan(&self, fingerprint: &str, jar_path: &Path, meta: &JarModInfo, scan: &CachedJarScan) -> Result<()> {
        let file_meta = std::fs::metadata(jar_path).ok();
        let mtime = file_meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let size = file_meta.as_ref().map(|m| m.len() as i64).unwrap_or(0);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;

        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM jar_scans WHERE fingerprint=?1", params![fingerprint])?;
        tx.execute("DELETE FROM jar_items WHERE fingerprint=?1", params![fingerprint])?;
        tx.execute("DELETE FROM jar_item_names WHERE fingerprint=?1", params![fingerprint])?;
        tx.execute("DELETE FROM jar_assets WHERE fingerprint=?1", params![fingerprint])?;

        tx.execute(
            "INSERT INTO jar_scans (fingerprint, jar_path, file_size, mtime, mod_id, name, version, scanned_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                fingerprint,
                jar_path.display().to_string(),
                size,
                mtime,
                scan.mod_id,
                scan.name.clone().or(meta.name.clone()),
                scan.version.clone().or(meta.version.clone()),
                now
            ],
        )?;

        {
            let mut stmt = tx.prepare("INSERT OR REPLACE INTO jar_items (fingerprint, mod_id, item_id, kind) VALUES (?1,?2,?3,?4)")?;
            for id in &scan.item_ids {
                let kind = classify_kind(id);
                stmt.execute(params![fingerprint, scan.mod_id, id, kind])?;
            }
        }
        {
            let mut stmt = tx.prepare("INSERT OR REPLACE INTO jar_item_names (fingerprint, item_id, name) VALUES (?1,?2,?3)")?;
            for (id, name) in &scan.item_names {
                stmt.execute(params![fingerprint, id, name])?;
            }
        }
        {
            let mut stmt = tx.prepare("INSERT OR REPLACE INTO jar_assets (fingerprint, item_id, asset_path) VALUES (?1,?2,?3)")?;
            for (id, paths) in &scan.item_assets {
                for p in paths {
                    stmt.execute(params![fingerprint, id, p.display().to_string()])?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn stats(&self) -> Result<DbStats> {
        let jar_scans: i64 = self.conn.query_row("SELECT COUNT(*) FROM jar_scans", [], |r| r.get(0)).unwrap_or(0);
        let item_rows: i64 = self.conn.query_row("SELECT COUNT(*) FROM jar_items", [], |r| r.get(0)).unwrap_or(0);
        let name_rows: i64 = self.conn.query_row("SELECT COUNT(*) FROM jar_item_names", [], |r| r.get(0)).unwrap_or(0);
        let asset_rows: i64 = self.conn.query_row("SELECT COUNT(*) FROM jar_assets", [], |r| r.get(0)).unwrap_or(0);
        let db_size_bytes = std::fs::metadata(&self.path).map(|m| m.len() as i64).unwrap_or(0);
        Ok(DbStats { jar_scans, item_rows, name_rows, asset_rows, db_size_bytes })
    }

    pub fn list_recent_scans(&self, limit: i64) -> Result<Vec<CachedScanRow>> {
        let mut stmt = self.conn.prepare(
            r#"SELECT s.fingerprint, s.jar_path, COALESCE(s.mod_id,''), COALESCE(s.name,''), COALESCE(s.version,''), s.scanned_at,
                      (SELECT COUNT(*) FROM jar_items i WHERE i.fingerprint=s.fingerprint) as item_count,
                      (SELECT COUNT(*) FROM jar_assets a WHERE a.fingerprint=s.fingerprint) as asset_count
               FROM jar_scans s ORDER BY s.scanned_at DESC LIMIT ?1"#,
        )?;
        let rows = stmt.query_map(params![limit], |r| {
            Ok(CachedScanRow {
                fingerprint: r.get(0)?,
                jar_path: r.get(1)?,
                mod_id: r.get(2)?,
                name: r.get(3)?,
                version: r.get(4)?,
                scanned_at: r.get(5)?,
                item_count: r.get(6)?,
                asset_count: r.get(7)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows { out.push(row?); }
        Ok(out)
    }

    pub fn clear_all(&self) -> Result<()> {
        self.conn.execute_batch(
            "DELETE FROM jar_assets; DELETE FROM jar_item_names; DELETE FROM jar_items; DELETE FROM jar_scans; VACUUM;",
        )?;
        Ok(())
    }

    pub fn delete_scan(&self, fingerprint: &str) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM jar_scans WHERE fingerprint=?1", params![fingerprint])?;
        tx.execute("DELETE FROM jar_items WHERE fingerprint=?1", params![fingerprint])?;
        tx.execute("DELETE FROM jar_item_names WHERE fingerprint=?1", params![fingerprint])?;
        tx.execute("DELETE FROM jar_assets WHERE fingerprint=?1", params![fingerprint])?;
        tx.commit()?;
        Ok(())
    }
}

fn classify_kind(id: &str) -> &'static str {
    let s = id.to_lowercase();
    if s.contains("fluid") { "fluid" }
    else if s.contains("block") { "block" }
    else { "item" }
}

fn file_name_hash(path: &Path) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(path.to_string_lossy().as_bytes());
    let out = hasher.finalize();
    hex::encode(&out[..8])
}

pub fn default_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA").map(PathBuf::from).map(|p| p.join("PackBench"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(PathBuf::from).map(|p| p.join("Library/Application Support/PackBench"))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from).map(|p| p.join(".local/share")))
            .map(|p| p.join("packbench"))
    }
}

pub fn default_db_path() -> Option<PathBuf> {
    default_data_dir().map(|p| p.join("mod_cache.sqlite3"))
}

pub fn global_icon_cache_dir() -> Option<PathBuf> {
    default_data_dir().map(|p| p.join("icon-cache"))
}
