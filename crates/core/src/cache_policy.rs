//! Persistent audio caching policy. Missing files wait for playback or an explicit repair.
use crate::state::AppState;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub async fn enabled(s: &AppState) -> bool {
    s.cache_enabled.load(std::sync::atomic::Ordering::Acquire)
}
pub(crate) async fn mode(s: &AppState) -> Value {
    let mode = s.setting("playback_cache_mode", json!("full")).await;
    if mode == "partial" { json!("full") } else { mode }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PlaybackPolicy {
    StreamAll,
    #[default]
    StreamAfterListening,
    StreamManual,
    DownloadFirst,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Retention { Manual, AfterListening, Always }

impl PlaybackPolicy {
    pub(crate) fn retention(self) -> Retention {
        match self {
            Self::StreamAll => Retention::Always,
            Self::StreamAfterListening => Retention::AfterListening,
            Self::StreamManual | Self::DownloadFirst => Retention::Manual,
        }
    }
    pub(crate) fn for_settings(download_first: bool, retention: Retention) -> Self {
        if download_first { return Self::DownloadFirst; }
        match retention {
            Retention::Always => Self::StreamAll,
            Retention::AfterListening => Self::StreamAfterListening,
            Retention::Manual => Self::StreamManual,
        }
    }
}

pub(crate) fn retention_key(source: &str) -> String { format!("provider:{source}:cache_retention") }

fn read_retention(db: &Connection, source: &str) -> rusqlite::Result<Retention> {
    let stored: Option<String> = db.query_row("SELECT value FROM settings WHERE key=?1",
        [retention_key(source)], |row| row.get(0)).optional()?;
    if let Some(policy) = stored.and_then(|s| serde_json::from_str(&s).ok()) { return Ok(policy); }
    Ok(read_policy(db, source)?.retention())
}

pub(crate) async fn retention(s: &AppState, source: &str) -> Retention {
    let source = source.to_owned();
    s.db.read(move |db| Ok(read_retention(db, &source)?)).await.unwrap_or(Retention::Manual)
}

pub(crate) fn key(source: &str) -> String {
    format!("provider:{source}:playback_policy")
}

fn read_policy(db: &Connection, source: &str) -> rusqlite::Result<PlaybackPolicy> {
    let (provider, start, cache): (Option<String>, Option<String>, Option<String>) = db.query_row(
        "SELECT (SELECT value FROM settings WHERE key=?1),
                (SELECT value FROM settings WHERE key='playback_start_mode'),
                (SELECT value FROM settings WHERE key='playback_cache_mode')",
        [key(source)],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    if let Some(policy) = provider.as_deref().and_then(|value| serde_json::from_str(value).ok()) {
        return Ok(policy);
    }
    // Existing clients and plugins still use the shared preference as their fallback.
    Ok(match (start.as_deref(), cache.as_deref()) {
        (Some("\"download_first\""), _) => PlaybackPolicy::DownloadFirst,
        (_, Some("\"all\"")) => PlaybackPolicy::StreamAll,
        (_, Some("\"manual\"")) => PlaybackPolicy::StreamManual,
        _ => PlaybackPolicy::StreamAfterListening,
    })
}

pub(crate) fn initialize(
    db: &Connection, source: &str, options: &[PlaybackPolicy], default: Option<PlaybackPolicy>,
) -> anyhow::Result<()> {
    let Some(first) = options.first().copied() else { return Ok(()); };
    let key = key(source);
    let saved: Option<String> = db.query_row("SELECT value FROM settings WHERE key=?1", [&key], |row| row.get(0)).optional()?;
    let saved = saved.as_deref().and_then(|value| serde_json::from_str::<PlaybackPolicy>(value).ok());
    if saved.is_some_and(|policy| options.contains(&policy)) {
        return Ok(());
    }
    let legacy = read_policy(db, source)?;
    let policy = default.or_else(|| options.contains(&legacy).then_some(legacy)).unwrap_or(first);
    db.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, serde_json::to_string(&policy)?])?;
    Ok(())
}

pub(crate) async fn for_source(s: &AppState, source: &str) -> PlaybackPolicy {
    if source == "local" {
        return PlaybackPolicy::StreamManual;
    }
    let source = source.to_owned();
    s.db.read(move |db| Ok(read_policy(db, &source)?)).await.unwrap_or_default()
}

pub(crate) async fn download_first(s: &AppState, source: &str) -> bool {
    for_source(s, source).await == PlaybackPolicy::DownloadFirst
}

pub(crate) fn defer_archive(tx: &Transaction<'_>, id: &str) -> anyhow::Result<()> {
    let entry = tx.query_row("SELECT e.track_id,e.etag,e.manual_retained FROM cache_entries e
        JOIN cache_exports x ON x.cache_id=e.id WHERE e.id=?1 AND e.content_etag IS NULL
        AND x.status IN ('pending','writing')",
        [id], |r| Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,bool>(2)?))).optional()?;
    if let Some((track, etag, manual)) = entry {
        let quality = etag.as_deref().and_then(|v| v.strip_suffix('"')).and_then(|v| v.rsplit_once("-q"))
            .map_or("best", |(_, quality)| quality);
        let cursor = format!("{track}:{quality}:archive");
        let origin = if manual {"manual"} else {"archive_pending"};
        let payload = json!({"track_id":track,"quality":quality,"origin":origin});
        let job = crate::background::enqueue_tx(tx,"cache_fill",&cursor,&payload,0)?;
        tx.execute("UPDATE jobs SET status='paused',payload=?2,phase='活动文件已释放，重新入库可补齐音频',updated_at=unixepoch()
            WHERE id=?1 AND status NOT IN ('running','completed')",params![job,payload.to_string()])?;
    }
    Ok(())
}

