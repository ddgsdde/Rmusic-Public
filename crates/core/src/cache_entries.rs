//! Audio cache accounting, retention and removal.
use crate::{
    auth::Auth,
    cache_budget,
    cache_budget::Tier,
    error::{ApiError, ApiResult},
    models::Zone,
    state::AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const FIELDS: &str = "e.id,e.track_id,e.path,e.pinned,e.manual_retained,x.path,
    MAX(e.size,e.allocated_size)+COALESCE(x.size,0),
    EXISTS(SELECT 1 FROM file_bin b WHERE b.storage='cache' AND b.status IN ('planned','trashed','restoring') AND
      (b.cache_id=e.id OR b.original_path=e.path OR b.original_path=x.path OR b.track_id=e.track_id))";
const FROM: &str = "FROM cache_entries e LEFT JOIN track_stats stats ON stats.track_id=e.track_id
    LEFT JOIN cache_exports x ON x.cache_id=e.id
    LEFT JOIN tracks copy ON copy.path=e.path AND copy.source='local'
        AND copy.cached_from_track_id=e.track_id AND copy.id!=e.track_id
    LEFT JOIN track_stats copy_stats ON copy_stats.track_id=copy.id";
const PLAY_COUNT: &str = "COALESCE(stats.play_count,0)+COALESCE(copy_stats.play_count,0)";
const LAST_PLAYED: &str = "COALESCE(MAX(stats.last_played_at,copy_stats.last_played_at),
    stats.last_played_at,copy_stats.last_played_at)";

struct Entry {
    id: String,
    track: String,
    path: String,
    pinned: bool,
    manual: bool,
    export: Option<String>,
    bytes: u64,
    restoring: bool,
}
impl Entry {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            track: row.get(1)?,
            path: row.get(2)?,
            pinned: row.get(3)?,
            manual: row.get(4)?,
            export: row.get(5)?,
            bytes: row.get::<_, i64>(6)?.max(0) as u64,
            restoring: row.get(7)?,
        })
    }
}

#[derive(Default)]
struct Protection {
    active: HashSet<String>,
    playing: HashSet<String>,
    queued: HashSet<String>,
    playlist: HashSet<String>,
    favorite: HashSet<String>,
}
impl Protection {
    async fn live(s: &AppState, zones: &HashMap<String, Zone>) -> Self {
        let mut protection = Self {
            active: s.cache_active.lock().await.keys().cloned().collect(),
            ..Self::default()
        };
        for zone in zones.values() {
            for track in zone.track.iter().filter(|_| zone.status == "playing") {
                Self::protect_track(&mut protection.playing, track);
            }
            let selected = zone.queue.get(zone.queue_index);
            let next = if (zone.status != "stopped" || zone.preparing.is_some()) && zone.repeat != "one" {
                zone.queue.get(zone.queue_index.saturating_add(1))
                    .or_else(|| (zone.repeat == "all" && selected.is_some()).then(|| zone.queue.first()).flatten())
            } else {
                None
            };
            // A preserved queue can hold thousands of entries. Only protect the resume and handoff tracks.
            for track in selected.into_iter().chain(next) {
                Self::protect_track(&mut protection.queued, track);
            }
        }
        protection
    }

    fn protect_track(set: &mut HashSet<String>, track: &crate::models::Track) {
        set.insert(track.id.clone());
        if let Some(original) = track.provider_data["cached_from"]["track_id"].as_str() {
            set.insert(original.to_owned());
        }
    }

    fn with_playlists(mut self, c: &Connection) -> anyhow::Result<Self> {
        (self.playlist, self.favorite) = crate::playlists::protected_track_sets(c)?;
        Ok(self)
    }

    fn reasons(&self, entry: &Entry) -> Vec<&'static str> {
        [
            (entry.pinned, "pinned"),
            (entry.manual, "manual"),
            (self.favorite.contains(&entry.track), "favorite"),
            (self.playlist.contains(&entry.track), "playlist"),
            (self.playing.contains(&entry.track), "playing"),
            (self.queued.contains(&entry.track), "queued"),
            (entry.restoring || self.active.contains(&entry.id), "active"),
        ]
        .into_iter()
        .filter_map(|(protected, reason)| protected.then_some(reason))
        .collect()
    }
}

