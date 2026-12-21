use anyhow::Result;
use rusqlite::Connection;
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

/// Promote legacy provider fields once, before readers or catalog indexes open.
fn migrate_provider_contract(tx: &rusqlite::Transaction<'_>) -> Result<()> {
    if tx.query_row("SELECT EXISTS(SELECT 1 FROM settings WHERE key='provider_contract_v1')",
        [], |row| row.get::<_, bool>(0))? {
        return Ok(());
    }
    for (legacy, field) in [
        ("album_mid", "release_id"),
        ("artist_mids", "artist_ids"),
        ("qqmusic_metadata", "provider_metadata"),
        ("qq_replay_gain", "provider_replay_gain"),
    ] {
        let legacy = format!("$.{legacy}");
        let field = format!("$.{field}");
        let incoming = if field == "$.provider_replay_gain" {
            "json_set(json_extract(provider_data,?1),'$.excluded_quality','HIRES')"
        } else {
            "json_extract(provider_data,?1)"
        };
        tx.execute(&format!(
            "UPDATE tracks SET provider_data=json_remove(
                CASE WHEN COALESCE(json_type(provider_data,?2),'null')='null'
                    THEN json_set(provider_data,?2,{incoming}) ELSE provider_data END,?1)
             WHERE json_valid(provider_data) AND json_type(provider_data,?1) IS NOT NULL"
        ), rusqlite::params![legacy, field])?;
    }
    tx.execute("UPDATE tracks SET provider_data=json_set(provider_data,'$.provider_metadata.track.id',
        'qqmusic:'||json_extract(provider_data,'$.provider_metadata.mid'))
        WHERE json_valid(provider_data) AND json_extract(provider_data,'$.provider_metadata.source')='qqmusic'
          AND json_type(provider_data,'$.provider_metadata.mid')='text'
          AND json_type(provider_data,'$.provider_metadata.track.id') IS NULL", [])?;
    tx.execute("UPDATE tracks SET cover_url='https:'||substr(cover_url,6) WHERE cover_url GLOB 'http://y.gtimg.cn/*'", [])?;
    let identified = tx.prepare("SELECT * FROM tracks WHERE json_valid(provider_data)
        AND (json_type(provider_data,'$.identifiers.isrc') IS NOT NULL OR json_type(provider_data,'$.identifiers.barcode') IS NOT NULL
           OR json_type(provider_data,'$.identifiers.upc') IS NOT NULL OR json_type(provider_data,'$.isrc') IS NOT NULL
           OR json_type(provider_data,'$.barcode') IS NOT NULL OR json_type(provider_data,'$.upc') IS NOT NULL)")?
        .query_map([], |row| Ok((crate::models::Track::from_row(row)?, row.get::<_,Option<String>>("path")?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (track, path) in identified { crate::music_identity::index(tx,&track,path.as_deref())?; }
    tx.execute_batch("DROP INDEX IF EXISTS tracks_artwork_release;")?;
    tx.execute("INSERT INTO settings(key,value) VALUES('provider_contract_v1','true')", [])?;
    Ok(())
}

#[derive(Clone)]
pub struct Db(pub Arc<Mutex<Connection>>, Arc<Runtime>);
const GENERAL_READERS: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    Write,
    Read,
    Session,
    Catalog,
}

struct Runtime {
    changed: Arc<std::sync::atomic::AtomicU8>,
    jobs_wake: tokio::sync::Notify,
    loudness_wake: tokio::sync::Notify,
    metadata_wake: tokio::sync::Notify,
    playlist_wake: tokio::sync::Notify,
    journal_size_limit: i64,
    readers: Vec<Arc<Mutex<Connection>>>,
    interrupts: Vec<Arc<rusqlite::InterruptHandle>>,
    stop: tokio_util::sync::CancellationToken,
    writer_slot: Arc<tokio::sync::Semaphore>,
    reader_slots: Arc<tokio::sync::Semaphore>,
    session_slot: Arc<tokio::sync::Semaphore>,
    catalog_slot: Arc<tokio::sync::Semaphore>,
    available: Mutex<Vec<usize>>,
    queued: std::sync::atomic::AtomicUsize,
    completed: std::sync::atomic::AtomicU64,
    wait_us: std::sync::atomic::AtomicU64,
    execution_us: std::sync::atomic::AtomicU64,
    max_wait_us: std::sync::atomic::AtomicU64,
}
#[derive(Debug)]
pub struct Busy;
impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("数据库繁忙，请稍后重试")
    }
}
impl std::error::Error for Busy {}
struct Cancellation(Arc<CancelState>);
struct CancelState {
    handle: Arc<rusqlite::InterruptHandle>,
    active: Mutex<bool>,
    cancelled: std::sync::atomic::AtomicBool,
}
impl Drop for Cancellation {
    fn drop(&mut self) {
        use std::sync::atomic::Ordering::SeqCst;
        self.0.cancelled.store(true, SeqCst);
        let active=self.0.active.lock().unwrap();
        if *active {
            self.0.handle.interrupt();
        }
    }
}
struct ReadSlot {
    runtime: Arc<Runtime>,
    index: Option<usize>,
}
impl Drop for ReadSlot {
    fn drop(&mut self) {
        if let Some(index) = self.index {
            self.runtime.available.lock().unwrap().push(index);
        }
    }
}
struct Queued(Arc<Runtime>);
impl Drop for Queued {
    fn drop(&mut self) {
        self.0
            .queued
            .fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Scoped access to connection-local scratch tables. Reader handles are still
/// opened read-only on the main database while query_only is suspended.
pub(crate) fn with_temp_schema<T>(c: &Connection, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let query_only: bool = c.pragma_query_value(None, "query_only", |r| r.get(0))?;
    if !query_only { return f(); }
    c.pragma_update(None, "query_only", false)?;
    let result = f();
    c.pragma_update(None, "query_only", true)?;
    result
}

const SCHEMA_VERSION: i64 = 13;

fn migrate(c: &mut Connection, schema: &str) -> Result<()> {
    let version: i64 = c.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version == SCHEMA_VERSION {
        return Ok(());
    }
    anyhow::ensure!(version < SCHEMA_VERSION, "数据库版本 {version} 高于此 Core 支持的版本");
    let tx = c.transaction()?;
    if version < 1 {
        // Existing unversioned databases may have any of the historical migrations.
        // Add projections before schema indexes are created, then backfill once.
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='tracks' AND type='table')",
            [], |r| r.get::<_, bool>(0))? {
            let columns = tx.prepare("PRAGMA table_xinfo(tracks)")?
                .query_map([], |r| r.get::<_, String>(1))?.collect::<rusqlite::Result<Vec<_>>>()?;
            for (name, definition) in [
                ("release_id", "TEXT"),
                ("release_date", "TEXT NOT NULL DEFAULT ''"),
                ("cached_from_track_id", "TEXT"),
                ("cached_from_source", "TEXT"),
                ("cached_from_cache_id", "TEXT"),
                ("cached_from_present", "INTEGER NOT NULL DEFAULT 0"),
                ("cached_from_cache_id_present", "INTEGER NOT NULL DEFAULT 0"),
                ("catalog_browse_only", "INTEGER NOT NULL DEFAULT 0"),
                ("release_key", "TEXT GENERATED ALWAYS AS (
                    CASE WHEN release_id IS NOT NULL THEN 'release:'||
                        CASE WHEN source='local' THEN COALESCE(cached_from_source,source) ELSE source END||':'||release_id
                    ELSE album_id END) VIRTUAL"),
            ] {
                if !columns.iter().any(|column| column == name) {
                    tx.execute(&format!("ALTER TABLE tracks ADD COLUMN {name} {definition}"), [])?;
                }
            }
        }
        tx.execute_batch(schema)?;
        tx.execute_batch(include_str!("track_projections.sql"))?;
        migrate_unversioned(&tx)?;
        tx.execute_batch("DROP INDEX IF EXISTS tracks_artwork_release;
            CREATE INDEX IF NOT EXISTS jobs_due ON jobs(status,next_try,priority DESC,created_at,id);")?;
        tx.pragma_update(None, "user_version", 1)?;
    }
    if version < 2 {
        // Older native profile responses were stored under a provider-specific key.
        tx.execute("UPDATE catalog_profiles SET automatic=json_remove(CASE
            WHEN json_type(automatic,'$._client_profiles.qqmusic.profile') IS NULL THEN
                json_set(automatic,'$._client_profiles.qqmusic.profile',json_extract(automatic,'$._client_qqmusic_profile'))
            ELSE automatic END,'$._client_qqmusic_profile')
            WHERE json_valid(automatic) AND json_type(automatic,'$._client_qqmusic_profile')='object'", [])?;
        tx.pragma_update(None, "user_version", 2)?;
    }
    if version < 3 {
        tx.execute_batch(include_str!("catalog_suggestions.sql"))?;
        tx.pragma_update(None, "user_version", 3)?;
    }
    if version < 4 {
        tx.execute_batch("CREATE TABLE IF NOT EXISTS dsp_presets(
            id TEXT PRIMARY KEY,user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            name TEXT NOT NULL,config TEXT NOT NULL,updated_at INTEGER NOT NULL,UNIQUE(user_id,name)
        );")?;
        tx.pragma_update(None, "user_version", 4)?;
    }
    if version < 5 {
        let has_version = tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('roots') WHERE name='tag_scan_version')",
            [], |r| r.get::<_,bool>(0))?;
        if !has_version {
            tx.execute_batch("ALTER TABLE roots ADD COLUMN tag_scan_version INTEGER NOT NULL DEFAULT 0;")?;
        }
        tx.pragma_update(None, "user_version", 5)?;
    }
    if version < 6 {
        finish_provider_contract(&tx)?;
        tx.pragma_update(None, "user_version", 6)?;
    }
    if version < 7 {
        tx.execute_batch("UPDATE jobs SET status='cancelled',updated_at=unixepoch()
            WHERE kind='playlist_sync' AND cursor GLOB 'favorites-*' AND status IN ('pending','waiting','interrupted','paused','running');
            DELETE FROM playlist_bindings WHERE local_id GLOB 'favorites-*';")?;
        tx.pragma_update(None, "user_version", 7)?;
    }
    if version < 8 {
        let has_retention = tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('cache_entries') WHERE name='manual_retained')",
            [], |r| r.get::<_, bool>(0))?;
        if !has_retention {
            tx.execute("ALTER TABLE cache_entries ADD COLUMN manual_retained INTEGER NOT NULL DEFAULT 0", [])?;
        }
        tx.pragma_update(None, "user_version", 8)?;
    }
    if version < 9 {
        let has_authentication = tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('provider_accounts') WHERE name='authenticated')",
            [], |r| r.get::<_, bool>(0))?;
        if !has_authentication {
            tx.execute("ALTER TABLE provider_accounts ADD COLUMN authenticated INTEGER", [])?;
        }
        tx.execute("UPDATE settings SET value='\"full\"' WHERE key='playback_cache_mode' AND value='\"partial\"'", [])?;
        crate::artist_credits::migrate(&tx)?;
        tx.pragma_update(None, "user_version", 9)?;
    }
    if version < 10 {
        tx.execute_batch("CREATE TABLE IF NOT EXISTS artist_credit_redirects(
            legacy_id TEXT NOT NULL,artist_id TEXT NOT NULL,PRIMARY KEY(legacy_id,artist_id)
        );")?;
        crate::artist_credits::repair_saved_metadata(&tx)?;
        tx.pragma_update(None, "user_version", 10)?;
    }
    if version < 11 {
        for (table, column, definition) in [
            ("cache_entries","volatile","INTEGER NOT NULL DEFAULT 0"),
            ("cache_exports","ssd_reserved","INTEGER NOT NULL DEFAULT 0"),
            ("cache_exports","ssd_work","TEXT"),
            ("cache_retired","volatile","INTEGER NOT NULL DEFAULT 0"),
        ] {
            if !tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name=?2)",[table,column],|row| row.get::<_,bool>(0))? {
                tx.execute(&format!("ALTER TABLE {table} ADD COLUMN {column} {definition}"),[])?;
            }
        }
        tx.pragma_update(None, "user_version", 11)?;
    }
    if version < 12 {
        tx.execute_batch("CREATE TABLE IF NOT EXISTS lyric_selections(
            user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            track_id TEXT NOT NULL,source TEXT NOT NULL,recording TEXT,PRIMARY KEY(user_id,track_id)
        );")?;
        tx.pragma_update(None, "user_version", 12)?;
    }
    if version < 13 {
        if !tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('playlist_bindings') WHERE name='pull_only')", [], |r| r.get::<_, bool>(0))? {
            tx.execute("ALTER TABLE playlist_bindings ADD COLUMN pull_only INTEGER NOT NULL DEFAULT 0", [])?;
        }
        if !tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('cache_exports') WHERE name='sidecar_dir')", [], |r| r.get::<_, bool>(0))? {
            tx.execute("ALTER TABLE cache_exports ADD COLUMN sidecar_dir TEXT", [])?;
        }
        tx.pragma_update(None, "user_version", 13)?;
    }
    tx.commit()?;
    Ok(())
}

