//! One disk quota contract for settings, downloads and portable copies. Never evict on save.
use crate::{error::ApiError,state::AppState};
use rusqlite::{Connection, OptionalExtension};
use std::sync::{Arc, atomic::{AtomicU64, Ordering}};
pub(crate) const DEFAULT_MEMORY: u64 = 128 * 1024 * 1024;
pub(crate) const MAX_LIMIT: u64 = 1024_u64.pow(5);
pub(crate) const ARCHIVE_MARKER: &str = ".rmusic-archive";

pub(crate) fn validate_eviction(mode: Option<&str>) -> Result<(), ApiError> {
    if matches!(mode, Some("least_played" | "age_then_least_played" | "manual_only")) {
        Ok(())
    } else {
        Err(ApiError::bad("缓存淘汰策略无效"))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tier { Memory, Ssd, Archive }

pub(crate) fn number(c: &Connection, key: &str) -> rusqlite::Result<Option<u64>> {
    Ok(c.query_row("SELECT value FROM settings WHERE key=?1", [key], |r| r.get::<_, String>(0))
        .optional()?.and_then(|v| serde_json::from_str(&v).ok()))
}

pub(crate) fn archive_limit(c: &Connection) -> rusqlite::Result<Option<u64>> {
    number(c, "archive_limit_bytes")
}

pub(crate) fn tier_limit(c: &Connection, tier: Tier) -> rusqlite::Result<u64> {
    match tier {
        Tier::Memory => Ok(number(c, "audio_memory_limit_bytes")?.unwrap_or(DEFAULT_MEMORY)),
        Tier::Ssd => limit(c),
        Tier::Archive => Ok(archive_limit(c)?.unwrap_or(limit(c)?)),
    }
}

pub(crate) fn tier_used(c: &Connection, tier: Tier) -> rusqlite::Result<u64> {
    let query = match tier {
        Tier::Memory => "SELECT (SELECT COALESCE(SUM(MAX(size,allocated_size)),0) FROM cache_entries WHERE volatile=1)
            +(SELECT COALESCE(SUM(size),0) FROM cache_retired WHERE volatile=1)",
        Tier::Ssd => {
            if archive_limit(c)?.is_none() { return used(c); }
            "SELECT (SELECT COALESCE(SUM(MAX(size,allocated_size)),0) FROM cache_entries WHERE volatile=0 AND content_etag IS NULL)
            +(SELECT COALESCE(SUM(ssd_reserved),0) FROM cache_exports)
            +(SELECT COALESCE(SUM(size),0) FROM cache_retired WHERE volatile=0)"
        },
        Tier::Archive => "SELECT (SELECT COALESCE(SUM(MAX(size,allocated_size)),0) FROM cache_entries WHERE content_etag IS NOT NULL)
            +(SELECT COALESCE(SUM(size),0) FROM cache_exports)
            +(SELECT COALESCE(SUM(size),0) FROM file_bin WHERE storage='cache' AND status IN ('planned','trashed','restoring'))",
    };
    c.query_row(query, [], |row| row.get::<_, i64>(0).map(|n| n.max(0) as u64))
}

pub fn used(c:&Connection)->rusqlite::Result<u64> {
 c.query_row("SELECT (SELECT COALESCE(SUM(MAX(size,allocated_size)),0) FROM cache_entries)+(SELECT COALESCE(SUM(size),0) FROM cache_exports)+(SELECT COALESCE(SUM(size),0) FROM cache_retired)+(SELECT COALESCE(SUM(size),0) FROM file_bin WHERE storage='cache' AND status IN ('planned','trashed','restoring'))",[],|r|r.get::<_,i64>(0).map(|n|n.max(0) as u64))
}
pub fn validate(c:&Connection,limit:u64)->Result<(),ApiError> {
 if !(1..=MAX_LIMIT).contains(&limit) {return Err(ApiError::bad("活动缓存上限须为 1 字节至 1 PiB"));}
 let occupied=tier_used(c,Tier::Ssd)?;
 if limit<occupied {return Err(ApiError(axum::http::StatusCode::CONFLICT,"cache_budget_below_usage".into(),format!("缓存预算不能低于当前占用 {occupied} 字节。请先在音乐库手动清理缓存；回收站也计入占用。")));}
 Ok(())
}

pub(crate) async fn configure_archive(db: &crate::db::Db, ssd: &std::path::Path) -> anyhow::Result<()> {
    let Some(root) = std::env::var_os("RMUSIC_ARCHIVE_DIR").filter(|path| !path.is_empty()) else { return Ok(()); };
    let (saved_root, saved_limit) = db.read(|c| {
        let value = c.query_row("SELECT value FROM settings WHERE key='portable_directory'", [], |r| r.get::<_,String>(0)).optional()?;
        Ok((value.and_then(|value| serde_json::from_str::<std::path::PathBuf>(&value).ok()), archive_limit(c)?))
    }).await?;
    if saved_root.is_some() && saved_limit.is_some() { return Ok(()); }
    let root = std::path::PathBuf::from(root);
    anyhow::ensure!(root.is_absolute(), "RMUSIC_ARCHIVE_DIR 必须是已挂载的绝对路径");
    let root = tokio::fs::canonicalize(saved_root.unwrap_or(root)).await?;
    anyhow::ensure!(root.is_dir() && root != ssd, "活动缓存和长期入库必须使用不同目录");
    let budget = std::env::var("RMUSIC_ARCHIVE_LIMIT_BYTES").ok().filter(|value| !value.is_empty());
    let limit = budget.map(|value| value.parse::<u64>()).transpose()?;
    anyhow::ensure!(limit.is_none_or(|n| (1..=MAX_LIMIT).contains(&n)), "RMUSIC_ARCHIVE_LIMIT_BYTES 须为 1 字节至 1 PiB");
    if saved_limit.is_none() && limit.is_some() {
        tokio::fs::OpenOptions::new().create(true).append(true).open(root.join(ARCHIVE_MARKER)).await?;
    }
    let directory = serde_json::to_string(&root)?;
    db.run(move |c| {
        let tx = c.transaction()?;
        tx.execute("INSERT OR IGNORE INTO settings(key,value) VALUES('portable_directory',?1)", [directory])?;
        if let Some(limit) = limit {
            let enabled = tx.execute("INSERT OR IGNORE INTO settings(key,value) VALUES('archive_limit_bytes',?1)", [limit.to_string()])?;
            if enabled != 0 {
                tx.execute("INSERT OR IGNORE INTO cache_exports(cache_id,status,updated_at)
                    SELECT id,'pending',unixepoch() FROM cache_entries WHERE complete=1 AND content_etag IS NULL
                    AND (manual_retained=1 OR pinned=1)", [])?;
            }
        }
        tx.commit()?;
        Ok(())
    }).await
}
pub fn limit(c: &Connection) -> rusqlite::Result<u64> {
    Ok(number(c, "cache_limit_bytes")?.unwrap_or(2*1024*1024*1024))
}
pub(crate) async fn split(s: &AppState) -> anyhow::Result<bool> {
    s.db.read(|c| Ok(archive_limit(c)?.is_some())).await
}

pub(crate) async fn archive_path_online(s: &AppState, path: &std::path::Path) -> bool {
    let Some(root) = crate::cache_tags::album_archive_root(path) else { return true; };
    if !split(s).await.unwrap_or(true) { return true; }
    root == s.portable_dir().await && root.join(ARCHIVE_MARKER).is_file()
}

pub(crate) struct MemoryStage {
    reserved: Arc<AtomicU64>,
    pub bytes: u64,
}

impl Drop for MemoryStage {
    fn drop(&mut self) { self.reserved.fetch_sub(self.bytes, Ordering::Relaxed); }
}

// Reserve workspace for a complete original or its archive preparation before writing.
// The caller holds cache_lock so reservations and file allocations share the same budget.
pub(crate) async fn memory_stage(s: &AppState, bytes: u64) -> anyhow::Result<Option<MemoryStage>> {
    let Some(root) = s.memory_cache_directory.as_ref() else { return Ok(None); };
    if !split(s).await? { return Ok(None); }
    let reserved = s.memory_staging_bytes.load(Ordering::Relaxed);
    let physical = free_bytes(root).unwrap_or(0).saturating_sub(reserved);
    let bytes = if bytes == 0 {
        // Unindexed originals can start in RAM with the uncommitted space available now.
        let available = s.db.read(move |c| Ok(tier_limit(c, Tier::Memory)?
            .saturating_sub(tier_used(c, Tier::Memory)?.saturating_add(reserved)))).await?;
        available.min(physical)
    } else { bytes };
    if bytes == 0 || physical < bytes {
        return Ok(None);
    }
    if crate::cache_entries::tier_shortfall(s, Tier::Memory, bytes).await?.is_some() {
        return Ok(None);
    }
    s.memory_staging_bytes.fetch_add(bytes, Ordering::Relaxed);
    Ok(Some(MemoryStage { reserved: s.memory_staging_bytes.clone(), bytes }))
}

pub(crate) fn provider_memory_root(s: &AppState, provider: &str) -> Option<std::path::PathBuf> {
    s.memory_cache_directory.as_ref().map(|root| root.join(".provider-media").join(provider))
}

pub(crate) fn memory_root(core: &str) -> Option<std::path::PathBuf> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt;
        let mount = std::env::var_os("RMUSIC_MEMORY_CACHE_DIR").map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from("/dev/shm"));
        let mount = std::fs::canonicalize(mount).ok()?;
        let path = std::ffi::CString::new(mount.as_os_str().as_bytes()).ok()?;
        let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
        if unsafe { libc::statfs(path.as_ptr(), info.as_mut_ptr()) } != 0
            || unsafe { info.assume_init() }.f_type as i64 != 0x01021994 { return None; }
        let root = mount.join(format!("rmusic-{}", crate::auth::hash(core)));
        std::fs::create_dir_all(&root).ok()?;
        return Some(root);
    }
    #[cfg(not(target_os = "linux"))]
    { let _ = core; None }
}

pub(crate) fn free_bytes(path: &std::path::Path) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut info = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        if unsafe { libc::statvfs(path.as_ptr(), info.as_mut_ptr()) } != 0 { return None; }
        let info = unsafe { info.assume_init() };
        Some((info.f_bavail as u64).saturating_mul(info.f_frsize as u64))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetDiskFreeSpaceExW(path: *const u16, available: *mut u64, total: *mut u64, free: *mut u64) -> i32;
        }
        let path: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let mut available = 0;
        let ok = unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut available, std::ptr::null_mut(), std::ptr::null_mut()) };
        (ok != 0).then_some(available)
    }
    #[cfg(not(any(unix, windows)))]
    { let _ = path; None }
}
