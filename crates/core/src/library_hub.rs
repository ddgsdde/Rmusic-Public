use crate::{auth::Auth,error::{ApiResult,ApiError},state::AppState,models::Track};
use axum::{extract::{State,Path,Query},Json};
use serde_json::{json,Value};
use rusqlite::{params,OptionalExtension};
use crate::library::ALBUM_ARTIST;

#[derive(serde::Deserialize)]
pub struct HomeQuery {storage:Option<String>, sections:Option<String>}

pub async fn home(State(s):State<AppState>,a:Auth,Query(query):Query<HomeQuery>)->ApiResult<Json<Value>>{
 a.require("read")?;
 if query.sections.is_some() || query.storage.as_deref().is_some_and(|value| !value.is_empty()) {
  let predicate = crate::library_storage::predicate(query.storage.as_deref().unwrap_or(""))?;
  let scope = crate::accounts::scope::predicate("t");
  let user = (a.role == "external").then_some(a.id);
  let sections = query.sections.unwrap_or_else(|| "summary,recent_tracks,recent_albums,albums,artists,tracks,rediscover_albums".into());
  let sections = sections.split(',').filter(|name| !name.is_empty()).map(str::to_owned).collect::<Vec<_>>();
  if sections.iter().any(|name| !["summary","recent_tracks","recent_albums","albums","artists","tracks","rediscover_albums"].contains(&name.as_str())) {
   return Err(ApiError::bad("未知首页模块"));
  }
  let mut result=s.db.read(move |c| crate::accounts::listening::with_stats(c, user.as_deref(), || {
   scoped_home(c, &scope, &predicate, &sections)
  })).await?;
  if let Some(rows)=result.get_mut("artists") {crate::artist_profiles::link_missing(&s,rows,"cover_url").await;}
  return Ok(Json(result));
 }
 let predicate=crate::accounts::scope::predicate("t");let user=if a.role=="external"{Some(a.id)}else{None};let preferred=if user.is_some(){"1"}else{crate::library::PREFERRED_COPY};
 let result=s.db.read(move|c|crate::accounts::listening::with_stats(c,user.as_deref(),||{
  let release=crate::library::RELEASE_ID;
  let mut albums=c.prepare(&format!("SELECT {release},album,{ALBUM_ARTIST},MAX(cover_url),COUNT(*),MAX(created_at),MIN(t.id) FROM tracks t WHERE available=1 AND {predicate} AND {} AND {} AND {} GROUP BY {release} ORDER BY MAX(created_at) DESC,1 LIMIT 12",crate::library::COLLECTION_VISIBILITY,crate::library_query::KNOWN_ALBUM,preferred))?.query_map([],|r|Ok(json!({"id":r.get::<_,String>(0)?,"title":r.get::<_,String>(1)?,"artist":r.get::<_,String>(2)?,"cover_url":r.get::<_,Option<String>>(3)?,"track_count":r.get::<_,i64>(4)?,"track_id":r.get::<_,String>(6)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
  let artists = favorite_artists(c, &format!("t.available=1 AND {predicate}"))?;
  let ranked=c.prepare(&format!("SELECT {} FROM track_stats s JOIN tracks t ON t.id=s.track_id WHERE t.available=1 AND {predicate} AND s.play_seconds>0 GROUP BY {} ORDER BY SUM(s.play_seconds) DESC,SUM(s.play_count) DESC,t.id LIMIT 12",crate::cache_identity::ORIGINAL,crate::cache_identity::ORIGINAL))?.query_map([],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
  let tracks = c.prepare("SELECT chosen.* FROM json_each(?1) j JOIN tracks origin ON origin.id=j.value
    JOIN tracks chosen ON chosen.id=CASE WHEN ?2 THEN origin.id ELSE COALESCE((
      SELECT l.id FROM tracks l WHERE l.recording_id=origin.recording_id AND origin.recording_id<>''
       AND l.source='local' AND l.available=1 AND l.cached_from_track_id=origin.id
       AND l.cached_from_source=origin.source
      ORDER BY lower(l.format) IN ('flac','wav','aiff','alac','dsf','dff') DESC,l.bit_depth DESC,l.sample_rate DESC,l.id LIMIT 1
    ),origin.id) END ORDER BY j.key")?.query_map(params![json!(ranked).to_string(),user.is_some()], Track::from_row)?
      .collect::<rusqlite::Result<Vec<_>>>()?;

  let known = crate::library_query::KNOWN_ALBUM;
  let recording = crate::cache_identity::ORIGINAL;
  let mut recent_albums = c.prepare(&format!(
   "WITH recent AS (
      SELECT {release} release_key,MAX(s.last_played_at) last_played_at,MIN(t.id) track_id
      FROM track_stats s CROSS JOIN tracks t ON t.id=s.track_id
      WHERE s.play_seconds>0 AND t.available=1 AND {predicate} AND {known}
      GROUP BY {release} ORDER BY last_played_at DESC,{release} LIMIT 12
    )
    SELECT r.release_key,t.album,{ALBUM_ARTIST},t.cover_url,r.last_played_at,
      (SELECT COUNT(DISTINCT {recording}) FROM tracks t
       WHERE {release}=r.release_key AND t.available=1 AND {predicate} AND {known}),t.id
    FROM recent r JOIN tracks t ON t.id=r.track_id ORDER BY r.last_played_at DESC,r.release_key"
  ))?.query_map([],|r|Ok(json!({"id":r.get::<_,String>(0)?,"title":r.get::<_,String>(1)?,"artist":r.get::<_,String>(2)?,"cover_url":r.get::<_,Option<String>>(3)?,"last_played_at":r.get::<_,Option<i64>>(4)?,"track_count":r.get::<_,i64>(5)?,"track_id":r.get::<_,String>(6)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
  let ids = albums.iter().chain(&recent_albums).filter_map(|v| v["track_id"].as_str().map(str::to_owned)).collect::<Vec<_>>();
  let anchors = crate::library::by_ids(c, &ids)?.into_iter().map(|track| (track.id.clone(), track))
      .collect::<std::collections::HashMap<_, _>>();
  for album in albums.iter_mut().chain(&mut recent_albums) {
   let Some(t) = album["track_id"].as_str().and_then(|id| anchors.get(id)) else { continue; };
   album["source"] = json!(t.source);
   album["album_artist"] = json!(t.album_artist);
   let mut navigation = Value::Object(crate::zones::snapshots::client_navigation(t));
   if let Some(source) = t.provider_data["cached_from"]["source"].as_str() {
    navigation["cached_from"] = json!({"source":source});
   }
   album["provider_data"] = navigation;
  }
  Ok(json!({"albums":albums,"artists":artists,"tracks":tracks.iter().map(crate::zones::snapshots::track).collect::<Vec<_>>(),"recent_albums":recent_albums}))
 })).await?;
 let mut result=result;
 crate::artist_profiles::link_missing(&s,&mut result["artists"],"cover_url").await;
 Ok(Json(result))
}

fn favorite_artists(c: &rusqlite::Connection, allowed: &str) -> rusqlite::Result<Vec<Value>> {
 use crate::artist_profiles::{LIBRARY_IMAGE, LIBRARY_METADATA_JOINS};
 let mut statement = c.prepare(&format!(
  "SELECT credit.artist_id,credit.name,SUM(s.play_seconds),{LIBRARY_IMAGE}
   FROM track_stats s CROSS JOIN tracks t ON t.id=s.track_id JOIN track_artists credit ON credit.track_id=t.id
   {LIBRARY_METADATA_JOINS}
   WHERE {allowed} AND s.play_seconds>0 GROUP BY credit.artist_id ORDER BY SUM(s.play_seconds) DESC,credit.artist_id LIMIT 12"
 ))?;
 let rows = statement.query_map([], |r| Ok(json!({"id":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?,
    "listened_seconds":r.get::<_,f64>(2)?,"cover_url":r.get::<_,Option<String>>(3)?})))?;
 rows.collect()
}

fn scoped_home(c:&rusqlite::Connection, scope:&str, storage:&str, sections:&[String])->anyhow::Result<Value>{
 let allowed = format!("t.available=1 AND {scope} AND {storage}");
 let release = crate::library::RELEASE_ID;
 let mut result = json!({});
 let wants = |name:&str| sections.iter().any(|value| value==name);
 if wants("summary") { result["summary"] = crate::library_storage::counts(c, scope)?; }
 if wants("artists") {
  result["artists"] = json!(favorite_artists(c, &allowed)?);
 }
 for (key,order) in [("tracks","s.play_seconds DESC,s.play_count DESC"),("recent_tracks","s.last_played_at DESC")] {
  if !wants(key) {continue;}
  let rows = c.prepare(&format!("SELECT t.* FROM track_stats s CROSS JOIN tracks t ON t.id=s.track_id
     WHERE {allowed} AND s.play_seconds>0 ORDER BY {order},t.id LIMIT 12"))?
    .query_map([],Track::from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
  result[key] = json!(rows.iter().map(crate::zones::snapshots::track).collect::<Vec<_>>());
 }
 for (key,from,predicate,having,order) in [
  ("albums","tracks t","1","","MAX(t.created_at) DESC"),
  ("recent_albums","track_stats s CROSS JOIN tracks t ON t.id=s.track_id","s.play_seconds>0","","MAX(s.last_played_at) DESC"),
  ("rediscover_albums","track_stats s CROSS JOIN tracks t ON t.id=s.track_id","s.play_seconds>0","HAVING MAX(s.last_played_at)<unixepoch()-30*86400","MAX(s.last_played_at) ASC")
 ] {
  if !wants(key) {continue;}
  let known=crate::library_query::KNOWN_ALBUM;
  result[key] = json!(c.prepare(&format!(
    "SELECT {release},t.album,{ALBUM_ARTIST},MAX(t.cover_url),COUNT(*),MIN(t.id)
     FROM {from} WHERE {allowed} AND {predicate} AND {known}
     GROUP BY 1 {having} ORDER BY {order},1 LIMIT 12"
   ))?.query_map([], |r| Ok(json!({"id":r.get::<_,String>(0)?,"title":r.get::<_,String>(1)?,"artist":r.get::<_,String>(2)?,
     "cover_url":r.get::<_,Option<String>>(3)?,"track_count":r.get::<_,i64>(4)?,"track_id":r.get::<_,String>(5)?})))?
    .collect::<rusqlite::Result<Vec<_>>>()?);
 }
 Ok(result)
}
#[derive(serde::Deserialize)]pub struct FolderQuery{#[serde(default)]folder:String,#[serde(default="default_storage")]storage:String,limit:Option<usize>,offset:Option<usize>}
fn default_storage()->String{"local".into()}
pub async fn folders(State(s):State<AppState>,a:Auth,Query(query):Query<FolderQuery>)->ApiResult<Json<Value>>{
 a.require("read")?;
 if !["local","cache","owned"].contains(&query.storage.as_str()){return Err(ApiError::bad("库类型无效"));}
 let scope=crate::accounts::scope::predicate("t");
 let value=s.db.read(move|c|{
  use crate::library_storage::{DIRECTORY,FILE_PATH};
  let mut folders=std::collections::BTreeMap::<String,(String,usize)>::new();
  let prefix=&query.folder;
  let use_roots=query.storage!="cache"&&prefix.is_empty();
  if use_roots {
   let roots=c.prepare(&format!("SELECT r.path,COUNT(t.id) FROM roots r JOIN tracks t ON t.root_id=r.id WHERE t.available=1 AND {DIRECTORY} AND {scope} GROUP BY r.id"))?
    .query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)? as usize)))?.collect::<rusqlite::Result<Vec<_>>>()?;
   for (path,count) in roots {
    let name=std::path::Path::new(&path).file_name().and_then(|v|v.to_str()).unwrap_or(&path).to_owned();
    folders.insert(format!("{}{}",path.trim_end_matches(['/', '\\']),std::path::MAIN_SEPARATOR),(name,count));
   }
  }
  let storage=crate::library_storage::predicate(&query.storage).map_err(|e|anyhow::anyhow!(e.2))?;
  let without_roots=if use_roots&&!folders.is_empty(){format!("AND (NOT {DIRECTORY} OR t.root_id IS NULL)")}else{String::new()};
  let paths=c.prepare(&format!("SELECT {FILE_PATH} FROM tracks t WHERE t.available=1 AND {scope} AND {storage} {without_roots}"))?
   .query_map([],|r|r.get::<_,Option<String>>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
  let paths = paths.into_iter().flatten();
  for path in paths{let path=std::path::PathBuf::from(path);let Some(parent)=path.parent() else{continue;};
   let (key,name)=if prefix.is_empty(){let parent=parent.to_string_lossy().into_owned();(format!("{parent}{}",std::path::MAIN_SEPARATOR),parent)}else{
    let base=std::path::Path::new(prefix);let Ok(relative)=path.strip_prefix(base)else{continue;};let mut parts=relative.components();let Some(first)=parts.next()else{continue;};if parts.next().is_none(){continue;}let name=first.as_os_str().to_string_lossy().into_owned();(format!("{}{}",base.join(&name).to_string_lossy(),std::path::MAIN_SEPARATOR),name)
   };let entry=folders.entry(key).or_insert((name,0));entry.1+=1;
  }
  let total=folders.len();Ok(json!({"total":total,"items":folders.into_iter().skip(query.offset.unwrap_or(0)).take(query.limit.unwrap_or(50).clamp(1,100)).map(|(path,(name,count))|json!({"path":path,"name":name,"track_count":count})).collect::<Vec<_>>()}))
 }).await?;Ok(Json(value))
}
async fn status(s:&AppState,id:String)->ApiResult<Value>{
 let track=crate::library::get_track(s,id.clone()).await?;
 if track.source=="local"{
  let Some(cache)=track.provider_data["cached_from"]["cache_id"].as_str().map(str::to_owned) else {
   return Ok(json!({"status":"ready","track_id":id,"storage":"local"}));
  };
  let exists=s.db.read({let cache=cache.clone();move|c|Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM cache_entries WHERE id=?1 AND complete=1)",[cache],|r|r.get::<_,bool>(0))?)}).await?;
  return Ok(if exists && track.available {json!({"status":"ready","track_id":id,"storage":"cache","cache_id":cache})}
             else {json!({"status":"missing","track_id":id,"storage":"cache"})});
 }
 Ok(s.db.read(move|c|{
  if let Some((cache,export))=c.query_row("SELECT e.id,x.status FROM cache_entries e LEFT JOIN cache_exports x ON x.cache_id=e.id WHERE e.track_id=?1 AND e.complete=1 ORDER BY e.last_access DESC LIMIT 1",[&id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?))).optional()?{return Ok(json!({"status":if export.as_deref()==Some("ready"){"ready"}else{"tagging"},"cache_id":cache,"track_id":id}));}
  let job=c.query_row("SELECT status,error,phase,processed,total FROM jobs WHERE kind='cache_fill' AND json_extract(payload,'$.track_id')=?1 ORDER BY created_at DESC LIMIT 1",[&id],|r|Ok(json!({"status":r.get::<_,String>(0)?,"error":r.get::<_,Option<String>>(1)?,"phase":r.get::<_,String>(2)?,"processed":r.get::<_,i64>(3)?,"total":r.get::<_,i64>(4)?}))).optional()?;
  Ok(job.filter(|job|job["status"]!="completed").unwrap_or(json!({"status":"missing","track_id":id})))
 }).await?)
}
pub async fn cache_status(State(s):State<AppState>,a:Auth,Path(id):Path<String>)->ApiResult<Json<Value>>{a.require("read")?;Ok(Json(status(&s,id).await?))}
pub async fn cache(State(s):State<AppState>,a:Auth,Path(id):Path<String>)->ApiResult<Json<Value>>{
 a.require("control")?;let track=crate::library::get_track(&s,id.clone()).await?;
 let lock = s.cache_lock.lock().await;
 let existing=status(&s,id.clone()).await?;
 if let Some(cache) = existing["cache_id"].as_str() {
  crate::cache_entries::retain_manual(&s, cache).await?;
  return Ok(Json(existing));
 }
 if track.source=="local"{return Ok(Json(existing));}
 drop(lock);
 crate::catalog_preview::promote(&s, std::slice::from_ref(&id)).await?;
 let quality=crate::catalog::quality(&s,&track.source).await;let job=crate::cache_policy::schedule(&s,&id,&quality,"manual",None,50).await?;
 let key=job.clone();s.db.run(move|c|{c.execute("UPDATE jobs SET status='pending',error=NULL,next_try=0,updated_at=unixepoch() WHERE id=?1 AND status IN ('failed','cancelled','unable','completed')",params![key])?;Ok(())}).await?;
 Ok(Json(json!({"status":"pending","job_id":job,"track_id":id})))
}
