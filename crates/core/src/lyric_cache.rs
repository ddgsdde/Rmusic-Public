//! Shared lyric documents survive restarts. Cancellation of one controller must
//! not kill the shared plugin RPC or force the next controller to start again.
use crate::{error::{ApiError,ApiResult},models::Track,state::AppState};
use rusqlite::{params,OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::{Arc,Mutex,OnceLock,Weak};
use tokio::time::{timeout_at, Duration, Instant};
const MAX_DOCUMENT:usize=1024*1024;
pub(crate) fn valid_text(text: &str) -> bool {
    text.len() <= MAX_DOCUMENT
        && !text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        && !text.lines().any(|line| {
            let line = line.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
            let Some(tag) = line.strip_prefix('<') else { return false; };
            tag.starts_with(['?', '!'])
                || tag.strip_prefix('/').unwrap_or(tag).starts_with(|c: char| c.is_ascii_alphabetic())
                    && tag.contains('>')
        })
}

fn valid_document(value: &Value) -> bool {
    fn text(value: &Value) -> bool { value.as_str().is_some_and(valid_text) }
    fn time(value: &Value) -> bool { value.as_f64().is_some_and(|n| n.is_finite() && n >= 0.0) }
    matches!(value["format"].as_str(), Some("plain" | "lrc" | "enhanced_lrc"))
        && text(&value["text"])
        && ["translation", "romanization"].iter().all(|key| value[*key].is_null() || text(&value[*key]))
        && value.get("offset_ms").is_none_or(|v| v.as_f64().is_some_and(f64::is_finite))
        && value.get("source").is_none_or(Value::is_string)
        && value.get("translations").is_none_or(|v| v.as_array().is_some_and(|rows| {
            rows.iter().all(|row| row["id"].is_string() && text(&row["text"]))
        }))
        && value.get("word_timing").is_none_or(|v| v.as_array().is_some_and(|lines| {
            lines.iter().all(|line| time(&line["time"]) && text(&line["text"])
                && line["words"].as_array().is_some_and(|words| !words.is_empty() && words.iter().all(|word|
                    time(&word["time"]) && time(&word["duration"]) && text(&word["text"]))))
        }))
}
fn gate(key:String)->Arc<tokio::sync::Mutex<()>> {
 static GATES:OnceLock<Mutex<std::collections::HashMap<String,Weak<tokio::sync::Mutex<()>>>>>=OnceLock::new();
 let mut gates=GATES.get_or_init(Default::default).lock().unwrap();gates.retain(|_,v|v.strong_count()>0);
 if let Some(g)=gates.get(&key).and_then(Weak::upgrade){return g;}let g=Arc::new(tokio::sync::Mutex::new(()));gates.insert(key,Arc::downgrade(&g));g
}
async fn cached(s:&AppState,key:String)->ApiResult<Option<(Value,i64,bool)>> {
 Ok(s.db.read(move|c|Ok(c.query_row("SELECT document,expires,nonempty FROM lyric_documents WHERE id=?1",[key],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,bool>(2)?))).optional()?.map(|(raw,at,nonempty)|Ok::<_,serde_json::Error>((serde_json::from_str::<Value>(&raw)?,at,nonempty))).transpose()?.filter(|(doc,_,_)|valid_document(doc)))).await?)
}
pub(crate) async fn supports_public_lyrics(s: &AppState, source: &str) -> bool {
    crate::connectors::manifest(s, source).await.is_ok_and(|manifest|
        manifest["capabilities"].as_array().is_some_and(|caps| caps.iter().any(|cap| cap == "lyric_lookup_v1")))
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub source: Option<String>,
    pub recording: Option<String>,
}

async fn available(s: &AppState, source: &str) -> bool {
    crate::accounts::scope::online_allowed(source)
        && supports_public_lyrics(s, source).await
}

pub async fn selection(s: &AppState, user: String, id: String) -> ApiResult<Selection> {
    Ok(s.db.read(move |c| {
        Ok(c.query_row("SELECT source,recording FROM lyric_selections WHERE user_id=?1 AND track_id=?2",
            params![user, id], |row| Ok(Selection { source: row.get(0)?, recording: row.get(1)? }))
            .optional()?.unwrap_or_default())
    }).await?)
}