/// Preserve earlier queues and metadata while removing their duplicate provider aliases.
fn finish_provider_contract(tx: &rusqlite::Transaction<'_>) -> Result<()> {
    tx.execute_batch("
        INSERT OR IGNORE INTO settings(key,value)
        SELECT 'provider:qqmusic:quality',CASE value WHEN '\"best\"' THEN '\"native\"'
            WHEN '\"MASTER\"' THEN '\"native\"' ELSE value END
        FROM settings WHERE key='stream_quality' AND json_valid(value)
            AND json_type(value)='text';
        DELETE FROM settings WHERE key='stream_quality';
    ")?;

    fn rename(object: &mut serde_json::Map<String, serde_json::Value>, old: &str, new: &str) {
        if let Some(value) = object.remove(old) {
            if object.get(new).is_none_or(serde_json::Value::is_null) {
                object.insert(new.into(), value);
            }
        }
    }
    fn normalize(row: &mut serde_json::Value) {
        match row {
            serde_json::Value::Object(object) => {
                rename(object, "album_mid", "release_id");
                rename(object, "artist_mids", "artist_ids");
                rename(object, "qqmusic_metadata", "provider_metadata");
                rename(object, "mid", "id");
                for item in object.values_mut() { normalize(item); }
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(normalize),
            _ => {}
        }
    }
    for (table,column) in [
        ("tracks","provider_data"), ("zones","data"), ("catalog_pages","data"),
        ("catalog_profiles","automatic"), ("artist_metadata","data"),
    ] {
        let rows=tx.prepare(&format!("SELECT rowid,{column} FROM {table} WHERE
            instr({column},'\"album_mid\"')>0 OR instr({column},'\"artist_mids\"')>0 OR
            instr({column},'\"qqmusic_metadata\"')>0 OR instr({column},'\"mid\"')>0"))?
            .query_map([], |r| Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut update=tx.prepare(&format!("UPDATE {table} SET {column}=?1 WHERE rowid=?2"))?;
        for (id,raw) in rows {
            let Ok(mut data)=serde_json::from_str::<serde_json::Value>(&raw) else {continue};
            normalize(&mut data);
            if table=="tracks" && data["provider_metadata"]["source"]=="qqmusic" {
                let metadata=&mut data["provider_metadata"];
                if metadata["track"]["id"].is_null() && metadata["track"].is_object() {
                    if let Some(id)=metadata["id"].as_str() {
                        metadata["track"]["id"]=serde_json::json!(format!("qqmusic:{id}"));
                    }
                }
            }
            update.execute(rusqlite::params![data.to_string(),id])?;
        }
    }
    tx.execute_batch("DROP TRIGGER IF EXISTS tracks_project_provider_insert;
        DROP TRIGGER IF EXISTS tracks_project_provider_update;")?;
    tx.execute_batch(include_str!("track_projections.sql"))?;
    Ok(())
}

fn migrate_unversioned(conn: &rusqlite::Transaction<'_>) -> Result<()> {
    let job_columns = conn
        .prepare("PRAGMA table_info(jobs)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (name, definition) in [
        ("payload", "TEXT NOT NULL DEFAULT '{}'"),
        ("priority", "INTEGER NOT NULL DEFAULT 0"),
        ("phase", "TEXT NOT NULL DEFAULT ''"),
        ("updated_at", "INTEGER NOT NULL DEFAULT 0"),
        ("next_try", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        if !job_columns.iter().any(|column| column == name) {
            conn.execute(
                &format!("ALTER TABLE jobs ADD COLUMN {name} {definition}"),
                [],
            )?;
        }
    }
    let has_allocated = conn
        .prepare("PRAGMA table_info(cache_entries)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .iter()
        .any(|name| name == "allocated_size");
    if !has_allocated {
        conn.execute(
            "ALTER TABLE cache_entries ADD COLUMN allocated_size INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
        let entries = conn
            .prepare("SELECT id,path,size FROM cache_entries")?
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (id, path, size) in entries {
            let allocated = std::fs::metadata(path)
                .map(|m| m.len() as i64)
                .unwrap_or(size);
            conn.execute(
                "UPDATE cache_entries SET allocated_size=?2 WHERE id=?1",
                rusqlite::params![id, allocated.max(size)],
            )?;
        }
    }
    let download_columns = conn
        .prepare("PRAGMA table_info(downloads)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if !download_columns
        .iter()
        .any(|column| column == "source_etag")
    {
        conn.execute("ALTER TABLE downloads ADD COLUMN source_etag TEXT", [])?;
    }
    let cache_columns = conn
        .prepare("PRAGMA table_info(cache_entries)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (name, definition) in [
        ("single_file", "INTEGER NOT NULL DEFAULT 0"),
        ("content_etag", "TEXT"),
    ] {
        if !cache_columns.iter().any(|column| column == name) {
            conn.execute(
                &format!("ALTER TABLE cache_entries ADD COLUMN {name} {definition}"),
                [],
            )?;
        }
    }
    let export_columns = conn
        .prepare("PRAGMA table_info(cache_exports)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if !export_columns
        .iter()
        .any(|column| column == "finalize_single")
    {
        conn.execute(
            "ALTER TABLE cache_exports ADD COLUMN finalize_single INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    let device_columns = conn
        .prepare("PRAGMA table_info(devices)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (name, definition) in [
        ("removed", "INTEGER NOT NULL DEFAULT 0"),
        ("removed_zones", "TEXT NOT NULL DEFAULT '[]'"),
    ] {
        if !device_columns.iter().any(|column| column == name) {
            conn.execute(
                &format!("ALTER TABLE devices ADD COLUMN {name} {definition}"),
                [],
            )?;
        }
    }
    let playlist_columns = conn
        .prepare("PRAGMA table_info(playlists)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if !playlist_columns.iter().any(|name| name == "smart_query") {
        conn.execute("ALTER TABLE playlists ADD COLUMN smart_query TEXT", [])?;
    }
    let claim_columns = conn
        .prepare("PRAGMA table_info(listen_claims)")?
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if !claim_columns.iter().any(|name| name == "timing_version") {
        conn.execute(
            "ALTER TABLE listen_claims ADD COLUMN timing_version INTEGER NOT NULL DEFAULT 1",
            [],
        )?;
    }
    // One-time compact metadata snapshot for already aggregated history; no audio scan.
    let migrated: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM settings WHERE key='listening_metadata_v1')",
        [],
        |r| r.get(0),
    )?;
    if !migrated {
        conn.execute("INSERT OR IGNORE INTO listening_metadata(track_id,album,album_artist,source) SELECT t.id,t.album,CASE WHEN trim(t.album_artist)='' THEN t.artist ELSE t.album_artist END,COALESCE(json_extract(t.provider_data,'$.cached_from.source'),t.source) FROM (SELECT DISTINCT track_id FROM daily_stats) d JOIN tracks t ON t.id=d.track_id",[])?;
        conn.execute(
            "INSERT OR IGNORE INTO settings(key,value) VALUES('listening_metadata_v1','true')",
            [],
        )?;
    }
    migrate_provider_contract(conn)?;
    conn.execute("UPDATE tracks SET provider_data=provider_data WHERE provider_data<>'{}'", [])?;
    crate::media_assets::migrate(conn)?;
    crate::media_assets::repair_metadata_covers(conn)?;
    crate::album_artwork::migrate(conn)?;
    crate::cached_artwork::migrate(conn)?;
    crate::source_observation::migrate(conn)?;
    Ok(())
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        let mut conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let (pragmas, schema) = include_str!("schema.sql").split_once("-- Schema\n")
            .expect("schema configuration boundary");
        conn.execute_batch(pragmas)?;
        let journal_size_limit = conn.pragma_query_value(None, "journal_size_limit", |r| r.get(0))?;
        let local_filesystem = crate::operations::local_database_filesystem(path);
        if local_filesystem {
            conn.execute_batch("PRAGMA mmap_size=67108864;")?;
        }
        migrate(&mut conn, schema)?;
        // Optional, rebuildable per-account snapshots, including existing v13 installations.
        conn.execute_batch("CREATE TABLE IF NOT EXISTS personal_exploration(
            user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            day TEXT NOT NULL, picks TEXT NOT NULL, requested INTEGER NOT NULL,
            checked_at INTEGER NOT NULL, PRIMARY KEY(user_id,day));")?;
        // Optional UI data has no dependencies on the library schema. Ensure it
        // also exists on already-current v13 installations without breaking rollback.
        conn.execute_batch("CREATE TABLE IF NOT EXISTS login_art(id INTEGER PRIMARY KEY CHECK(id=1), digest TEXT NOT NULL, data BLOB NOT NULL);")?;
        let mut interrupts = vec![Arc::new(conn.get_interrupt_handle())];
        let mut readers = Vec::new();
        for _ in 0..GENERAL_READERS + 2 {
            let reader = Connection::open_with_flags(
                path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                    | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            reader.busy_timeout(std::time::Duration::from_secs(5))?;
            reader.execute_batch("PRAGMA foreign_keys=ON; PRAGMA query_only=ON; PRAGMA cache_size=-16384; PRAGMA temp_store=MEMORY;")?;
            if local_filesystem {
                reader.execute_batch("PRAGMA mmap_size=67108864;")?;
            }
            interrupts.push(Arc::new(reader.get_interrupt_handle()));
            readers.push(Arc::new(Mutex::new(reader)));
        }
        let changed = Arc::new(std::sync::atomic::AtomicU8::new(0));
        let updates = changed.clone();
        conn.update_hook(Some(move |_, _: &str, table: &str, _| {
            let signal=match table {
                "jobs"=>1, "metadata_queue"|"settings"|"plugins"|"provider_accounts"=>2,
                "playlist_bindings"=>4, _=>0,
            };
            if signal!=0 {updates.fetch_or(signal,std::sync::atomic::Ordering::Relaxed);}
        }))?;
        Ok(Self(
            Arc::new(Mutex::new(conn)),
            Arc::new(Runtime {
                changed,
                jobs_wake: Default::default(),
                loudness_wake: Default::default(),
                metadata_wake: Default::default(),
                playlist_wake: Default::default(),
                journal_size_limit,
                readers,
                interrupts,
                stop: Default::default(),
                writer_slot: Arc::new(tokio::sync::Semaphore::new(1)),
                reader_slots: Arc::new(tokio::sync::Semaphore::new(GENERAL_READERS)),
                session_slot: Arc::new(tokio::sync::Semaphore::new(1)),
                catalog_slot: Arc::new(tokio::sync::Semaphore::new(1)),
                available: Mutex::new((0..GENERAL_READERS).collect()),
                queued: 0.into(),
                completed: 0.into(),
                wait_us: 0.into(),
                execution_us: 0.into(),
                max_wait_us: 0.into(),
            }),
        ))
    }
    pub(crate) fn jobs_wake(&self) -> &tokio::sync::Notify { &self.1.jobs_wake }
    pub(crate) fn loudness_wake(&self) -> &tokio::sync::Notify { &self.1.loudness_wake }
    pub(crate) fn metadata_wake(&self) -> &tokio::sync::Notify { &self.1.metadata_wake }
    pub(crate) fn playlist_wake(&self) -> &tokio::sync::Notify { &self.1.playlist_wake }
    pub(crate) fn journal_size_limit(&self) -> i64 { self.1.journal_size_limit }
    #[track_caller]
    pub fn run<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> impl std::future::Future<Output=Result<T>> + '_ {
        self.execute(Access::Write, std::panic::Location::caller(), f)
    }
    /// Read-only WAL snapshots: aggregate and paginated reads never monopolize the writer.
    #[track_caller]
    pub fn read<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> impl std::future::Future<Output=Result<T>> + '_ {
        self.execute(Access::Read, std::panic::Location::caller(), f)
    }
    /// Keep small session lookups independent of catalog reads.
    #[track_caller]
    pub fn read_session<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> impl std::future::Future<Output=Result<T>> + '_ {
        self.execute(Access::Session, std::panic::Location::caller(), f)
    }
    /// Serialize large catalog scans away from playback reads.
    #[track_caller]
    pub fn read_catalog<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> impl std::future::Future<Output=Result<T>> + '_ {
        self.execute(Access::Catalog, std::panic::Location::caller(), f)
    }
    async fn execute<T: Send + 'static>(
        &self,
        access: Access,
        caller: &'static std::panic::Location<'static>,
        f: impl FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        use std::sync::atomic::Ordering::Relaxed;
        let runtime = self.1.clone();
        let account_scope=crate::accounts::scope::current();
        if self.is_closed() {
            anyhow::bail!("核心正在停止");
        }
        let before = runtime.queued.fetch_add(1, Relaxed);
        let queued = Queued(runtime.clone());
        if before >= 256 {
            return Err(Busy.into());
        }
        let started = std::time::Instant::now();
        let gate = match access {
            Access::Write => runtime.writer_slot.clone(),
            Access::Read => runtime.reader_slots.clone(),
            Access::Session => runtime.session_slot.clone(),
            Access::Catalog => runtime.catalog_slot.clone(),
        };
        let wait_seconds = if access == Access::Catalog { 30 } else { 5 };
        let permit = tokio::time::timeout(std::time::Duration::from_secs(wait_seconds), gate.acquire_owned())
            .await
            .map_err(|_| Busy)??;
        if self.is_closed() {
            anyhow::bail!("核心正在停止");
        }
        let shared_index = if access == Access::Read {
            Some(
                runtime
                    .available
                    .lock()
                    .unwrap()
                    .pop()
                    .expect("reader semaphore and pool agree"),
            )
        } else {
            None
        };
        let index = match access {
            Access::Session => Some(GENERAL_READERS),
            Access::Catalog => Some(GENERAL_READERS + 1),
            Access::Read | Access::Write => shared_index,
        };
        let read = index.is_some();
        let conn = index
            .map(|i| runtime.readers[i].clone())
            .unwrap_or_else(|| self.0.clone());
        let cancel_state = index.map(|i| {
            Arc::new(CancelState {
                handle: runtime.interrupts[i + 1].clone(),
                active: Mutex::new(false),
                cancelled: false.into(),
            })
        });
        let cancellation = cancel_state.clone().map(Cancellation);
        let slot = ReadSlot {
            runtime: runtime.clone(),
            index: shared_index,
        };
        let (cancel_tx, mut cancel_rx) = tokio::sync::oneshot::channel::<()>();
        let result = tokio::task::spawn_blocking(move || {
            let _account_scope=crate::accounts::scope::enter_blocking(account_scope);
            let _permit = permit;
            let _queued = queued;
            let _slot = slot;
            if matches!(
                cancel_rx.try_recv(),
                Err(tokio::sync::oneshot::error::TryRecvError::Closed)
            ) || (read && runtime.stop.is_cancelled()) {
                anyhow::bail!("database request cancelled");
            }
            let mut connection = conn
                .lock()
                .map_err(|_| anyhow::anyhow!("database lock poisoned"))?;
            let wait = started.elapsed().as_micros().min(u64::MAX as u128) as u64;
            runtime.wait_us.fetch_add(wait, Relaxed);
            runtime.max_wait_us.fetch_max(wait, Relaxed);
            let execution = std::time::Instant::now();
            let result = if read {
                connection.execute_batch("BEGIN DEFERRED")?;
                if let Some(state) = &cancel_state {
                    *state.active.lock().unwrap()=true;
                }
                let value = if cancel_state
                    .as_ref()
                    .is_some_and(|s| s.cancelled.load(std::sync::atomic::Ordering::SeqCst))
                {
                    Err(anyhow::anyhow!("database read cancelled"))
                } else {
                    f(&mut connection)
                };
                if let Some(state) = &cancel_state {
                    // Finish every in-flight interrupt before rolling the snapshot back.
                    *state.active.lock().unwrap()=false;
                }
                let end = connection.execute_batch("ROLLBACK");
                match (value, end) {
                    (Ok(value), Ok(())) => Ok(value),
                    (Err(error), _) => Err(error),
                    (_, Err(error)) => Err(error.into()),
                }
            } else {
                let value = f(&mut connection);
                // Readers see committed changes when the worker wakes.
                let updates=runtime.changed.swap(0,Relaxed);
                if updates&1!=0 { runtime.jobs_wake.notify_one(); runtime.loudness_wake.notify_one(); }
                if updates&2!=0 { runtime.metadata_wake.notify_one(); }
                if updates&4!=0 { runtime.playlist_wake.notify_one(); }
                value
            };
            runtime.execution_us.fetch_add(
                execution.elapsed().as_micros().min(u64::MAX as u128) as u64,
                Relaxed,
            );
            runtime.completed.fetch_add(1, Relaxed);
            if execution.elapsed().as_millis()>250 || wait>1_000_000 {
                tracing::warn!(file=caller.file(),line=caller.line(),read,wait_ms=wait/1000,execution_ms=execution.elapsed().as_millis() as u64,"slow database operation");
            }
            result
        })
        .await?;
        drop(cancel_tx);
        drop(cancellation);
        result
    }
    pub fn is_closed(&self) -> bool {
        self.1.stop.is_cancelled()
    }
    pub(crate) async fn stopped(&self) { self.1.stop.cancelled().await; }
    /// Stop admission and interrupt running SQLite statements before Tokio joins blocking workers.
    #[cfg(test)]
    pub fn shutdown(&self) {
        self.1.stop.cancel();
        for handle in &self.1.interrupts {
            handle.interrupt();
        }
    }
    pub(crate) async fn shutdown_gracefully(&self) -> Result<()> {
        self.1.stop.cancel();
        for handle in &self.1.interrupts[1..] { handle.interrupt(); }
        // Read snapshots must release their WAL end marks. Admitted writes keep
        // the writer permit until they have committed or rolled back.
        let _writer = self.1.writer_slot.acquire().await?;
        let _readers = self.1.reader_slots.acquire_many(GENERAL_READERS as u32).await?;
        let _session = self.1.session_slot.acquire().await?;
        let _catalog = self.1.catalog_slot.acquire().await?;
        let conn = self.0.clone();
        tokio::task::spawn_blocking(move || {
            let c = conn.lock().map_err(|_| anyhow::anyhow!("database lock poisoned"))?;
            // Run optimize first so any statistics writes are checkpointed too.
            c.execute_batch("PRAGMA optimize;")?;
            let (busy, wal_frames, checkpointed): (i64, i64, i64) = c.query_row(
                "PRAGMA wal_checkpoint(TRUNCATE)", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            anyhow::ensure!(busy == 0, "SQLite 停机 checkpoint 未排空 WAL ({checkpointed}/{wal_frames})");
            tracing::info!(wal_frames, checkpointed, "SQLite shutdown checkpoint complete");
            Ok(())
        }).await?
    }
    pub fn metrics(&self) -> serde_json::Value {
        use std::sync::atomic::Ordering::Relaxed;
        let r = &self.1;
        serde_json::json!({"queued_or_running":r.queued.load(Relaxed),"completed":r.completed.load(Relaxed),"wait_us":r.wait_us.load(Relaxed),"max_wait_us":r.max_wait_us.load(Relaxed),"execution_us":r.execution_us.load(Relaxed),"read_connections":r.readers.len(),"queue_limit":256})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn graceful_shutdown_drains_the_writer_and_truncates_the_wal() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("library.db");
        let db = Db::open(&path).unwrap();
        let (started, ready) = tokio::sync::oneshot::channel();
        let (finish, wait) = std::sync::mpsc::channel();
        let writer = tokio::spawn({
            let db = db.clone();
            async move { db.run(move |c| {
                let tx = c.transaction()?;
                tx.execute("INSERT INTO settings VALUES('committed_at_shutdown','true')", [])?;
                started.send(()).unwrap();
                wait.recv()?;
                tx.commit()?;
                Ok(())
            }).await }
        });
        ready.await.unwrap();
        assert!(path.with_extension("db-wal").metadata().unwrap().len() > 0);
        let closing = tokio::spawn({
            let db = db.clone();
            async move { db.shutdown_gracefully().await }
        });
        db.stopped().await;
        assert!(!closing.is_finished());
        assert!(db.run(|_| Ok(())).await.is_err());
        finish.send(()).unwrap();
        writer.await.unwrap().unwrap();
        closing.await.unwrap().unwrap();
        assert_eq!(path.with_extension("db-wal").metadata().unwrap().len(), 0);
        let reopened = Connection::open(&path).unwrap();
        assert_eq!(reopened.query_row("SELECT value FROM settings WHERE key='committed_at_shutdown'", [],
            |r| r.get::<_,String>(0)).unwrap(), "true");
        assert_eq!(reopened.query_row("PRAGMA quick_check", [], |r| r.get::<_,String>(0)).unwrap(), "ok");
    }

    #[test]
    fn login_art_existing_database_reopens_without_replacing_art() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("library.db");
        drop(Db::open(&path).unwrap());
        Connection::open(&path).unwrap().execute_batch("DROP TABLE login_art").unwrap();
        let db = Db::open(&path).unwrap();
        db.0.lock().unwrap().execute("INSERT INTO login_art VALUES(1, 'abc', x'00')", []).unwrap();
        drop(db);
        let db = Db::open(&path).unwrap();
        assert_eq!(db.0.lock().unwrap().query_row("SELECT digest FROM login_art WHERE id=1", [], |r|r.get::<_,String>(0)).unwrap(), "abc");
    }
    #[test]
    fn version_eight_reindexes_artist_credits_and_migrates_cache_policy() {
        let mut c = Connection::open_in_memory().unwrap();
        let (pragmas, schema) = include_str!("schema.sql").split_once("-- Schema\n").unwrap();
        c.execute_batch(pragmas).unwrap();
        migrate(&mut c, schema).unwrap();
        c.execute_batch("ALTER TABLE provider_accounts DROP COLUMN authenticated;
            DELETE FROM settings WHERE key='artist_credits_v3';
            INSERT INTO settings(key,value) VALUES('artist_credits_v2','true'),('playback_cache_mode','\"partial\"');
            INSERT INTO tracks(id,title,artist,album,album_artist,source,format,recording_id,created_at)
                VALUES('old','Scared to Be Lonely','Martin Garrix & Dua Lipa','','','local','flac','old',0);
            INSERT INTO track_artists(track_id,artist_id,name,position) VALUES('old','merged','Martin Garrix & Dua Lipa',0);
            PRAGMA user_version=8;").unwrap();
        for _ in 0..2 {
            migrate(&mut c, schema).unwrap();
            let mut credits = c.prepare("SELECT name FROM track_artists WHERE track_id='old' ORDER BY position").unwrap();
            let names = credits.query_map([], |r| r.get::<_, String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
            assert_eq!(names, ["Martin Garrix", "Dua Lipa"]);
            assert_eq!(c.query_row("SELECT value FROM settings WHERE key='playback_cache_mode'", [],
                |r| r.get::<_, String>(0)).unwrap(), "\"full\"");
        }
    }

    #[test]
    fn unversioned_provider_data_projects_once_and_updates_without_reopening() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("library.db");
        let raw = Connection::open(&path).unwrap();
        raw.execute_batch(include_str!("schema.sql")).unwrap();
        raw.execute("DROP TRIGGER IF EXISTS tracks_project_provider_insert", []).unwrap();
        raw.execute("DROP TRIGGER IF EXISTS tracks_project_provider_update", []).unwrap();
        raw.execute("INSERT INTO tracks(id,title,artist,album,album_artist,source,format,recording_id,created_at,provider_data)
            VALUES('legacy','T','A','B','A','local','flac','R',0,?1)",
            [r#"{"album_mid":"release-a","release_date":"2015-02-03","cached_from":{"track_id":"origin","source":"example","cache_id":"cache-1"},"catalog_browse_only":true}"#]).unwrap();
        drop(raw);

        let db = Db::open(&path).unwrap();
        {
            let c = db.0.lock().unwrap();
            assert_eq!(c.pragma_query_value(None,"user_version",|r|r.get::<_,i64>(0)).unwrap(), SCHEMA_VERSION);
            let projected = c.query_row("SELECT release_key,release_date,cached_from_track_id,catalog_browse_only FROM tracks WHERE id='legacy'", [], |r|
                Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,bool>(3)?))).unwrap();
            assert_eq!(projected, ("release:example:release-a".into(),"2015-02-03".into(),"origin".into(),true));
            c.execute("UPDATE tracks SET provider_data='{}' WHERE id='legacy'", []).unwrap();
        }
        drop(db);
        let db = Db::open(&path).unwrap();
        let c = db.0.lock().unwrap();
        assert!(c.query_row("SELECT release_id IS NULL AND cached_from_track_id IS NULL AND catalog_browse_only=0 FROM tracks WHERE id='legacy'", [], |r| r.get::<_,bool>(0)).unwrap());
    }
    #[tokio::test]
    async fn cancelled_and_shutdown_reads_interrupt_sql_and_release_all_slots() {
        let temp = tempfile::tempdir().unwrap();
        let db = Db::open(&temp.path().join("db")).unwrap();
        for shutdown in [false, true] {
            let clone = db.clone();
            let (start, ready) = tokio::sync::oneshot::channel();
            let task = tokio::spawn(async move {
                clone.read(move|c|{let _=start.send(());c.query_row("WITH RECURSIVE n(v) AS(SELECT 0 UNION ALL SELECT v+1 FROM n WHERE v<10000000000) SELECT SUM(v) FROM n",[],|r|Ok(r.get::<_,i64>(0)?)).map_err(Into::into)}).await
            });
            ready.await.unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            if shutdown {
                db.shutdown();
                assert!(task.await.unwrap().is_err());
            } else {
                task.abort();
                let _ = task.await;
            }
            tokio::time::timeout(std::time::Duration::from_secs(2), async {
                while db.metrics()["queued_or_running"] != 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
            if !shutdown {
                assert_eq!(
                    db.read(|c| Ok(c.query_row("SELECT 1", [], |r| r.get::<_, i64>(0))?))
                        .await
                        .unwrap(),
                    1
                );
            }
        }
        assert!(db.run(|_| Ok(())).await.is_err());
    }
    #[tokio::test]
    async fn wal_readers_keep_snapshot_while_writer_commits_and_cannot_mutate() {
        let temp = tempfile::tempdir().unwrap();
        let db = Db::open(&temp.path().join("db")).unwrap();
        db.run(|c| {
            c.execute("INSERT INTO settings VALUES('test','1')", [])?;
            Ok(())
        })
        .await
        .unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let reader = db.clone();
        let task = tokio::spawn(async move {
            reader
                .read(move |c| {
                    let first: String =
                        c.query_row("SELECT value FROM settings WHERE key='test'", [], |r| {
                            r.get(0)
                        })?;
                    tx.send(()).unwrap();
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    let second: String =
                        c.query_row("SELECT value FROM settings WHERE key='test'", [], |r| {
                            r.get(0)
                        })?;
                    assert_eq!(first, second);
                    Ok(())
                })
                .await
        });
        tokio::task::spawn_blocking(move || rx.recv().unwrap())
            .await
            .unwrap();
        tokio::time::timeout(
            std::time::Duration::from_millis(150),
            db.run(|c| {
                c.execute("UPDATE settings SET value='2' WHERE key='test'", [])?;
                Ok(())
            }),
        )
        .await
        .unwrap()
        .unwrap();
        task.await.unwrap().unwrap();
        assert!(db
            .read(|c| {
                c.execute("UPDATE settings SET value='3'", [])?;
                Ok(())
            })
            .await
            .is_err());
        assert_eq!(
            db.read(|c| Ok(c.query_row(
                "SELECT value FROM settings WHERE key='test'",
                [],
                |r| r.get::<_, String>(0)
            )?))
            .await
            .unwrap(),
            "2"
        );
        assert_eq!(db.metrics()["queued_or_running"], 0);
    }
    #[tokio::test]
    async fn cancelled_queued_work_does_not_execute_or_hold_budget() {
        let temp = tempfile::tempdir().unwrap();
        let db = Db::open(&temp.path().join("db")).unwrap();
        let hold = db.1.writer_slot.clone().acquire_owned().await.unwrap();
        let clone = db.clone();
        let task = tokio::spawn(async move {
            clone
                .run(|c| {
                    c.execute("INSERT INTO settings VALUES('cancelled','true')", [])?;
                    Ok(())
                })
                .await
        });
        tokio::task::yield_now().await;
        task.abort();
        let _ = task.await;
        drop(hold);
        assert_eq!(db.metrics()["queued_or_running"], 0);
        assert!(!db
            .read(|c| Ok(c.query_row(
                "SELECT EXISTS(SELECT 1 FROM settings WHERE key='cancelled')",
                [],
                |r| r.get::<_, bool>(0)
            )?))
            .await
            .unwrap());
    }
    #[tokio::test]
    async fn disk_full_rolls_back_atomically_and_recovers_after_capacity_returns() {
        let temp = tempfile::tempdir().unwrap();
        let db = Db::open(&temp.path().join("db")).unwrap();
        let result = db
            .run(|c| {
                c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA max_page_count=1;")?;
                let tx = c.transaction()?;
                tx.execute(
                    "INSERT INTO settings VALUES('uncommitted',zeroblob(1048576))",
                    [],
                )?;
                tx.commit()?;
                Ok(())
            })
            .await;
        assert!(result.is_err());
        assert!(result
            .unwrap_err()
            .downcast_ref::<rusqlite::Error>()
            .is_some());
        db.run(|c| {
            c.execute_batch("PRAGMA max_page_count=2147483646")?;
            c.execute("INSERT INTO settings VALUES('recovered','yes')", [])?;
            Ok(())
        })
        .await
        .unwrap();
        assert!(!db
            .read(|c| Ok(c.query_row(
                "SELECT EXISTS(SELECT 1 FROM settings WHERE key='uncommitted')",
                [],
                |r| r.get::<_, bool>(0)
            )?))
            .await
            .unwrap());
    }
}
