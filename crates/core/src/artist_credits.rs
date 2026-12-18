//! Indexed performer credits, with structured credits taking precedence over display text.
use rusqlite::{params,Connection,OptionalExtension};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Credit {pub id:String,pub name:String}
fn credit(source:&str,name:&str,provider_id:Option<&str>)->Credit {
 Credit{id:crate::auth::hash(&provider_id.filter(|s|!s.is_empty()).map(|id|format!("artist\0{source}\0{id}")).unwrap_or_else(||name.to_owned())),name:name.to_owned()}
}

const BANDS: &[&str] = &[
    "AC/DC", "Earth, Wind & Fire", "Earth Wind & Fire", "Simon & Garfunkel",
    "Hall & Oates", "Daryl Hall & John Oates", "Florence + The Machine", "Mumford & Sons",
    "Of Monsters and Men", "Tears for Fears", "Kool & the Gang", "Peter, Paul & Mary",
    "Crosby, Stills, Nash & Young", "Crosby, Stills & Nash", "The Mamas & the Papas",
    "Belle & Sebastian", "Brooks & Dunn", "Iron & Wine", "Tegan and Sara",
    "Huey Lewis & the News", "Bob Marley & the Wailers", "Nick Cave & the Bad Seeds",
    "Tom Petty and the Heartbreakers", "Angus & Julia Stone", "Matt & Kim",
    "She & Him", "Tyler, The Creator", "Emerson, Lake & Palmer",
];
const SEPARATORS: &[&str] = &[
    " / ", "; ", "；", "、", " & ", " × ", ",", " feat. ", " ft. ", " featuring ",
    " vs. ", " with ",
];
const GUEST_SEPARATORS: &[&str] = &[
    " (feat. ", " (ft. ", " (featuring ", "(feat. ", "(ft. ", "(featuring ",
];

fn starts_with(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len()).is_some_and(|v| v.eq_ignore_ascii_case(prefix))
}

fn separator(text: &str, guest: bool) -> Option<&'static str> {
    if guest && text.starts_with(')') {
        return Some(")");
    }
    GUEST_SEPARATORS.iter().chain(SEPARATORS)
        .copied().find(|prefix| starts_with(text, prefix))
}

pub(crate) fn display_names(artist: &str) -> Vec<&str> {
    let mut remaining = artist.trim();
    let mut names = Vec::new();
    let mut guest = false;
    while !remaining.is_empty() && names.len() < 64 {
        let band = BANDS.iter().filter(|name| starts_with(remaining, name))
            .map(|name| name.len())
            .filter(|&len| remaining[len..].is_empty() || separator(&remaining[len..], guest).is_some())
            .max().unwrap_or(0);
        let next = remaining.char_indices().skip_while(|(i, _)| *i < band)
            .find_map(|(i, _)| separator(&remaining[i..], guest).map(|sep| (i, sep)));
        let (name, tail) = if let Some((i, sep)) = next {
            guest = if sep == ")" { false } else { guest || GUEST_SEPARATORS.contains(&sep) };
            let tail = &remaining[i + sep.len()..];
            let tail = if sep == ")" {
                separator(tail, false).map_or(tail, |next| &tail[next.len()..])
            } else { tail };
            (&remaining[..i], tail)
        } else {
            (remaining, "")
        };
        if !name.trim().is_empty() { names.push(name.trim()); }
        remaining = tail.trim_start();
    }
    if names.is_empty() || !remaining.is_empty() { vec![artist] } else { names }
}

fn structured_credits(source:&str,data:&Value,names:&[&str])->Vec<Credit>{
 let mut result=Vec::new();
 if let Some(values)=data["artist_credits"].as_array().filter(|v|!v.is_empty()&&v.len()<=64&&v.iter().all(|c|c["name"].as_str().is_some_and(|n|!n.trim().is_empty()))){
  for value in values {if let Some(name)=value["name"].as_str().filter(|v|!v.trim().is_empty()){result.push(credit(source,name,value["id"].as_str()));}}
 }
 // Older indexed tracks may carry performer IDs only inside confirmed metadata.
 // Require the same provider and exact credit text; never apply a name-only match.
 if result.is_empty() {
  for key in ["provider_metadata"] {
   let metadata=&data[key];
   if metadata["matched"]==true&&metadata["source"].as_str()==Some(source)
       && metadata["track"]["artist"].as_str().is_some_and(|name|display_names(name)==names) {
    if let Some(rows)=metadata["artists"].as_array().filter(|v|!v.is_empty()&&v.len()<=64) {
     if rows.iter().all(|v|v["name"].as_str().is_some_and(|n|!n.trim().is_empty())&&v["id"].as_str().is_some_and(|n|!n.is_empty())) {
      let verified=rows.iter().filter_map(|v|v["name"].as_str()).collect::<Vec<_>>();
      if verified==names {result=rows.iter().map(|v|credit(source,v["name"].as_str().unwrap(),v["id"].as_str())).collect();break;}
     }
    }
   }
  }
 }
 if result.is_empty() {
    if let Some(ids) = data["artist_ids"].as_array().filter(|ids| {
        ids.len() == names.len() && ids.iter().all(|id| id.as_str().is_some_and(|v| !v.is_empty()))
    }) {
        result = names.iter().zip(ids).map(|(name, id)| credit(source, name, id.as_str())).collect();
    }
 }
 result
}