// Callers serialize cache accounting and mutations with cache_lock.
pub(crate) async fn ensure_capacity(s: &AppState, additional: u64) -> anyhow::Result<bool> {
    Ok(capacity_shortfall(s, additional).await?.is_none())
}

#[derive(Debug)]
pub(crate) struct CapacityShortfall {
    pub required_bytes: u64,
    pub available_bytes: u64,
    pub protected_bytes: u64,
    pub reclaimable_bytes: u64,
}

pub(crate) async fn capacity_shortfall(s: &AppState, additional: u64) -> anyhow::Result<Option<CapacityShortfall>> {
    tier_shortfall(s, Tier::Ssd, additional).await
}

pub(crate) async fn tier_shortfall(s: &AppState, tier: Tier, additional: u64) -> anyhow::Result<Option<CapacityShortfall>> {
    evaluate_capacity(s, tier, additional, true).await
}

pub(crate) async fn check_capacity(s: &AppState, tier: Tier, additional: u64) -> anyhow::Result<bool> {
    Ok(evaluate_capacity(s, tier, additional, false).await?.is_none())
}

async fn evaluate_capacity(s: &AppState, tier: Tier, additional: u64, evict: bool) -> anyhow::Result<Option<CapacityShortfall>> {
    let reserved = if tier == Tier::Memory {
        s.memory_staging_bytes.load(std::sync::atomic::Ordering::Relaxed)
    } else if tier == Tier::Ssd { s.tag_staging_bytes.load(std::sync::atomic::Ordering::Relaxed) } else { 0 };
    let root = match tier {
        Tier::Ssd => Some(s.cache_dir().await),
        Tier::Archive => Some(s.portable_dir().await),
        Tier::Memory => s.memory_cache_directory.clone(),
    };
    // Files elsewhere on an old mount cannot free space on the current destination.
    let physical = if additional==0 {None} else {root.as_deref().and_then(cache_budget::free_bytes).map(|bytes| bytes.saturating_sub(reserved))};
    if let Some(available) = physical.filter(|bytes| *bytes < additional) {
        let budget = s.db.read(move |c| Ok(cache_budget::tier_limit(c,tier)?.saturating_sub(cache_budget::tier_used(c,tier)?.saturating_add(reserved)))).await?;
        return Ok(Some(CapacityShortfall{required_bytes:additional,available_bytes:available.min(budget),protected_bytes:0,reclaimable_bytes:0}));
    }
    if s.db.read(move |c| Ok(cache_budget::tier_used(c, tier)?.saturating_add(reserved).saturating_add(additional) <= cache_budget::tier_limit(c, tier)?)).await? {
        return Ok(None);
    }
    let default = if cache_budget::split(s).await? { "manual_only" } else { "least_played" };
    let policy = s.setting("cache_eviction_mode", json!(default)).await;
    let oldest_first = policy == "age_then_least_played";
    let zones = s.zones.read().await;
    let protection = Protection::live(s, &zones).await;
    let (changed, shortfall) =
        s.db.run(move |c| {
            let split = cache_budget::archive_limit(c)?.is_some();
            let temporary = tier == Tier::Memory || (split && tier == Tier::Ssd);
            let auto_evict = temporary || oldest_first || policy == "least_played";
            let protection = if temporary { protection } else { protection.with_playlists(c)? };
            let (filter, bytes) = match tier {
                Tier::Memory => ("e.volatile=1", "MAX(e.size,e.allocated_size)"),
                Tier::Ssd if split => ("e.volatile=0 AND e.content_etag IS NULL", "MAX(e.size,e.allocated_size)"),
                Tier::Ssd => ("1", "MAX(e.size,e.allocated_size)+COALESCE(x.size,0)"),
                Tier::Archive => ("e.content_etag IS NOT NULL", "MAX(e.size,e.allocated_size)+COALESCE(x.size,0)"),
            };
            let (recent, sort) = if tier == Tier::Archive {
                ("WITH recent AS MATERIALIZED (SELECT track_id,COUNT(*) AS plays FROM play_sessions
                 WHERE counted=1 AND started_at>=(unixepoch()-90*86400)*1000 GROUP BY track_id)",
                format!("COALESCE((SELECT plays FROM recent WHERE track_id=e.track_id),0)
                    +COALESCE((SELECT plays FROM recent WHERE track_id=copy.id),0),
                    COALESCE({LAST_PLAYED},0), e.last_access,e.id"))
            } else if temporary {
                ("", "e.last_access,e.id".to_owned())
            } else {
                ("", format!("aged_at IS NULL,aged_at,{PLAY_COUNT},COALESCE({LAST_PLAYED},e.last_access),e.last_access,e.id"))
            };
            let entries = {
                let mut query = c.prepare(&format!(
                    "{recent} SELECT {FIELDS},{bytes}, COALESCE(x.status IN ('pending','writing'),0), CASE WHEN ?1 AND e.complete=1 AND
                       COALESCE({LAST_PLAYED},e.last_access)<unixepoch()-90*86400
                       THEN COALESCE({LAST_PLAYED},e.last_access) END AS aged_at {FROM} WHERE {filter}
                ORDER BY {sort}"
                ))?;
                let result = query
                    .query_map([oldest_first], |row| {
                        let mut entry = Entry::from_row(row)?;
                        entry.bytes = row.get::<_, i64>(8)?.max(0) as u64;
                        entry.restoring |= temporary && row.get::<_, bool>(9)?;
                        if temporary { entry.manual = false; entry.pinned = false; }
                        Ok(entry)
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                result
            };
            let (eligible, protected): (Vec<_>, Vec<_>) = entries.into_iter()
                .partition(|entry| protection.reasons(entry).is_empty());
            let used = cache_budget::tier_used(c, tier)?.saturating_add(reserved);
            let limit = cache_budget::tier_limit(c, tier)?;
            let mut remaining = used.saturating_add(additional).saturating_sub(limit);
            let reclaimable_bytes = eligible.iter().map(|entry| entry.bytes).sum();
            if remaining > 0 && (!auto_evict || remaining > reclaimable_bytes) {
                return Ok((false, Some(CapacityShortfall {
                    required_bytes: additional, available_bytes: limit.saturating_sub(used),
                    protected_bytes: protected.iter().map(|entry| entry.bytes).sum(),
                    reclaimable_bytes,
                })));
            }
            if !evict { return Ok((false,None)); }
            let mut changed = false;
            for entry in eligible {
                if remaining == 0 {
                    break;
                }
                remove_entry(c, &entry, temporary)?;
                remaining = remaining.saturating_sub(entry.bytes);
                changed = true;
            }
            Ok((changed, None))
        })
        .await?;
    drop(zones);
    if changed {
        s.emit("cache", json!({}));
    }
    Ok(shortfall)
}

fn remove(c: &mut Connection, entry: &Entry) -> anyhow::Result<()> {
    remove_entry(c, entry, false)
}

fn remove_entry(c: &mut Connection, entry: &Entry, defer_archive: bool) -> anyhow::Result<()> {
    let tx = c.transaction()?;
    if defer_archive { crate::cache_policy::defer_archive(&tx, &entry.id)?; }
    tx.execute(
        "UPDATE tracks SET available=0 WHERE source='local'
        AND (cached_from_cache_id=?1 OR ((path=?2 OR path=?3) AND cached_from_present=1))",
        params![entry.id, entry.path, entry.export],
    )?;
    if let Some(path) = &entry.export {
        crate::media::remove_export_directory(&entry.id, path)?;
        crate::cache_tags::remove_sidecars(&tx,&entry.id)?;
    }
    match std::fs::remove_file(&entry.path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    tx.execute("DELETE FROM cache_entries WHERE id=?1", [&entry.id])?;
    tx.commit()?;
    Ok(())
}

pub async fn delete(
    State(s): State<AppState>,
    a: Auth,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    a.require("admin")?;
    let _lock = s.cache_lock.lock().await;
    let archive = s.portable_dir().await;
    let split = cache_budget::split(&s).await?;
    let archive_online = archive.join(cache_budget::ARCHIVE_MARKER).is_file();
    let zones = s.zones.read().await;
    let protection = Protection::live(&s, &zones).await;
    s.db.run(move |c| {
        let entry = c
            .query_row(
                &format!("SELECT {FIELDS} {FROM} WHERE e.id=?1"),
                [id],
                Entry::from_row,
            )
            .optional()?;
        let Some(entry) = entry else {
            return Ok(Err(ApiError::missing()));
        };
        if split && crate::cache_tags::album_archive_root(std::path::Path::new(&entry.path))
            .is_some_and(|root| !archive_online || root != archive) {
            return Ok(Err(ApiError::bad("长期入库磁盘离线或目录已改变")));
        }
        if protection
            .reasons(&entry)
            .iter()
            .any(|reason| matches!(*reason, "playing" | "active"))
        {
            return Ok(Err(ApiError::bad("歌曲正在播放或恢复，暂不能删除")));
        }
        remove(c, &entry)?;
        Ok(Ok(()))
    })
    .await??;
    s.emit("cache", json!({}));
    s.emit("library", json!({"reason":"cache_removed"}));
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn retain_manual(s: &AppState, id: &str) -> anyhow::Result<()> {
    let id = id.to_owned();
    let changed =
        s.db.run(move |c| {
            let changed = c.execute(
                "UPDATE cache_entries SET manual_retained=1 WHERE id=?1 AND manual_retained=0",
                [&id],
            )?;
            if cache_budget::archive_limit(c)?.is_some() { enqueue_archive(c, &id)?; }
            Ok(changed)
        })
        .await?;
    if changed != 0 {
        s.emit("cache", json!({}));
    }
    s.cache_exports_wake.notify_one();
    Ok(())
}

pub(crate) fn enqueue_archive(c: &Connection, id: &str) -> rusqlite::Result<()> {
    c.execute("INSERT INTO cache_exports(cache_id,status,updated_at)
        SELECT id,'pending',unixepoch() FROM cache_entries WHERE id=?1 AND complete=1 AND content_etag IS NULL
        ON CONFLICT(cache_id) DO UPDATE SET status='pending',error=NULL,updated_at=excluded.updated_at
        WHERE status IN ('failed','missing','cancelled')", [id])?;
    Ok(())
}

#[derive(Deserialize)]
pub struct Pin {
    pinned: bool,
}

pub async fn pin(
    State(s): State<AppState>,
    a: Auth,
    Path(id): Path<String>,
    Json(v): Json<Pin>,
) -> ApiResult<Json<Value>> {
    a.require("admin")?;
    let _lock = s.cache_lock.lock().await;
    let key = id.clone();
    if s.db
        .run(move |c| {
            Ok(c.execute(
                "UPDATE cache_entries SET pinned=?2 WHERE id=?1",
                params![key, v.pinned],
            )?)
        })
        .await?
        == 0
    {
        return Err(ApiError::missing());
    }
    s.emit("cache", json!({}));
    Ok(Json(json!({"id":id,"pinned":v.pinned})))
}

#[derive(Clone, Copy, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum CacheScope {
    #[default]
    All,
    Temporary,
    Archive,
}

impl CacheScope {
    fn filter(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Temporary => " AND e.content_etag IS NULL",
            Self::Archive => " AND e.content_etag IS NOT NULL",
        }
    }
}

#[derive(Deserialize)]
pub struct Prune {
    older_than_days: u32,
    #[serde(default)]
    dry_run: bool,
    #[serde(default)]
    scope: CacheScope,
}

pub async fn prune(
    State(s): State<AppState>,
    a: Auth,
    Json(v): Json<Prune>,
) -> ApiResult<Json<Value>> {
    a.require("admin")?;
    if !(1..=36500).contains(&v.older_than_days) {
        return Err(ApiError::bad("清理天数必须在 1–36500 之间"));
    }
    let cutoff = chrono::Utc::now().timestamp() - i64::from(v.older_than_days) * 86400;
    let _lock = s.cache_lock.lock().await;
    let archive = s.portable_dir().await;
    let split = cache_budget::split(&s).await?;
    let archive_online = archive.join(cache_budget::ARCHIVE_MARKER).is_file();
    if split && v.scope == CacheScope::Archive && !archive_online {
        return Err(ApiError::bad("长期入库磁盘未挂载"));
    }
    let zones = s.zones.read().await;
    let protection = Protection::live(&s, &zones).await;
    let dry_run = v.dry_run;
    let apply = move |c: &mut Connection| {
        let protection = protection.with_playlists(c)?;
        let mut eligible = Vec::new();
        let (mut protected_count, mut protected_bytes) = (0, 0);
        {
            let mut query = c.prepare(&format!(
                "SELECT {FIELDS} {FROM}
                WHERE e.complete=1 AND MAX(COALESCE({LAST_PLAYED},0),e.last_access)<?1{}",
                v.scope.filter()
            ))?;
            for entry in query.query_map([cutoff], Entry::from_row)? {
                let entry = entry?;
                if split && crate::cache_tags::album_archive_root(std::path::Path::new(&entry.path))
                    .is_some_and(|root| !archive_online || root != archive) {
                    continue;
                }
                if protection.reasons(&entry).is_empty() {
                    eligible.push(entry);
                } else {
                    protected_count += 1;
                    protected_bytes += entry.bytes;
                }
            }
        }
        let bytes = eligible.iter().map(|entry| entry.bytes).sum::<u64>();
        if dry_run {
            return Ok(
                json!({"dry_run":true,"older_than_days":v.older_than_days,"eligible_count":eligible.len(),
                "reclaimable_bytes":bytes,"protected_count":protected_count,"protected_bytes":protected_bytes}),
            );
        }
        for entry in &eligible {
            remove(c, entry)?;
        }
        Ok(
            json!({"dry_run":false,"older_than_days":v.older_than_days,"deleted_count":eligible.len(),
            "freed_bytes":bytes,"protected_count":protected_count,"used_bytes":cache_budget::used(c)?,
            "limit_bytes":cache_budget::limit(c)?}),
        )
    };
    let result = if dry_run {
        s.db.read(apply).await?
    } else {
        s.db.run(apply).await?
    };
    drop(zones);
    if !dry_run {
        s.emit("cache", json!({}));
    }
    Ok(Json(result))
}

#[derive(Deserialize)]
pub struct CacheList {
    pub limit: Option<usize>,
    #[serde(default)]
    pub offset: usize,
    #[serde(default)]
    pub scope: CacheScope,
}

pub async fn status(
    State(s): State<AppState>,
    a: Auth,
    Query(query): Query<CacheList>,
) -> ApiResult<Json<Value>> {
    a.require("read")?;
    let limit = query.limit.unwrap_or(1000);
    if !(1..=1000).contains(&limit) || query.offset > 1_000_000 {
        return Err(ApiError::bad("缓存列表分页范围无效"));
    }
    let protection = {
        let zones = s.zones.read().await;
        Protection::live(&s, &zones).await
    };
    let mut v = s.db.read(move |c| {
        let protection = protection.with_playlists(c)?;
        let split = cache_budget::archive_limit(c)?.is_some();
        let filter = query.scope.filter();
        let mut q = c.prepare(&format!("SELECT {FIELDS},e.format,e.size,e.complete,e.last_access,e.total_size,
            t.title,t.artist,{PLAY_COUNT},{LAST_PLAYED},x.status,
            CASE WHEN e.content_etag IS NULL THEN x.path ELSE e.path END,x.size,x.error,e.content_etag IS NOT NULL
            {FROM} LEFT JOIN tracks t ON t.id=e.track_id
            WHERE e.complete=1{filter} ORDER BY e.last_access DESC,e.id LIMIT ?1 OFFSET ?2"))?;
        let entries = q.query_map(params![limit as i64, query.offset as i64], |r| {
            let entry = Entry::from_row(r)?;
            let reasons = protection.reasons(&entry);
            let exports = r.get::<_, Option<String>>(17)?.map(|status| {
                Ok::<_, rusqlite::Error>(json!({"status":status,"path":r.get::<_, Option<String>>(18)?,
                    "size":r.get::<_, i64>(19)?,"error":r.get::<_, Option<String>>(20)?}))
            }).transpose()?;
            Ok(json!({
                "id":entry.id,"track_id":entry.track,"pinned":entry.pinned,"manual_retained":entry.manual,
                "protected":!reasons.is_empty(),"protected_reasons":reasons,
                "playlist_protected":reasons.contains(&"playlist")||reasons.contains(&"favorite"),
                "format":r.get::<_,String>(8)?,"size":r.get::<_,i64>(9)?,"complete":r.get::<_,bool>(10)?,
                "last_access":r.get::<_,i64>(11)?,"total_size":r.get::<_,i64>(12)?,
                "title":r.get::<_,Option<String>>(13)?,"artist":r.get::<_,Option<String>>(14)?,
                "play_count":r.get::<_,i64>(15)?,"last_played_at":r.get::<_,Option<i64>>(16)?,
                "exports":exports,"canonical":r.get::<_,bool>(21)?
            }))
        })?.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut protected = [0_u64; 3];
        let mut reclaimable = [0_u64; 3];
        {
            let mut sizes = c.prepare(&format!("SELECT {FIELDS},e.volatile,e.content_etag IS NOT NULL,
                MAX(e.size,e.allocated_size),COALESCE(x.status IN ('pending','writing'),0) {FROM}"))?;
            for entry in sizes.query_map([], |row| {
                let mut entry = Entry::from_row(row)?;
                let tier = if row.get::<_,bool>(8)? {0} else if row.get::<_,bool>(9)? {2} else {1};
                if tier!=2 { entry.bytes=row.get::<_,i64>(10)?.max(0) as u64; }
                Ok((entry,tier,row.get::<_,bool>(11)?))
            })? {
                let (entry,tier,writing) = entry?;
                let kept = if tier==2 || !split { !protection.reasons(&entry).is_empty() } else {
                    writing || entry.restoring || protection.active.contains(&entry.id)
                        || protection.playing.contains(&entry.track) || protection.queued.contains(&entry.track)
                };
                if kept { protected[tier]+=entry.bytes; } else { reclaimable[tier]+=entry.bytes; }
            }
        }
        let reserved = c.query_row("SELECT
            (SELECT COALESCE(SUM(allocated_size),0) FROM cache_entries WHERE volatile=1 AND complete=0),
            (SELECT COALESCE(SUM(allocated_size),0) FROM cache_entries WHERE volatile=0 AND complete=0)
                +(SELECT COALESCE(SUM(ssd_reserved),0) FROM cache_exports),
            (SELECT COALESCE(SUM(size),0) FROM cache_exports WHERE status='writing')",
            [], |r| Ok([r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?]))?;
        let usage = |tier: Tier, index: usize| -> rusqlite::Result<Value> {
            Ok(json!({"used_bytes":cache_budget::tier_used(c,tier)?,
                "limit_bytes":if tier==Tier::Archive {cache_budget::archive_limit(c)?} else {Some(cache_budget::tier_limit(c,tier)?)},
                "reserved_bytes":reserved[index],"protected_bytes":protected[index],"reclaimable_bytes":reclaimable[index]}))
        };
        Ok(json!({
            "entries":entries,"used_bytes":cache_budget::tier_used(c,Tier::Ssd)?,"limit_bytes":cache_budget::limit(c)?,
            "tiers": json!({
                "memory":usage(Tier::Memory,0)?,"ssd":usage(Tier::Ssd,1)?,"archive":usage(Tier::Archive,2)?
            }),
            "total":c.query_row(&format!("SELECT COUNT(*) FROM cache_entries e WHERE complete=1{filter}"),[],|r|r.get::<_,i64>(0))?,
            "portable_bytes":c.query_row("SELECT COALESCE(SUM(size),0) FROM cache_exports",[],|r|r.get::<_,i64>(0))?,
            "retired_bytes":c.query_row("SELECT COALESCE(SUM(size),0) FROM cache_retired",[],|r|r.get::<_,i64>(0))?
        }))
    }).await?;
    v["enabled"] = json!(crate::cache_policy::enabled(&s).await);
    let archive = s.portable_dir().await;
    let ssd = s.cache_dir().await;
    v["portable_directory"] = json!(archive);
    v["directory"] = json!(ssd);
    v["tiers"]["memory"]["available"] = json!(s.memory_cache_directory.is_some());
    let staging = s.memory_staging_bytes.load(std::sync::atomic::Ordering::Relaxed);
    v["tiers"]["memory"]["reserved_bytes"] = json!(v["tiers"]["memory"]["reserved_bytes"].as_u64().unwrap_or_default().saturating_add(staging));
    v["tiers"]["memory"]["free_bytes"] = json!(s.memory_cache_directory.as_deref().and_then(cache_budget::free_bytes));
    v["tiers"]["ssd"]["free_bytes"] = json!(cache_budget::free_bytes(&ssd));
    let archive_available = v["tiers"]["archive"]["limit_bytes"].is_number() && archive.join(cache_budget::ARCHIVE_MARKER).is_file();
    v["tiers"]["archive"]["available"] = json!(archive_available);
    v["tiers"]["archive"]["free_bytes"] = json!(archive_available.then(||cache_budget::free_bytes(&archive)).flatten());
    v["temporary_storage"] = json!("bounded_memory_and_complete_download_staging");
    v["eviction"] = s
        .setting("cache_eviction_mode", json!(if v["tiers"]["archive"]["limit_bytes"].is_number() { "manual_only" } else { "least_played" }))
        .await;
    v["playback_start_mode"] = s.setting("playback_start_mode", json!("stream")).await;
    v["playback_cache_mode"] = crate::cache_policy::mode(&s).await;
    v["capacity_blocked"] = json!(v["tiers"]["ssd"]["free_bytes"]==0 ||
        v["used_bytes"].as_u64().unwrap_or(0) >= v["limit_bytes"].as_u64().unwrap_or(0)
        && v["tiers"]["ssd"]["reclaimable_bytes"]==0);
    Ok(Json(v))
}

pub(crate) async fn maintain(State(s): State<AppState>, a: Auth, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    a.require("admin")?;
    match body["action"].as_str() {
        Some("reclaim") => {
            crate::media::cleanup_incoming(&s).await.map_err(|error| ApiError::bad(error.to_string()))?;
            crate::cache_tags::cleanup_retired(&s).await?;
            let released = crate::cache_tags::recover_exports(&s).await?;
            s.emit("cache",json!({}));
            Ok(Json(json!({"released_reservations":released})))
        }
        Some("check") => {
            let _lock = s.cache_lock.lock().await;
            let split = cache_budget::split(&s).await?;
            let entries = s.db.read(|c| Ok(c.prepare("SELECT id,path,total_size FROM cache_entries
                WHERE complete=1 AND content_etag IS NOT NULL")?.query_map([],|r| {
                Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?.max(0) as u64))
            })?.collect::<rusqlite::Result<Vec<_>>>()?)).await?;
            let total = entries.len();
            let mut unavailable = 0;
            let mut missing = Vec::new();
            for (id, path, bytes) in entries {
                let path = std::path::PathBuf::from(path);
                let needs_repair = match tokio::fs::metadata(&path).await {
                    Ok(file) if file.is_file() && file.len() == bytes => continue,
                    Ok(_) => true,
                    Err(error) => error.kind() == std::io::ErrorKind::NotFound
                        && (split || path.parent().is_some_and(std::path::Path::is_dir)),
                };
                if needs_repair && crate::cache_budget::archive_path_online(&s, &path).await {
                    missing.push(id);
                } else {
                    unavailable += 1;
                }
            }
            let count = missing.len();
            if count > 0 {
                let ids = json!(missing).to_string();
                s.db.run(move |c| {
                    let tx = c.transaction()?;
                    tx.execute("UPDATE cache_entries SET complete=0 WHERE id IN(SELECT value FROM json_each(?1))",[&ids])?;
                    tx.execute("UPDATE cache_exports SET status='missing' WHERE cache_id IN(SELECT value FROM json_each(?1))",[&ids])?;
                    tx.execute("UPDATE tracks SET available=0 WHERE cached_from_cache_id IN(SELECT value FROM json_each(?1))",[&ids])?;
                    tx.commit()?;
                    Ok(())
                }).await?;
                s.emit("cache", json!({}));
                s.emit("library", json!({"reason":"cache_missing"}));
            }
            Ok(Json(json!({"checked":total,"missing":count,"unavailable":unavailable})))
        }
        Some("archive_preview") | Some("archive_relink") => {
            relink_archive(&s, body["action"] == "archive_relink").await.map(Json)
        }
        _ => Err(ApiError::bad("请选择回收残留、检查或重新关联入库文件")),
    }
}

async fn relink_archive(s: &AppState, apply: bool) -> ApiResult<Value> {
    let _lock = s.cache_lock.lock().await;
    let root = s.portable_dir().await;
    if !cache_budget::split(s).await? || !root.join(cache_budget::ARCHIVE_MARKER).is_file() {
        return Ok(json!({"online":false,"found":0,"missing":0,"conflicts":0,"restored":0,"issues":[]}));
    }
    let rows = s.db.read(|c| Ok(c.prepare(
        "SELECT c.id,c.path,c.total_size,COALESCE(t.title,c.track_id)
         FROM cache_entries c JOIN cache_exports x ON x.cache_id=c.id
         LEFT JOIN tracks t ON t.id=c.track_id
         WHERE c.content_etag IS NOT NULL AND x.status IN ('ready','missing')
         AND NOT EXISTS(SELECT 1 FROM file_bin b WHERE b.cache_id=c.id AND b.status IN ('planned','trashed','restoring'))
         ORDER BY c.id",
    )?.query_map([], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?,r.get::<_,String>(3)?)))?
       .collect::<rusqlite::Result<Vec<_>>>()?)).await?;
    let mut paths = HashMap::new();
    for (_,path,_,_) in &rows { *paths.entry(path.clone()).or_insert(0) += 1; }
    let (mut found,mut missing,mut conflicts,mut issues) = (Vec::new(),0,0,Vec::new());
    for (id,path,size,title) in rows {
        let file = std::path::Path::new(&path);
        let reason = if paths[&path] != 1 || !crate::cache_tags::in_album_directory(file, &root) {
            "conflict"
        } else {
            match tokio::fs::metadata(file).await {
                Ok(info) if info.is_file() && size > 0 && info.len() == size as u64 => {
                    found.push(id);
                    continue;
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => "missing",
                _ => "conflict",
            }
        };
        if reason == "missing" { missing += 1; } else { conflicts += 1; }
        if issues.len() < 50 { issues.push(json!({"title":title,"path":path,"reason":reason})); }
    }
    let count = found.len();
    let restored = if apply && count > 0 {
        if !root.join(cache_budget::ARCHIVE_MARKER).is_file() {
            return Err(ApiError::bad("长期入库磁盘离线，请挂载后重试"));
        }
        let ids = json!(found).to_string();
        let changed = s.db.run(move |c| {
            let tx = c.transaction()?;
            let entries = tx.execute("UPDATE cache_entries SET complete=1,size=total_size,allocated_size=total_size
                WHERE id IN (SELECT value FROM json_each(?1)) AND complete=0", [&ids])?;
            tx.execute("UPDATE cache_exports SET status='ready',error=NULL WHERE cache_id IN (SELECT value FROM json_each(?1))", [&ids])?;
            let tracks = tx.execute("UPDATE tracks SET available=1,path=(SELECT c.path FROM cache_entries c WHERE c.id=tracks.cached_from_cache_id)
                WHERE source='local' AND cached_from_cache_id IN (SELECT value FROM json_each(?1)) AND available=0", [&ids])?;
            tx.commit()?;
            Ok(entries.max(tracks))
        }).await?;
        s.emit("cache",json!({}));
        s.emit("library",json!({"reason":"archive_relinked"}));
        changed
    } else { 0 };
    Ok(json!({"online":true,"found":count,"missing":missing,"conflicts":conflicts,"restored":restored,"issues":issues}))
}