pub(crate) fn heard(tx: &Transaction<'_>, track: &str, duration: f64, before: f64, added: f64) -> anyhow::Result<()> {
    let cutoff = duration * 0.30;
    if duration <= 0. || !duration.is_finite() || before > cutoff || before + added <= cutoff {
        return Ok(());
    }
    let source: Option<String> = tx.query_row(
        "SELECT source FROM tracks WHERE id=?1 AND source<>'local' AND available=1
          AND NOT EXISTS(SELECT 1 FROM cache_entries WHERE track_id=?1 AND complete=1
            AND (content_etag IS NOT NULL OR NOT EXISTS(SELECT 1 FROM settings WHERE key='archive_limit_bytes')))
          AND NOT EXISTS(SELECT 1 FROM settings WHERE key='cache_enabled' AND value='false')",
        [track], |row| row.get(0),
    ).optional()?;
    if let Some(source) = source {
        if read_retention(tx, &source)? != Retention::AfterListening {
            return Ok(());
        }
        crate::background::enqueue_tx(tx, "cache_fill", &format!("{track}:listened"), &json!({"track_id":track,"origin":"listened"}), 0)?;
    }
    Ok(())
}
pub async fn missing(s: &AppState, track: &str) -> anyhow::Result<bool> {
    let track = track.to_owned();
    s.db.run(move |c| Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM cache_entries e LEFT JOIN cache_exports x ON x.cache_id=e.id WHERE e.track_id=?1 AND (x.status='missing' OR EXISTS(SELECT 1 FROM tracks t WHERE t.source='local' AND t.path=e.path AND t.available=0 AND json_type(t.provider_data,'$.cached_from.track_id')='text')))",
        [track], |r| r.get(0))?)).await
}
pub async fn pause(s: &AppState, job: &str, reason: &str) -> anyhow::Result<()> {
    let job = job.to_owned();
    let reason = reason.to_owned();
    s.db.run(move |c| { c.execute("UPDATE jobs SET status='paused',phase=?2,updated_at=unixepoch() WHERE id=?1 AND status NOT IN ('cancelled','completed')", params![job,reason])?; Ok(()) }).await
}
pub async fn schedule(
    s: &AppState,
    track: &str,
    quality: &str,
    origin: &str,
    repair_job: Option<&str>,
    priority: i64,
) -> anyhow::Result<String> {
    anyhow::ensure!(
        enabled(s).await,
        "Core 音频缓存已关闭；播放可直接拉流，补齐任务不会启动"
    );
    crate::library_files::validate_cached(s, track).await?;
    let mut payload = json!({"track_id":track,"quality":quality,"origin":origin});
    if let Some(parent) = repair_job {
        payload["repair_job"] = json!(parent);
    }
    let cursor = if origin == "stream_all" { format!("{track}:{quality}:stream_all") } else { format!("{track}:{quality}") };
    let id = crate::background::enqueue(
        s,
        "cache_fill",
        &cursor,
        payload.clone(),
        priority,
    )
    .await?;
    let key = id.clone();
    let manual = matches!(origin, "manual" | "repair");
    s.db.run(move |c| {
        // A playback read may wake a policy-paused job, but never overrides the user's pause.
        c.execute("UPDATE jobs SET payload=json_patch(payload,?2),status=CASE WHEN status='paused' AND (?3 OR COALESCE(json_extract(payload,'$.manual_pause'),0)=0) THEN 'pending' ELSE status END,next_try=0,updated_at=unixepoch() WHERE id=?1",params![key,payload.to_string(),manual])?;
        Ok(())
    }).await?;
    Ok(id)
}

pub(crate) async fn schedule_stream_all(s: &AppState, track: &str, quality: &str) -> anyhow::Result<()> {
    if !enabled(s).await {
        return Ok(());
    }
    let id = track.to_owned();
    let policy = s.db.read(move |db| {
        let source: Option<String> = db.query_row("SELECT source FROM tracks WHERE id=?1", [id], |row| row.get(0)).optional()?;
        Ok(source.as_deref().map(|source| read_retention(db, source)).transpose()?)
    }).await?;
    if policy == Some(Retention::Always) {
        schedule(s, track, quality, "stream_all", None, 0).await?;
    }
    Ok(())
}
pub async fn guard_fill(s: &AppState, job: &str, payload: &Value) -> anyhow::Result<bool> {
    if !enabled(s).await {
        pause(s, job, "Core 音频缓存已关闭，任务保留且不拉取音源").await?;
        return Ok(false);
    }
    // get_track may have discovered the loss and revoked the old request in SQLite.
    // The worker's captured payload can predate that transaction.
    let key = job.to_owned();
    let explicit=s.db.run(move|c|Ok(c.query_row("SELECT COALESCE(json_extract(payload,'$.origin') IN ('stream_all','listened','manual','repair','archive_pending'),0) FROM jobs WHERE id=?1",[key],|r|r.get::<_,bool>(0)).optional()?.unwrap_or(false))).await?;
    if !explicit && missing(s, payload["track_id"].as_str().unwrap_or("")).await? {
        pause(s, job, "文件缺失，等待后续播放或手动补齐；未自动拉取").await?;
        return Ok(false);
    }
    Ok(true)
}