pub fn credits(source:&str,artist:&str,data:&Value)->Vec<Credit>{
 let source=data["cached_from"]["source"].as_str().filter(|_|source=="local").unwrap_or(source);
 let names = display_names(artist);
 let mut result = structured_credits(source, data, &names);
 if result.is_empty() { result = names.into_iter().map(|name| credit(source, name, None)).collect(); }
 let mut seen=std::collections::HashSet::new();result.retain(|c|seen.insert(c.id.clone()));result
}

pub(crate) fn retain_verified_credits(c:&Connection,t:&crate::models::Track)->anyhow::Result<Option<crate::models::Track>> {
    fn identified(value:&Value) -> bool {
        value.as_str().is_some_and(|id|!id.trim().is_empty())
    }
    fn people(value:&Value) -> bool {
        value.as_array().is_some_and(|rows|!rows.is_empty()
            && rows.iter().all(|person|identified(&person["id"]) && identified(&person["name"])))
    }
    fn ids(value:&Value, count:usize) -> bool {
        value.as_array().is_some_and(|ids|!ids.is_empty() && ids.len()==count && ids.iter().all(identified))
    }
    if t.source=="local" {return Ok(None);}
    let names=display_names(&t.artist);
    let credit_missing=!people(&t.provider_data["artist_credits"]) && !ids(&t.provider_data["artist_ids"],names.len());
    let album_artist_missing=t.album_artist.trim().is_empty() && crate::library_query::known_album(&t.album);
    let metadata_missing=!t.provider_data["provider_metadata"].is_object();
    if !credit_missing && !album_artist_missing && !metadata_missing {
        return Ok(None);
    }
    let previous=c.query_row("SELECT artist,album,album_artist,provider_data FROM tracks WHERE id=?1 AND source=?2",
        params![t.id,t.source],|r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?))).optional()?;
    let Some((artist,album,album_artist,raw))=previous else {return Ok(None);};
    let old:Value=serde_json::from_str(&raw).unwrap_or_default();
    let metadata=&old["provider_metadata"];
    let verified=metadata["matched"]==true && metadata["source"]==t.source && metadata["track"]["id"]==t.id;
    let mut data=t.provider_data.clone();
    if credit_missing && display_names(&artist)==names {
        if people(&old["artist_credits"]) {
            data["artist_credits"]=old["artist_credits"].clone();
        } else if ids(&old["artist_ids"],names.len()) {
            data["artist_ids"]=old["artist_ids"].clone();
            if let Some(fields)=data.as_object_mut() {fields.remove("artist_credits");}
        } else if verified && people(&metadata["artists"]) && metadata["artists"].as_array().is_some_and(|rows|
                rows.iter().filter_map(|person|person["name"].as_str()).eq(names)) {
            data["artist_credits"]=metadata["artists"].clone();
        }
    }
    if verified && metadata_missing {data["provider_metadata"]=metadata.clone();}
    let retained_album_artist=album_artist_missing && !album_artist.is_empty() && album==t.album
        && old["release_id"].as_str().zip(t.provider_data["release_id"].as_str()).is_none_or(|(a,b)|a==b);
    if !retained_album_artist && data==t.provider_data {
        return Ok(None);
    }
    let mut updated=t.clone();
    updated.provider_data=data;
    if retained_album_artist {updated.album_artist=album_artist;}
    Ok(Some(updated))
}