pub async fn set_selection(s: &AppState, t: Track, user: String, choice: Selection) -> ApiResult<Selection> {
    if let Some(source) = &choice.source {
        if source != "@original" && !available(s, source).await {
            return Err(ApiError::bad("歌词来源暂不可用"));
        }
    }
    if let Some(id) = &choice.recording {
        let source = choice.source.as_deref().filter(|source| *source != "@original")
            .ok_or_else(|| ApiError::bad("请先选择歌词插件"))?;
        let offered = get_from(s.clone(), t.clone(), Some(source), None, Lookup::Normal).await?;
        if !recording_id(id) || !offered["match"]["candidates"].as_array()
            .is_some_and(|choices| choices.iter().any(|item| item["id"] == *id)) {
            return Err(ApiError::bad("该录音不在当前候选中，请重查歌词"));
        }
    }
    let id = t.id;
    let (event_user, event_track) = (user.clone(), id.clone());
    let saved = s.db.run(move |c| {
        if let Some(source) = &choice.source {
            c.execute("INSERT INTO lyric_selections(user_id,track_id,source,recording) VALUES(?1,?2,?3,?4)
                ON CONFLICT(user_id,track_id) DO UPDATE SET source=excluded.source,recording=excluded.recording",
                params![user, id, source, choice.recording])?;
        } else {
            c.execute("DELETE FROM lyric_selections WHERE user_id=?1 AND track_id=?2", params![user, id])?;
        }
        Ok(choice)
    }).await?;
    s.emit("lyric_selection", json!({"user_id":event_user,"track_id":event_track}));
    Ok(saved)
}

fn recording_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.bytes().all(|c| c.is_ascii_alphanumeric() || b"_:-".contains(&c))
}

fn empty() -> Value { json!({"format":"plain","text":"","source":"local","offset_ms":0}) }

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Lookup { Normal, Refresh, Cached }

fn timing_rank(doc: &Value) -> u8 {
    if doc["word_timing"].as_array().is_some_and(|rows| !rows.is_empty()) { 3 }
    else if has_timing(doc) { 2 }
    else if has_content(doc) { 1 }
    else { 0 }
}

async fn pick(s: &AppState, track: &Track, source: Option<&str>, recording: Option<&str>, mode: Lookup) -> ApiResult<Value> {
    get_from(s.clone(), track.clone(), source, recording, mode).await
}

