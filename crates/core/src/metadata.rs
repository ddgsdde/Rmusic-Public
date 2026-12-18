//! Provider metadata enrichment. File tags and manual edits remain authoritative.
use crate::{db::Db,state::AppState};
use anyhow::Result;
use rusqlite::{params,OptionalExtension};
use serde_json::{json,Value};
use std::time::Duration;
const JOB_ID:&str="metadata-enrichment";
const MISSING_FIELDS:&str="(COALESCE(json_extract(t.provider_data,'$.provider_metadata.matched'),0)=0
    OR NULLIF(t.cover_url,'') IS NULL OR COALESCE(t.lyrics,'')='' OR t.release_date=''
    OR COALESCE(json_extract(t.provider_data,'$.genre'),json_extract(t.provider_data,'$.provider_metadata.background.genre'),'')='')";
use std::sync::atomic::Ordering;
pub async fn backfill(axum::extract::State(s):axum::extract::State<AppState>, a:crate::auth::Auth)->crate::error::ApiResult<axum::Json<Value>> {
    a.require("admin")?;
    let owned=crate::library_storage::predicate("owned")?;
    let (albums,job)=s.db.run(move|c| {
        let tx=c.transaction()?;
        let albums=tx.execute(&format!("INSERT INTO metadata_queue(album_id,status,attempts,next_try,metadata)
            SELECT DISTINCT t.album_id,'pending',0,0,json_object('backfill',1) FROM tracks t
            WHERE t.available=1 AND {owned} AND {MISSING_FIELDS}
            ON CONFLICT(album_id) DO UPDATE SET status='pending',attempts=0,next_try=0,metadata=excluded.metadata
            WHERE metadata_queue.status NOT IN ('running','pending') OR
                  (metadata_queue.status='pending' AND COALESCE(json_extract(metadata_queue.metadata,'$.backfill'),0)=0)"),[])?;
        let job=crate::background::enqueue_tx(&tx,"catalog_scrape","manual",&json!({"manual":true}),-20)?;
        tx.commit()?;
        Ok((albums,job))
    }).await?;
    s.emit("jobs",json!({}));
    Ok(axum::Json(json!({"albums_queued":albums,"job_id":job})))
}
pub fn frontend_busy(s:&AppState)->bool {
    s.plugin.frontend_busy()
}
struct Foreground(AppState);
impl Drop for Foreground {
    fn drop(&mut self){
        self.0.foreground_last_activity.store(chrono::Utc::now().timestamp(),Ordering::Relaxed);
        if self.0.foreground_requests.fetch_sub(1,Ordering::Release)==1 {
            self.0.db.metadata_wake().notify_one();
        }
    }
}
pub async fn foreground_priority(axum::extract::State(s):axum::extract::State<AppState>,request:axum::extract::Request,next:axum::middleware::Next)->axum::response::Response {
    let path=request.uri().path();
    let polling=request.method()==axum::http::Method::GET
        && (["/zones","/cache","/downloads"].iter().any(|suffix|path.ends_with(suffix))||path.rsplit('/').nth(1)==Some("zones"));
    let passive=polling||["/discovery","/jobs","/status","/events","/events/ticket","/bridge/events","/endpoints","/endpoints/browser","/progress"].iter().any(|suffix|path.ends_with(suffix));
    let _foreground=if passive {None} else {
        s.foreground_requests.fetch_add(1,Ordering::AcqRel);
        s.plugin.yield_background();
        Some(Foreground(s))
    };
    next.run(request).await
}
pub(crate) fn manual(value:&Value)->bool {
    value["manual_metadata"]==true || value["source"]=="manual" || value["manual"]==true
        || value.get("fields").and_then(Value::as_object).is_some_and(|v|v.values().any(manual))
}
async fn initialize(db:&Db)->Result<()> {
    db.run(|c|{
        c.execute("UPDATE metadata_queue SET status='pending' WHERE status='running'",[])?;
        c.execute("UPDATE metadata_queue SET status='pending',attempts=0,next_try=0 WHERE metadata LIKE '%musicbrainz%'",[])?;
        c.execute("CREATE INDEX IF NOT EXISTS metadata_due ON metadata_queue(status,next_try,album_id)",[])?;
        c.execute("INSERT OR IGNORE INTO jobs(id,kind,status,created_at)VALUES(?1,'metadata','idle',?2)",params![JOB_ID,chrono::Utc::now().timestamp()])?;
        Ok(())
    }).await
}
async fn progress(s:&AppState,status:&str,error:Option<&str>)->Result<()> {
    let status=status.to_owned();let error=error.map(str::to_owned);
    let event=s.db.run(move|c|write_progress(c,&status,error.as_deref())).await?;
    if let Some(event) = event { s.emit("jobs", event); }
    Ok(())
}
fn write_progress(c: &rusqlite::Connection, status: &str, error: Option<&str>) -> Result<Option<Value>> {
    let (done,total):(i64,i64)=c.query_row("SELECT COALESCE(SUM(status IN ('complete','no_match','manual','failed')),0),COUNT(*) FROM metadata_queue",[],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let changed = c.execute(
        "UPDATE jobs SET status=?1,processed=?2,total=?3,error=?4,updated_at=unixepoch()
         WHERE id=?5 AND COALESCE(json_extract(payload,'$.manual_pause'),0)=0
           AND (status IS NOT ?1 OR processed IS NOT ?2 OR total IS NOT ?3 OR error IS NOT ?4)",
        params![status, done, total, error, JOB_ID],
    )?;
    Ok((changed != 0).then(|| json!({"id":JOB_ID,"kind":"metadata","status":status,"processed":done,"total":total,"error":error})))
}
async fn claim(db:&Db)->Result<Option<(String,i64)>> {
    db.run(|c|{
        let tx=c.transaction()?;
        let row=tx.query_row("SELECT album_id,attempts FROM metadata_queue WHERE status IN ('pending','retry') AND next_try<=?1 ORDER BY next_try,album_id LIMIT 1",[chrono::Utc::now().timestamp()],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?))).optional()?;
        if let Some((id,_))=&row {tx.execute("UPDATE metadata_queue SET status='running',attempts=attempts+1 WHERE album_id=?1",[id])?;}
        tx.commit()?;Ok(row)
    }).await
}
pub async fn save_track(s:&AppState,id:String,result:Value)->Result<bool> {
    let provider=result["source"].as_str().filter(|id|crate::connectors::valid_id(id)).unwrap_or("").to_owned();
    if result["matched"]!=true||provider.is_empty(){return Ok(false);}
    s.db.run(move|c|{
        let tx=c.transaction()?;
        let row=tx.query_row("SELECT provider_data,cover_url,recording_id,source,artist_id,artist FROM tracks WHERE id=?1",[&id],|r|
            Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,String>(2)?,
                r.get::<_,String>(3)?,r.get::<_,String>(4)?,r.get::<_,String>(5)?))).optional()?;
        let Some((data,cover,recording,source,artist_id,artist))=row else {return Ok(false);};
        let mut data:Value=serde_json::from_str(&data).unwrap_or(json!({}));
        if manual(&data){return Ok(false);}
        if crate::music_identity::isrc(&data).zip(crate::music_identity::isrc(&result["track"]["provider_data"]))
            .is_some_and(|(local, remote)| local != remote) { return Ok(false); }
        if !data.is_object(){data=json!({});}
        let lyrics=result["lyrics"].as_str().filter(|text|crate::lyric_cache::valid_text(text)).unwrap_or("");
        if result["match_scope"] == "recording" {
            if lyrics.trim().is_empty() { return Ok(false); }
            data["provider_lyrics"]=json!({"source":provider,"recording":result["recording"]});
            let changed=tx.execute("UPDATE tracks SET provider_data=?1,lyrics=?2 WHERE id=?3 AND COALESCE(lyrics,'')=''",
                params![data.to_string(),lyrics,id])?;
            tx.commit()?;
            return Ok(changed > 0);
        }
        data["provider_metadata"]=result.clone();
        let cover=cover.filter(|s|!s.is_empty()).or_else(||result["track"]["cover_url"].as_str().filter(|url|url.starts_with("https://")).map(str::to_owned));
        let cover=cover.map(|url|crate::media_assets::register(&tx,&url).unwrap_or(url));
        tx.execute("UPDATE tracks SET provider_data=?1,cover_url=?2,recording_id=?3,lyrics=CASE WHEN lyrics IS NULL OR lyrics='' THEN ?4 ELSE lyrics END WHERE id=?5",params![data.to_string(),cover,recording,lyrics,id])?;
        if let Some(matched)=result["artists"].as_array().and_then(|artists|artists.iter().find(|value|value["name"].as_str().is_some_and(|name|name.trim().to_lowercase()==artist.trim().to_lowercase()))) {
            let image=matched["image_url"].as_str().filter(|url|url.starts_with("https://"));
            let value=json!({"source":provider,"image_url":image,"description":matched["description"],"provider_artist_id":matched["id"]});
            tx.execute("INSERT INTO artist_metadata(artist_id,data)VALUES(?1,?2) ON CONFLICT(artist_id)DO UPDATE SET data=json_patch(artist_metadata.data,excluded.data)",params![artist_id,value.to_string()])?;
        }
        let mut updated=tx.query_row("SELECT * FROM tracks WHERE id=?1",[&id],crate::models::Track::from_row)?;
        if source==provider && result["track"]["id"]==id && !crate::library_query::known_album(&updated.album) {
            if let Some(album)=result["track"]["album"].as_str().filter(|v|crate::library_query::known_album(v)) {
                updated.album=album.to_owned();
                if let Some(artist)=result["track"]["album_artist"].as_str().filter(|v|!v.is_empty()){updated.album_artist=artist.into();}
                crate::library::upsert(&tx,&updated,None,None,0,0,None,None)?;
            }
        }
        if !crate::artist_credits::reconcile(&tx,&mut updated,&result)? {crate::artist_credits::index(&tx,&updated)?;}
        if let Some(key)=crate::artist_credits::release_key(&updated.source,&updated.provider_data){crate::album_artwork::refresh(&tx,&key)?;}
        tx.commit()?;Ok(true)
    }).await
}
async fn enrich(s:&AppState,id:String,attempts:i64)->Result<bool> {
    let album=id.clone();
    let owned=crate::library_storage::predicate("owned").map_err(|e|anyhow::anyhow!(e.2))?;
    let (backfill,tracks)=s.db.read(move|c|{
        let backfill=c.query_row("SELECT COALESCE(json_extract(metadata,'$.backfill'),0) FROM metadata_queue WHERE album_id=?1",[&album],|r|r.get::<_,bool>(0))?;
        let scope=if backfill {format!("AND {owned} AND {MISSING_FIELDS}")}else{String::new()};
        let tracks=c.prepare(&format!("SELECT t.* FROM tracks t WHERE t.album_id=?1 AND t.available=1 {scope}"))?
            .query_map([album],crate::models::Track::from_row)?.collect::<Result<Vec<_>,_>>()?;
        Ok((backfill,tracks))
    }).await?;
    let providers = crate::connectors::ordered_metadata_providers(s).await;
    anyhow::ensure!(!providers.is_empty(), "尚无已启用的资料连接器");
    let provider = providers[0].clone();
    let mut matched = 0;
    let mut updated = 0;
    let mut failures = 0;
    for track in tracks {
        if manual(&track.provider_data) { continue; }
        if track.provider_data["provider_metadata"]["matched"] == true && !backfill {
            matched += 1;
            continue;
        }
        let paused = s.db.read(|c| Ok(c.query_row(
            "SELECT COALESCE(json_extract(payload,'$.manual_pause'),0) FROM jobs WHERE id=?1",
            [JOB_ID], |row| row.get::<_, bool>(0))?)).await?;
        if paused || s.resources.over_budget() || frontend_busy(s) {
            defer_album(s, id).await?;
            return Ok(false);
        }
        let mut transient_failure = false;
        let mut recording_only = None;
        let mut edition_saved = false;
        for source in &providers {
            let epoch = crate::provider_session::start(s, source).await.map_err(|e| anyhow::anyhow!(e.2))?;
            let key = format!("metadata:{source}:{epoch}:{}", track.id);
            if let Some(miss) = s.provider_misses.lock().await.get(&key) {
                transient_failure |= miss.is_some();
                continue;
            }
            match s.plugin.background_metadata(source, json!({"track":track,"track_id":track.id,"catalog_strict":true,"recording_fallback":recording_only.is_none()})).await {
                Ok(result) if result["matched"] == true && result["source"] == *source => {
                    crate::provider_session::validate(s, source, epoch).await.map_err(|e| anyhow::anyhow!(e.2))?;
                    if result["match_scope"] == "recording" {
                        recording_only.get_or_insert(result);
                        continue;
                    }
                    if save_track(s, track.id.clone(), result).await? {
                        matched += 1;
                        updated += 1;
                        edition_saved = true;
                        transient_failure = false;
                        break;
                    }
                }
                Ok(result) if result["matched"] == false => s.provider_misses.lock().await.remember(key, None, 900),
                Ok(_) => {},
                Err(error) if error.1 == "background_deferred" => {
                    defer_album(s, id).await?;
                    return Ok(false);
                }
                Err(error) => {
                    transient_failure = true;
                    let ttl = if error.1.contains("rate_limit") { 60 } else { 15 };
                    s.provider_misses.lock().await.remember(key, Some(error), ttl);
                }
            }
        }
        if let Some(result) = recording_only {
            if save_track(s, track.id.clone(), result).await? {
                updated += 1;
                matched += usize::from(!edition_saved);
            }
        }
        failures += usize::from(transient_failure);
        if transient_failure { break; }
        tokio::time::sleep(Duration::from_millis(1100)).await;
    }
    s.db.run(move|c|{
        let status=if failures>0 {if attempts>=4{"failed"}else{"retry"}}else if matched>0{"complete"}else{"no_match"};
        let next=if failures>0{chrono::Utc::now().timestamp()+60*(attempts+1)}else{0};
        c.execute("UPDATE metadata_queue SET status=?1,next_try=?2,metadata=?3 WHERE album_id=?4",params![status,next,json!({"source":provider,"matched":matched,"failures":failures,"backfill":backfill}).to_string(),id])?;Ok(())
    }).await?;
    if updated > 0 {
        s.refresh_queue_metadata().await?;
        s.emit("library", json!({"reason":"provider_metadata"}));
    }
    Ok(failures > 0)
}