pub fn index(c:&Connection,t:&crate::models::Track)->anyhow::Result<()> {
 c.execute("DELETE FROM track_artists WHERE track_id=?1",[&t.id])?;
 for (position,credit) in credits(&t.source,&t.artist,&t.provider_data).iter().enumerate(){
  c.execute("INSERT INTO track_artists(track_id,artist_id,name,position) VALUES(?1,?2,?3,?4)",params![t.id,credit.id,credit.name,position as i64])?;
  for key in ["provider_metadata"] {
   let metadata=&t.provider_data[key];
   if metadata["matched"]!=true {continue;}
   if let Some(person)=metadata["artists"].as_array().and_then(|v|v.iter().find(|v|v["name"].as_str()==Some(&credit.name))) {
    let image=person["image_url"].as_str().filter(|u|u.starts_with("https://"));
    if image.is_some()||person["description"].as_str().is_some_and(|s|!s.is_empty()) {
     let image=image.and_then(|u|crate::media_assets::register(c,u).ok());
     let value=json!({"source":metadata["source"],"image_url":image,"description":person["description"]});
     c.execute("INSERT INTO artist_metadata(artist_id,data)VALUES(?1,?2) ON CONFLICT(artist_id)DO UPDATE SET data=json_patch(artist_metadata.data,excluded.data)",params![credit.id,value.to_string()])?;
    }
   }
  }
 }Ok(())
}
pub fn migrate(tx:&rusqlite::Transaction<'_>)->anyhow::Result<()> {
 if tx.query_row("SELECT EXISTS(SELECT 1 FROM settings WHERE key='artist_credits_v3')",[],|r|r.get::<_,bool>(0))?{return Ok(());}
 let mut after=0i64;
 loop {
  let batch=tx.prepare("SELECT rowid AS migration_rowid,* FROM tracks WHERE rowid>?1 ORDER BY rowid LIMIT 256")?.query_map([after],|r|Ok((r.get::<_,i64>("migration_rowid")?,crate::models::Track::from_row(r)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
  if batch.is_empty(){break;}
  for(row,t)in batch{index(tx,&t)?;after=row;}
 }
 tx.execute("INSERT INTO settings(key,value) VALUES('artist_credits_v3','true')",[])?;Ok(())
}
pub fn release_key(source:&str,data:&Value)->Option<String>{
 let provider=data["cached_from"]["source"].as_str().filter(|_|source=="local").unwrap_or(source);
 let external=data["release_id"].as_str()?;
 if crate::connectors::valid_id(provider)&&!external.is_empty()&&external.len()<=128&&!external.chars().any(char::is_control){Some(format!("release:{provider}:{external}"))}else{None}
}

pub(crate) fn recording_origin(t: &crate::models::Track) -> (&str, &str) {
 if t.source=="local" {
  if let Some(origin)=t.provider_data["cached_from"]["source"].as_str().zip(t.provider_data["cached_from"]["track_id"].as_str()) {
   return origin;
  }
 }
 (&t.source,&t.id)
}

/// Reconcile stored tags using a confirmed response for this exact source recording.
pub(crate) fn reconcile(c:&Connection,t:&mut crate::models::Track,metadata:&Value)->anyhow::Result<bool>{
 let (source,original)=recording_origin(t);
 if source=="local"{return Ok(false);}
 let confirmed=&metadata["track"];
 if crate::metadata::manual(&t.provider_data)||metadata["matched"]!=true||metadata["source"]!=source||confirmed["id"]!=original{return Ok(false);}
 let known=|name:&str|!matches!(name.trim().to_lowercase().as_str(),""|"unknown"|"unknown artist"|"未知艺术家"|"艺人未标注");
 let normalize=crate::music_identity::normalized_name;
 let valid_id=|id:&str|!id.is_empty()&&id.len()<=128&&!id.chars().any(char::is_control);
 let mut updated=t.clone();
 if let Some(people)=metadata["artists"].as_array().filter(|people|!people.is_empty()&&people.len()<=64){
  let verified=people.iter().map(|person|Some((person["id"].as_str().filter(|id|valid_id(id))?,person["name"].as_str().filter(|name|known(name))?))).collect::<Option<Vec<_>>>();
  if let Some(verified)=verified.filter(|people|people.iter().map(|p|p.0).collect::<std::collections::HashSet<_>>().len()==people.len()){
   let display=display_names(&t.artist);
   let sole_credit=verified.len()==1&&display.len()==1;
   let matches_names=(!known(&t.artist))||sole_credit
    || (display.len()==verified.len()&&display.iter().zip(&verified).all(|(old,(_,name))|normalize(old)==normalize(name)));
   let conflicts=t.provider_data["artist_credits"].as_array().into_iter().flatten().any(|person|{
    person["id"].as_str().filter(|id|valid_id(id)).is_some_and(|id|!verified.iter().any(|(v,_)|*v==id))
   })||t.provider_data["artist_ids"].as_array().into_iter().flatten().filter_map(Value::as_str)
     .any(|id|valid_id(id)&&!verified.iter().any(|(v,_)|*v==id));
   if matches_names&&!conflicts {
    updated.provider_data["artist_credits"]=json!(verified.iter().map(|(id,name)|json!({"id":id,"name":if sole_credit&&known(&t.artist){display[0]}else{name}})).collect::<Vec<_>>());
    updated.provider_data["artist_ids"]=json!(verified.iter().map(|(id,_)|id).collect::<Vec<_>>());
    if !known(&updated.artist){updated.artist=verified.iter().map(|(_,name)|*name).collect::<Vec<_>>().join(" / ");}
   }
  }
 }
 let release=confirmed["provider_data"]["release_id"].as_str();
 let same_release=t.provider_data["release_id"].as_str().zip(release).is_none_or(|(a,b)|a==b);
 if !known(&t.album_artist)&&crate::library_query::known_album(&t.album)&&same_release
  && confirmed["album"].as_str().is_some_and(|album|normalize(album)==normalize(&t.album)) {
  if let Some(artist)=confirmed["album_artist"].as_str().filter(|name|known(name)) {updated.album_artist=artist.to_owned();}
 }
 if updated.artist==t.artist&&updated.album_artist==t.album_artist&&updated.provider_data==t.provider_data{return Ok(false);}
 let previous=c.prepare("SELECT artist_id,name FROM track_artists WHERE track_id=?1")?
  .query_map([&t.id],|r|Ok(Credit{id:r.get(0)?,name:r.get(1)?}))?.collect::<rusqlite::Result<Vec<_>>>()?;
 let next=credits(&updated.source,&updated.artist,&updated.provider_data);
 c.execute("UPDATE tracks SET artist=?2,artist_id=?3,album_artist=?4,provider_data=?5 WHERE id=?1",
  params![updated.id,updated.artist,crate::auth::hash(&updated.artist),updated.album_artist,updated.provider_data.to_string()])?;
 if updated.artist!=t.artist{crate::library::index_search(c,&updated)?;}
 index(c,&updated)?;
 let path=c.query_row("SELECT path FROM tracks WHERE id=?1",[&updated.id],|r|r.get::<_,Option<String>>(0))?;
 crate::music_identity::index(c,&updated,path.as_deref())?;
 for old in previous.iter().filter(|old|old.id==credit(source,&old.name,None).id){
  let mut matches=next.iter().filter(|new|normalize(&new.name)==normalize(&old.name));
  if let Some(new)=matches.next().filter(|new|new.id!=old.id&&matches.next().is_none()){
   c.execute("INSERT OR IGNORE INTO artist_credit_redirects(legacy_id,artist_id)VALUES(?1,?2)",params![old.id,new.id])?;
   if canonical_id(c,&old.id)?==new.id {
    c.execute("INSERT OR IGNORE INTO artist_metadata(artist_id,data) SELECT ?2,data FROM artist_metadata WHERE artist_id=?1",params![old.id,new.id])?;
    c.execute("INSERT OR IGNORE INTO catalog_profiles(kind,entity_id,automatic,manual,revision,updated_at)
     SELECT kind,?2,automatic,manual,revision,updated_at FROM catalog_profiles WHERE kind='artist' AND entity_id=?1",params![old.id,new.id])?;
   }
  }
 }
 *t=updated;
 Ok(true)
}

fn canonical_id(c:&Connection,id:&str)->anyhow::Result<String>{
 let resolved=c.query_row("SELECT CASE WHEN COUNT(*)=1 THEN MIN(artist_id) END FROM artist_credit_redirects
  WHERE legacy_id=?1 AND NOT EXISTS(SELECT 1 FROM track_artists WHERE artist_id=?1)",[id],|r|r.get::<_,Option<String>>(0))?;
 Ok(resolved.unwrap_or_else(||id.to_owned()))
}
pub(crate) async fn canonical(s:&crate::state::AppState,id:String)->crate::error::ApiResult<String>{
 Ok(s.db.read(move|c|canonical_id(c,&id)).await?)
}

pub(crate) fn repair_saved_metadata(c:&Connection)->anyhow::Result<()> {
 let mut after=0i64;
 loop {
  let tracks=c.prepare("SELECT rowid AS repair_rowid,t.* FROM tracks t WHERE rowid>?1
   AND json_extract(provider_data,'$.provider_metadata.matched')=1 ORDER BY rowid LIMIT 128")?
   .query_map([after],|r|Ok((r.get::<_,i64>("repair_rowid")?,crate::models::Track::from_row(r)?)))?
   .collect::<rusqlite::Result<Vec<_>>>()?;
  if tracks.is_empty(){break;}
  for (row,mut t) in tracks {
   let metadata=t.provider_data["provider_metadata"].clone();
   reconcile(c,&mut t,&metadata)?;
   after=row;
  }
 }
 Ok(())
}
/// Upgrade a legacy online record on navigation when its connector can verify its credits.
async fn hydrate_credits(s:&crate::state::AppState,track:crate::models::Track)->crate::error::ApiResult<crate::models::Track>{
 let stable=structured_credits(&track.source,&track.provider_data,&display_names(&track.artist));
 let stored=["artist_credits","artist_ids"].iter().any(|key|track.provider_data[*key].as_array().is_some_and(|rows|!rows.is_empty()));
 if track.source=="local"||crate::metadata::manual(&track.provider_data)
     || (stored&&!stable.is_empty()&&stable.iter().all(|person|person.id!=credit(&track.source,&person.name,None).id)
      && !track.album_artist.trim().is_empty()) {return Ok(track);}
 let metadata=&track.provider_data["provider_metadata"];
 if metadata["matched"]==true && metadata["source"]==track.source && metadata["track"]["id"]==track.id
     && metadata["artists"].as_array().is_some_and(|people|!people.is_empty()) {
  let id=track.id.clone();
  let (updated,changed)=s.db.run(move|c|{
   let tx=c.transaction()?;
   let mut current=tx.query_row("SELECT * FROM tracks WHERE id=?1",[&id],crate::models::Track::from_row)?;
   let metadata=current.provider_data["provider_metadata"].clone();
   let changed=reconcile(&tx,&mut current,&metadata)?;
   tx.commit()?;
   Ok((current,changed))
  }).await?;
  if changed {s.emit("library",json!({"reason":"artist_credits"}));}
  return Ok(updated);
 }
 let Ok(manifest)=crate::connectors::manifest(s,&track.source).await else{return Ok(track);};
 if !manifest["capabilities"].as_array().is_some_and(|v|v.iter().any(|v|v=="metadata"))
    || !crate::accounts::scope::online_allowed(&track.source)
    || crate::plugin::check_enabled(s,&track.source).await.is_err(){return Ok(track);}
 let generation=crate::provider_session::start(s,&track.source).await?;
 let Ok(value)=s.plugin.call(&track.source,"metadata",json!({"track":track,"section":"basic"})).await else{return Ok(track);};
 if value["matched"]!=true||value["source"]!=track.source||value["track"]["id"]!=track.id{return Ok(track);}
 let (updated,changed)=s.db.run(move|c|{
  let tx=c.transaction()?;
  crate::provider_session::check(&tx,&track.source,generation)?;
  let mut current=tx.query_row("SELECT * FROM tracks WHERE id=?1",[&track.id],crate::models::Track::from_row)?;
  let changed=reconcile(&tx,&mut current,&value)?;
  tx.commit()?;
  Ok((current,changed))
 }).await?;
 if changed {s.emit("library",json!({"reason":"artist_credits"}));}
 Ok(updated)
}
#[derive(Deserialize)]
pub struct LinkRequest {#[serde(default)]pub resolve_credits:bool,#[serde(default)]pub track_id:Option<String>,pub artist:String,pub album:String,#[serde(default)]pub album_artist:Option<String>,#[serde(default)]pub source:String,#[serde(default)]pub provider_data:Value}
pub async fn links(axum::extract::State(s):axum::extract::State<crate::state::AppState>,a:crate::auth::Auth,axum::Json(mut v):axum::Json<LinkRequest>)->crate::error::ApiResult<axum::Json<Value>> {
 a.require("read")?;
 if v.artist.len()>8192||v.album.len()>8192||v.source.len()>128{return Err(crate::error::ApiError::bad("音乐资料过长"));}
 if a.role=="external" {
  // Resolve only indexed, authorized records. Caller metadata never creates or
  // hydrates a shared catalogue identity on behalf of an external account.
  let id=v.track_id.take().filter(|v|!v.is_empty()&&v.len()<=512).ok_or_else(crate::error::ApiError::missing)?;
  let name=v.artist.clone();let permission=crate::accounts::scope::predicate("t");
  let track=s.db.read(move|c|Ok(c.query_row(&format!("SELECT t.* FROM tracks t WHERE (t.id=?1 OR (t.album_id=?1 AND t.artist=?2)) AND {permission} ORDER BY t.id=?1 DESC,t.id LIMIT 1"),params![id,name],crate::models::Track::from_row).optional()?)).await?.ok_or_else(crate::error::ApiError::missing)?;
  v.artist=track.artist;v.album=track.album;v.album_artist=Some(track.album_artist);v.source=track.source;v.provider_data=track.provider_data;
 } else if let Some(id)=v.track_id.take().filter(|v|v.len()<=512) {
  let name=v.artist.clone();
  if let Some(track)=s.db.read(move|c|Ok(c.query_row("SELECT * FROM tracks WHERE id=?1 OR (album_id=?1 AND artist=?2) ORDER BY id=?1 DESC,id LIMIT 1",params![id,name],crate::models::Track::from_row).optional()?)).await?{
   let track=if v.resolve_credits {hydrate_credits(&s,track).await?}else{track};
   v.artist=track.artist;v.album=track.album;v.album_artist=Some(track.album_artist);v.source=track.source;v.provider_data=track.provider_data;
  }
 }
 let album_artist=v.album_artist.as_deref().unwrap_or(&v.artist);
 Ok(axum::Json(json!({"resolved":!v.source.is_empty(),"artists":credits(&v.source,&v.artist,&v.provider_data),"album":{"id":release_key(&v.source,&v.provider_data).unwrap_or_else(||crate::auth::hash(&format!("{}\0{}\0{}",v.source,album_artist,v.album))),"title":v.album}})))
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn provider_ids_separate_collaborators_without_splitting_band_names(){
  let a=credits("qqmusic","Crush / IU",&json!({"artist_ids":["crush","iu"]}));assert_eq!(a.len(),2);assert_eq!(a[1].id,credits("qqmusic","IU",&json!({"artist_ids":["iu"]}))[0].id);
  let legacy=json!({"provider_metadata":{"matched":true,"source":"qqmusic","track":{"artist":"Crush / IU"},"artists":[{"id":"crush","name":"Crush"},{"id":"iu","name":"IU"}]}});assert_eq!(credits("qqmusic","Crush / IU",&legacy)[1].id,a[1].id);assert_eq!(credits("qqmusic","Another",&legacy).len(),1);
  assert_eq!(credits("qqmusic","Crush & IU",&legacy)[1].id,a[1].id);
  assert_ne!(credits("qqmusic","Someone & IU",&legacy)[1].id,a[1].id);
  assert_eq!(credits("local","AC/DC",&json!({})).len(),1);assert_eq!(credits("local","Earth, Wind & Fire",&json!({})).len(),1);
  let ambiguous = credits("qqmusic","A / B",&json!({"artist_ids":["a"]}));
  assert_eq!(ambiguous.len(), 2);
  assert_eq!(ambiguous[0].id,credit("qqmusic","A",None).id);
  assert_ne!(credits("qqmusic","IU",&json!({"artist_ids":["other"]}))[0].id,a[1].id);
 }

 #[test]
 fn display_collaborations_preserve_bands_and_structured_credits() {
    for band in BANDS {
        assert_eq!(display_names(band), [*band]);
        let collaboration = format!("{band} feat. Guest");
        assert_eq!(display_names(&collaboration), [*band, "Guest"]);
    }
    for (text, expected) in [
        ("Martin Garrix & Dua Lipa", vec!["Martin Garrix", "Dua Lipa"]),
        ("A feat. B & C", vec!["A", "B", "C"]),
        ("A (FEAT. B & C)", vec!["A", "B", "C"]),
        ("Dua Lipa WITH Earth, Wind & Fire", vec!["Dua Lipa", "Earth, Wind & Fire"]),
        ("A, B,C / D; E；F、G × H VS. I FT. J featuring K", vec!["A","B","C","D","E","F","G","H","I","J","K"]),
    ] {
        assert_eq!(display_names(text), expected);
    }
    let structured = json!({"artist_credits":[{"name":"A & B","id":"band"},{"name":"C"}]});
    let credits = credits("fixture", "A & B & C", &structured);
    assert_eq!(credits[0].name, "A & B");
    assert_eq!(credits.len(), 2);
 }
}