pub(crate) async fn get(s: AppState, t: Track, query: Option<String>, choice: Selection, mode: Lookup) -> ApiResult<Value> {
    // Controllers can stop waiting at 15s. All lookups share one budget;
    // get_from keeps the shared worker alive to populate the cache after it.
    let start = Instant::now();
    let deadline = start + Duration::from_secs(12);
    let explicit = query.as_deref().filter(|source| !source.is_empty());
    let cache_only = mode == Lookup::Cached;
    let automatic = explicit.is_none() && choice.source.is_none();
    let default = s.setting("default_lyric_source", Value::Null).await;
    let preferred = explicit.or(choice.source.as_deref()).or(default.as_str());
    let selected_recording = choice.recording.as_deref().filter(|_| preferred == choice.source.as_deref());
    let mut outcome = Value::Null;
    let mut doc = empty();
    let mut original_error = None;
    let mut best = 4;
    let requested = preferred.filter(|source| *source != "@original");
    if requested.is_some_and(|source| !crate::connectors::valid_id(source)) {
        return Err(ApiError::bad("歌词来源无效"));
    }
    let primary = async {
        let source = requested?;
        if !available(&s, source).await {
            return None;
        }
        Some(pick(&s, &t, Some(source), selected_recording, mode).await)
    };
    let original = pick(&s, &t, None, None, mode);
    let alternate = async {
        let native = t.provider_data["cached_from"]["source"].as_str().unwrap_or(&t.source);
        let public = crate::connectors::providers(&s, "lyric_lookup_v1").await;
        let mut ordered = crate::connectors::ordered_metadata_providers(&s).await;
        for source in &public {
            if !ordered.contains(source) { ordered.push(source.clone()); }
        }
        let mut best_candidate = empty();
        for source in ordered.iter().filter(|source| public.contains(source) && source.as_str() != native
            && requested != Some(source.as_str()) && crate::accounts::scope::online_allowed(source)) {
            if let Ok(candidate) = pick(&s, &t, Some(source), None, mode).await {
                if timing_rank(&candidate) > timing_rank(&best_candidate) { best_candidate = candidate; }
                if has_timing(&best_candidate) && !cache_only { break; }
            }
        }
        has_content(&best_candidate).then_some(best_candidate)
    };
    tokio::pin!(primary, original, alternate);
    let mut primary_done = requested.is_none();
    let mut original_done = false;
    let mut alternate_done = preferred == Some("@original");
    // Give a cached preference first chance. Only hedge slow automatic
    // lookups. Never race a manually pinned source or recording.
    let mut allow_original = primary_done || (cache_only && automatic);
    let mut allow_alternate = cache_only && automatic;
    let mut until = deadline;
    while !(primary_done && original_done && alternate_done) {
        let (priority, candidate) = tokio::select! {
            biased;
            _ = tokio::time::sleep_until(until) => {
                tracing::warn!(provider = ?preferred, "lyric lookup exceeded response budget");
                if !has_content(&doc) && outcome.is_null() {
                    if requested.is_some() {
                        outcome = json!({"status":"unavailable"});
                    } else {
                        original_error = Some(ApiError::bad("歌词仍在加载，请稍后重试"));
                    }
                }
                break;
            }
            result = &mut primary, if !primary_done => {
                primary_done = true;
                allow_original = true;
                match result {
                    Some(Ok(value)) if has_content(&value) => (1, value),
                    Some(Ok(value)) => {
                        outcome = value["match"].clone();
                        if outcome.is_null() || outcome["status"] == "matched" { outcome = json!({"status":"not_found"}); }
                        continue;
                    }
                    Some(Err(error)) => {
                        outcome = json!({"status":if error.1.contains("rate_limit"){"rate_limited"}else{"unavailable"}});
                        continue;
                    }
                    None => {
                        if explicit.is_some() || requested.is_some_and(crate::accounts::scope::online_allowed) {
                            outcome = json!({"status":"unavailable"});
                        }
                        continue;
                    }
                }
            }
            _ = tokio::time::sleep_until(start + Duration::from_millis(180)), if automatic && !allow_original => {
                allow_original = true;
                continue;
            }
            result = &mut original, if allow_original && !original_done => {
                original_done = true;
                allow_alternate = true;
                match result {
                    Ok(value) => (2, value),
                    Err(error) => { original_error = Some(error); continue; }
                }
            }
            _ = tokio::time::sleep_until(start + Duration::from_millis(500)), if automatic && !allow_alternate => {
                allow_alternate = true;
                continue;
            }
            result = &mut alternate, if allow_alternate && !alternate_done => {
                alternate_done = true;
                match result {
                    Some(value) => (3, value),
                    None => continue,
                }
            }
        };
        if !has_content(&candidate) { continue; }
        // Re-read completed entries only. Never start another provider lookup
        // from a notification. Prefer word timing, then line timing, then source order.
        if cache_only && automatic {
            let rank = timing_rank(&candidate);
            if rank > timing_rank(&doc) || (rank == timing_rank(&doc) && priority < best) {
                doc = candidate;
                best = priority;
            }
            continue;
        }
        if !automatic || has_timing(&candidate) {
            doc = candidate;
            break;
        }
        // Keep the preferred plain text if no source can supply real timestamps.
        if priority < best {
            best = priority;
            doc = candidate;
            until = until.min(Instant::now() + Duration::from_secs(2));
        }
    }
    if !has_content(&doc) && outcome.is_null() {
        if let Some(error) = original_error { return Err(error); }
    }
    if let Some(source) = preferred.filter(|source| *source != "@original" && crate::accounts::scope::online_allowed(source)) {
        doc["preferred_source"] = json!(source);
    }
    if !outcome.is_null() && best != 1 {
        doc["fallback_reason"] = outcome["status"].clone();
        doc["match"] = outcome;
    }
    doc["selection"] = json!(choice);
    if has_content(&doc) && !has_translation(&doc) {
        let fallback = s.setting("translation_lyric_source", Value::Null).await;
        if let Some(source) = fallback.as_str().filter(|source| doc["source"] != *source && preferred != Some(*source)) {
            if available(&s, source).await {
                let until = deadline.min(Instant::now() + Duration::from_millis(180));
                if let Ok(Ok(other)) = timeout_at(until, pick(&s, &t, Some(source), None, mode)).await {
                    if let Some(translation) = super::lyric_alignment::translation(&doc, &other) {
                        doc["translation"] = json!(translation);
                        doc["translation_source"] = json!(source);
                    }
                }
            }
        }
    }
    // Old plugins also labelled untimed plain text as line-synchronised.
    if doc["timing_source"] == "line" && !has_timing(&doc) {
        doc.as_object_mut().unwrap().remove("timing_source");
    }
    Ok(doc)
}
fn has_timing(doc: &Value) -> bool {
    doc["word_timing"].as_array().is_some_and(|lines| !lines.is_empty())
        || doc["text"].as_str().is_some_and(super::lyric_alignment::has_line_times)
}
fn has_translation(doc: &Value) -> bool {
    doc["translation"].as_str().is_some_and(|text| !text.trim().is_empty())
        || doc["translations"].as_array().is_some_and(|items| !items.is_empty())
}
fn has_content(value:&Value)->bool {
 value["text"].as_str().is_some_and(|v|!v.trim().is_empty())||value["word_timing"].as_array().is_some_and(|v|!v.is_empty())
}