async fn defer_album(s: &AppState, id: String) -> Result<()> {
    s.db.run(move |c| {
        c.execute("UPDATE metadata_queue SET status='pending',attempts=MAX(attempts-1,0) WHERE album_id=?1",[id])?;
        Ok(())
    }).await
}
pub fn spawn(s: AppState) {
    tokio::spawn(async move {
        if initialize(&s.db).await.is_err() {return;}
        let mut upstream_retry=None;
        while !s.db.is_closed() {
            let wake=s.db.metadata_wake().notified();
            tokio::pin!(wake);
            wake.as_mut().enable();
            let delay = if let Some(retry)=upstream_retry.filter(|until:&tokio::time::Instant|*until>tokio::time::Instant::now()) {
                retry.saturating_duration_since(tokio::time::Instant::now())
            } else {
                upstream_retry=None;
                metadata_tick(&s,&mut upstream_retry).await
            };
            if delay.is_zero() {continue;}
            tokio::select! {
                _ = &mut wake => {},
                _ = tokio::time::sleep(delay) => {},
                _ = s.db.stopped() => break,
            }
        }
    });
}

async fn metadata_tick(s:&AppState, retry:&mut Option<tokio::time::Instant>)->Duration {
    let enabled=s.setting("metadata_enabled",json!(true)).await==true;
    if !enabled||frontend_busy(s) {
        let _=progress(s,"paused",None).await;
        return Duration::from_secs(if enabled {4} else {300});
    }
    let available=s.db.read(|c| {
        let manual:bool=c.query_row("SELECT COALESCE(json_extract(payload,'$.manual_pause'),0) FROM jobs WHERE id=?1",[JOB_ID],|r|r.get(0))?;
        let due=c.query_row("SELECT MIN(next_try-unixepoch()) FROM metadata_queue WHERE status IN ('pending','retry')",
            [],|r|r.get::<_,Option<i64>>(0))?;
        Ok((manual,due))
    }).await;
    match available {
        Ok((true,_))=>return Duration::from_secs(300),
        Ok((false,None))=>{let _=progress(s,"idle",None).await;return Duration::from_secs(300);}
        Ok((false,Some(due))) if due>0=>return Duration::from_secs(due.min(300) as u64),
        Err(_)=>return Duration::from_secs(10),
        _=>{}
    }
    if crate::connectors::metadata_provider(s,"").await.is_err() {
        let _=progress(s,"waiting_provider",Some("启用资料连接器后补全资料")).await;
        return Duration::from_secs(300);
    }
    let Ok(_resource)=s.resources.background(s,16*1024*1024,false).await else {
        return Duration::from_secs(10);
    };
    let Ok(Some((id,attempts)))=claim(&s.db).await else {return Duration::from_secs(10);};
    let _=progress(s,"running",None).await;
    match enrich(s,id,attempts).await {
        Ok(true)=>{
            let _=progress(s,"waiting_provider",Some("匿名资料请求失败，暂停一分钟后重试")).await;
            *retry=Some(tokio::time::Instant::now()+Duration::from_secs(60));
            Duration::from_secs(60)
        }
        Err(error)=>{
            tracing::warn!(%error,"metadata enrichment interrupted");
            let _=progress(s,"error",Some("资料更新中断，重启后恢复")).await;
            Duration::from_secs(10)
        }
        _=>Duration::ZERO,
    }
}
#[cfg(test)]mod tests {
    use super::*;
    #[test]fn manual_fields_remain_authoritative(){assert!(manual(&json!({"manual_metadata":true})));assert!(manual(&json!({"fields":{"artist":{"source":"manual"}}})));assert!(!manual(&json!({"source":"qqmusic"})));}
    #[tokio::test]
    async fn unchanged_idle_and_paused_states_do_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("library.db")).unwrap();
        initialize(&db).await.unwrap();
        db.run(|c| {
            for (status,error) in [("idle",None),("paused",None),("waiting_provider",Some("等待资料"))] {
                write_progress(c,status,error)?;
                c.execute("UPDATE jobs SET updated_at=1 WHERE id=?1",[JOB_ID])?;
                let changes = c.total_changes();
                assert!(write_progress(c,status,error)?.is_none());
                assert_eq!(c.total_changes(),changes);
            }
            assert!(write_progress(c,"waiting_provider",Some("连接器已变化"))?.is_some());
            Ok(())
        }).await.unwrap();
    }

}