async fn release_slots(s: &AppState, track: &Track) -> anyhow::Result<Vec<Value>> {
    let (source, origin) = crate::artist_credits::recording_origin(track);
    let Some(release) = crate::artist_credits::release_key(&track.source, &track.provider_data)
        .filter(|_| source != "local" && track.disc_number == 1 && track.track_number > 0) else { return Ok(Vec::new()); };
    let (source, origin, position) = (source.to_owned(), origin.to_owned(), track.track_number);
    s.db.read(move |c| {
        let mut query = c.prepare("SELECT track_number,title,duration FROM tracks
            WHERE release_key=?1 AND available=1 AND source=?2 AND id<>?3 AND disc_number=1
            AND track_number>0 AND track_number<>?4 AND duration>0
            ORDER BY abs(track_number-?4),track_number LIMIT 8")?;
        let rows = query.query_map(params![release,source,origin,position], |row| Ok(json!({
            "track_number":row.get::<_,i64>(0)?, "title":row.get::<_,String>(1)?, "duration":row.get::<_,f64>(2)?
        })))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }).await
}

async fn get_from(s:AppState,t:Track,preferred:Option<&str>,recording:Option<&str>,mode:Lookup)->ApiResult<Value> {
 let force = mode == Lookup::Refresh;
 let from_public=preferred.is_some();
 let source=preferred.unwrap_or_else(||t.provider_data["cached_from"]["source"].as_str().unwrap_or(&t.source)).to_owned();
 let original=t.provider_data["cached_from"]["track_id"].as_str().unwrap_or(&t.id);
 let local=if t.source=="local" {let id=t.id.clone();s.db.read(move|c|Ok(c.query_row("SELECT COALESCE(lyrics,'') FROM tracks WHERE id=?1",[id],|r|r.get::<_,String>(0))?)).await?}else{String::new()};
 // Native sidecar/embedded lyrics are immediately available and need no provider.
 if !from_public&&!local.is_empty()&&valid_text(&local){
  let scrape=&t.provider_data["provider_metadata"];
  let source=scrape["source"].as_str().filter(|source| scrape["matched"]==true
      && scrape["lyrics"].as_str()==Some(local.as_str()) && crate::accounts::scope::online_allowed(source))
      .or_else(|| t.provider_data["provider_lyrics"]["source"].as_str().filter(|source|crate::accounts::scope::online_allowed(source)))
      .unwrap_or("local");
  return Ok(json!({"format":if local.contains('['){"lrc"}else{"plain"},"text":local,"offset_ms":0,"source":source}));
 }
 if !from_public && source!="local" && !crate::accounts::scope::online_allowed(&source) { return Ok(empty()); }
 let generation=if source!="local"&&!from_public{crate::plugin::check_enabled(&s,&source).await?;crate::provider_session::start(&s,&source).await?}else{0};
 let identity=if source=="local"{format!("{}:{}:{}:{}",t.title,t.artist,t.album,t.duration)}else{String::new()};
 let version=if from_public {crate::connectors::manifest(&s,&source).await?["version"].as_str().unwrap_or("").to_owned()} else {String::new()};
 let namespace=if from_public && source=="qqmusic"{"lyrics-public-qq-v3"}else if from_public{"lyrics-public-v2"}else{"lyrics-v2"};
 let key=if from_public {
     crate::auth::hash(&format!("{namespace}:{source}:{version}:{original}:{recording:?}:{}:{}:{}:{}:{}:{}:{:?}:{:?}",
         t.title,t.artist,t.album,t.duration,t.disc_number,t.track_number,
         t.provider_data["release_date"],if source=="qqmusic" {json!([t.provider_data["identifiers"],t.provider_data["artist_credits"],t.provider_data["subtitle"]])}else{t.provider_data["identifiers"].clone()}))
 } else {
     crate::auth::hash(&format!("{namespace}:{source}:{generation}:{original}:{}:{identity}",crate::auth::hash(&local)))
 };
 let recording=recording.map(str::to_owned);
 let saved=if force{None}else{cached(&s,key.clone()).await?};
 if let Some((value,expiry,_))=&saved{if *expiry>chrono::Utc::now().timestamp(){return Ok(value.clone());}}
 if mode == Lookup::Cached { return Ok(saved.map(|(doc,_,_)|doc).unwrap_or_else(empty)); }
 let lock=gate(format!("{}:{key}",s.core_id));
 if let Some((value,_,true))=saved {
  if let Ok(lease)=lock.try_lock_owned(){tokio::spawn(async move{let _lease=lease;let _=refresh(&s,&key,t,&source,generation,from_public,recording.as_deref(),false).await;});}
  return Ok(value);
 }
 // Detaching the worker on a cancelled HTTP request preserves useful work.
 tokio::spawn(async move{let _lease=lock.lock_owned().await;refresh(&s,&key,t,&source,generation,from_public,recording.as_deref(),force).await}).await.map_err(|_|ApiError::bad("歌词读取任务中断，请重试"))?
}
async fn refresh(s:&AppState,key:&str,t:Track,source:&str,generation:i64,from_public:bool,recording:Option<&str>,force:bool)->ApiResult<Value> {
 let miss_key=format!("lyrics:{key}");
 if !force {
  if let Some((value,expiry,_))=cached(s,key.into()).await?{if expiry>chrono::Utc::now().timestamp(){return Ok(value);}}
  if let Some(Some(error))=s.provider_misses.lock().await.get(&miss_key){return Err(error);}
 }
 let track_id = t.id.clone();
 let mut value=if from_public {
   let release_slots=if recording.is_none(){release_slots(s,&t).await?}else{Vec::new()};
   match s.plugin.call(source,"lyric_lookup",json!({"recording":recording,"track":{
      "id":t.id,"source":t.source,"title":t.title,"artist":t.artist,"album":t.album,
      "duration":t.duration,"track_number":t.track_number,"disc_number":t.disc_number,
      "provider_data":{"subtitle":t.provider_data["subtitle"],"artist_credits":t.provider_data["artist_credits"],
         "cached_from":t.provider_data["cached_from"],"release_date":t.provider_data["release_date"],"release_slots":release_slots,
         "identifiers":{"isrc":t.provider_data["identifiers"]["isrc"],"barcode":t.provider_data["identifiers"]["barcode"]}}
   }})).await {
       Ok(value) => value,
       Err(error) => {
           let ttl=if error.1.contains("rate_limit"){60}else{15};
           s.provider_misses.lock().await.remember(miss_key,Some(error.clone()),ttl);
           return Err(error);
       }
   }
 }else{crate::library::fetch_lyrics(s.clone(),t).await?};
 if !valid_document(&value){return Err(ApiError::bad("歌词音源返回无效的文档"));}
 if from_public||value.get("source").is_none(){value["source"]=serde_json::json!(source);}
 if let Some(found) = value.get_mut("match") {
     let status=found["status"].as_str().filter(|status| matches!(*status,"matched"|"not_found"|"ambiguous")).unwrap_or("not_found");
     let mut sanitized=json!({"status":status});
     if let Some(id)=found["recording"].as_str().filter(|id|recording_id(id)){sanitized["recording"]=json!(id);}
     if let Some(basis)=found["basis"].as_str().filter(|basis| matches!(*basis,"provider_id"|"isrc"|"release_position"|"recording_tags"|"manual")){sanitized["basis"]=json!(basis);}
     if status=="ambiguous" {
         sanitized["candidates"]=json!(found["candidates"].as_array().into_iter().flatten().filter_map(|item|{
             let id=item["id"].as_str().filter(|id|recording_id(id))?;
             let field=|key:&str| item[key].as_str().unwrap_or("").chars().take(200).collect::<String>();
             Some(json!({"id":id,"title":field("title"),"artist":field("artist"),"album":field("album"),"duration":item["duration"].as_f64(),
                 "disc_number":item["disc_number"].as_u64().filter(|n|*n>0),"track_number":item["track_number"].as_u64().filter(|n|*n>0)}))
         }).take(8).collect::<Vec<_>>());
     }
     *found=sanitized;
 }
 if value.get("offset_ms").is_none(){value["offset_ms"]=serde_json::json!(0);}
 let document=serde_json::to_string(&value).map_err(anyhow::Error::from)?;
 if document.len()>MAX_DOCUMENT{return Err(ApiError::bad("歌词文档超过 1 MiB"));}
 let nonempty=has_content(&value);
 let ttl=if nonempty{86400*7}else if from_public && matches!(value["match"]["status"].as_str(),Some("not_found"|"ambiguous")){600}else{60};
 let expires=chrono::Utc::now().timestamp()+ttl;let key=key.to_owned();let source=source.to_owned();
 let changed = s.db.run(move|c|{let tx=c.transaction()?;if source!="local"&&!from_public{crate::provider_session::check(&tx,&source,generation)?;}
  let changed = nonempty && !tx.query_row(
      "SELECT EXISTS(SELECT 1 FROM lyric_documents WHERE id=?1 AND document=?2)",
      params![key,document], |r|r.get::<_,bool>(0))?;
  tx.execute("INSERT INTO lyric_documents(id,document,expires,nonempty,size) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET document=excluded.document,expires=excluded.expires,nonempty=excluded.nonempty,size=excluded.size",params![key,document,expires,nonempty,document.len() as i64])?;
  // Only automatic lyric copies are bounded; embedded/sidecar originals stay.
  let mut used:i64=tx.query_row("SELECT COALESCE(SUM(size),0) FROM lyric_documents",[],|r|r.get(0))?;
  let mut count:i64=tx.query_row("SELECT COUNT(*) FROM lyric_documents",[],|r|r.get(0))?;
  if used>64*1024*1024||count>10000 {
   let rows=tx.prepare("SELECT id,size FROM lyric_documents WHERE id<>?1 ORDER BY expires,id")?.query_map([&key],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
   for(id,size)in rows{if used<=64*1024*1024&&count<=10000{break;}tx.execute("DELETE FROM lyric_documents WHERE id=?1",[id])?;used-=size;count-=1;}
  }tx.commit()?;Ok(changed)}).await?;
 // The detached worker can finish after the original HTTP response.
 // Publish only after commit. Each reader resolves its own account and selection.
 if changed { s.emit("lyric_available", json!({"track_id":track_id})); }
 Ok(value)
}
#[cfg(test)]mod tests {
 use super::*;
 #[test]
 fn validates_lyrics_without_looking_at_the_provider() {
     use serde_json::json;
     for input in [
         json!({"format":"raw","text":"hello"}),
         json!({"format":"plain","text":"\u{0003}blob"}),
         json!({"format":"plain","text":"<?xml version='1.0'?><Lyrics/>"}),
         json!({"format":"lrc","text":"","word_timing":[{"time":1,"text":"a","words":[{"time":1,"duration":-1,"text":"a"}]}]})
     ] { assert!(!valid_document(&input)); }
     assert!(valid_document(&json!({"format":"lrc","text":"[00:01]Love <3",
         "word_timing":[{"time":1,"text":"Love <3","words":[{"time":1,"duration":0.5,"text":"Love <3"}]}]})));
 }
 #[tokio::test]async fn lyric_singleflight_locks_share_only_live_work(){let a=gate("test-key".into());let b=gate("test-key".into());assert!(Arc::ptr_eq(&a,&b));let lease=a.lock().await;assert!(b.try_lock().is_err());drop(lease);assert!(b.try_lock().is_ok());}
}
