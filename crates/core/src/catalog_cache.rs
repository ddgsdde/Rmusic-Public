//! Persistent catalog snapshots and revisioned, field-level human overrides.
use crate::{
    auth::Auth,
    error::{ApiError, ApiResult},
    state::AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
pub const FIELDS: &[&str] = &[
    "description",
    "image_url",
    "genre",
    "language",
    "label",
    "release_date",
    "birthday",
    "birthplace",
    "country",
    "alias",
    "foreign_name",
    "company",
    "instrument",
    "tag",
];
pub fn image(c: &rusqlite::Connection, profile: &mut Value) {
    if let Some(url) = profile["image_url"].as_str() {
        if let Ok(local) = crate::media_assets::register(c, url) {
            profile["image_url"] = json!(local);
        }
    }
}
pub async fn profile(s: &AppState, kind: &str, id: &str) -> ApiResult<Value> {
    let (kind, id) = (kind.to_owned(), id.to_owned());
    Ok(s.db.read(move|c|{let row=c.query_row("SELECT automatic,manual,revision,updated_at FROM catalog_profiles WHERE kind=?1 AND entity_id=?2",params![kind,id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?))).optional()?;
 let (mut value,mut manual,revision,updated)=row.map(|(a,m,r,t)|(serde_json::from_str::<Value>(&a).unwrap_or(json!({})),serde_json::from_str::<Value>(&m).unwrap_or(json!({})),r,t)).unwrap_or((json!({}),json!({}),0,0));
 if let (Some(source), Some(epoch))=(value["source"].as_str(),value["catalog_session"].as_i64()) {
     if !crate::accounts::scope::online_allowed(source) || crate::provider_session::check(c,source,epoch).is_err() {
         value=json!({});
     }
 }
 let mut provenance=value.as_object_mut().and_then(|m|m.remove("_provenance")).unwrap_or(json!({}));let mut alternatives=value.as_object_mut().and_then(|m|m.remove("_alternatives")).unwrap_or(json!({}));
 let mut sources=manual.as_object_mut().and_then(|m|m.remove("_selected_sources")).unwrap_or(json!({}));
 if kind=="track" {
  if crate::accounts::scope::current().is_some_and(|(_,policy)|policy.is_some()) {
   let visible=|source:&Value| source.as_str().is_some_and(|id| matches!(id,"local"|"auto"|"manual")
       || crate::accounts::scope::online_allowed(id));
   if let Some(fields)=provenance.as_object_mut(){fields.retain(|field,source|{
    let allowed=visible(source);
    if !allowed {if let Some(profile)=value.as_object_mut(){profile.remove(field);}}
    allowed
   });}
   if let Some(fields)=alternatives.as_object_mut(){fields.retain(|_,options|{
    let Some(options)=options.as_array_mut() else {return false;};
    options.retain(|option|visible(&option["source"]));
    !options.is_empty()
   });}
   if let Some(fields)=sources.as_object_mut(){fields.retain(|_,source|visible(source));}
  }
  if let Some(fields)=sources.as_object(){for(field,source)in fields{
   if let Some(option)=alternatives[field].as_array().into_iter().flatten().find(|option|
     option["source"]==*source && source.as_str().is_some_and(crate::accounts::scope::online_allowed)) {
     value[field]=option["value"].clone();
     provenance[field]=source.clone();
   }
  }}
 }
 if let Some(fields)=manual.as_object(){for(k,v)in fields{value[k]=v.clone();provenance[k]=json!("manual");}}
 Ok(json!({"profile":value,"manual":manual,"revision":revision,"updated_at":updated,"provenance":provenance,"field_sources":alternatives,"selected_sources":sources}))}).await?)
}
pub async fn save(s: &AppState, kind: &str, id: &str, profile: Value) -> ApiResult<()> {
    save_profile(s, kind, id, profile, true).await
}
pub(crate) async fn save_preview(s: &AppState, kind: &str, id: &str, profile: Value) -> ApiResult<()> {
    save_profile(s, kind, id, profile, false).await
}
async fn save_profile(s: &AppState, kind: &str, id: &str, mut profile: Value, update_tracks: bool) -> ApiResult<()> {
    let kind = kind.to_owned();
    let id = id.to_owned();
    let saved=s.db.run(move|c|{
 if let Some(expected)=profile.as_object_mut().and_then(|v|v.remove("_alias_members")) {let mut actual=crate::catalog_aliases::component(c,&kind,&id)?;actual.sort();let mut expected:Vec<String>=serde_json::from_value(expected)?;expected.sort();if actual!=expected{return Ok((false,0));}}
 image(c,&mut profile);
 if let Some(rows)=profile["_alternatives"]["image_url"].as_array_mut(){for row in rows{if let Some(url)=row["value"].as_str(){if let Ok(stable)=crate::media_assets::register(c,url){row["value"]=json!(stable);}}}}

 if let Some(url)=profile["image_url"].as_str(){crate::artwork_recovery::bind(c,&kind,&id,url)?;}
 let old=c.query_row("SELECT automatic,manual FROM catalog_profiles WHERE kind=?1 AND entity_id=?2",params![kind,id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))).optional()?;
 if let Some((old,manual))=old {let manual:Value=serde_json::from_str(&manual)?;let mut previous:Value=serde_json::from_str(&old)?;if let Some(fields)=profile.as_object(){for(k,v)in fields{if !v.is_null() && !v.as_str().is_some_and(str::is_empty) && !v.as_array().is_some_and(Vec::is_empty) && !v.as_object().is_some_and(serde_json::Map::is_empty) && !(kind=="track" && k=="image_url" && manual.get(k)==Some(v)){if ["_provenance","_alternatives"].contains(&k.as_str()){if let Some(fields)=v.as_object(){for(f,v)in fields{previous[k][f]=v.clone();}}}else{previous[k]=v.clone();}}}}profile=previous;}
 c.execute("INSERT INTO catalog_profiles(kind,entity_id,automatic)VALUES(?1,?2,?3) ON CONFLICT(kind,entity_id)DO UPDATE SET automatic=excluded.automatic,updated_at=unixepoch() WHERE catalog_profiles.automatic<>excluded.automatic",params![kind,id,profile.to_string()])?;let changed=if update_tracks&&kind=="album"{crate::album_artwork::refresh(c,&id)?}else{0};Ok((true,changed))}).await?;
    if !saved.0 {
        return Err(ApiError(
            axum::http::StatusCode::CONFLICT,
            "catalog_alias_conflict".into(),
            "资料关联已变化，请刷新".into(),
        ));
    }
    if saved.1>0 {s.refresh_queue_metadata().await?;s.emit("library",json!({"reason":"album_artwork"}));}
    Ok(())
}
#[derive(Deserialize)]
pub struct Edit {
    pub expected_revision: i64,
    pub fields: Value,
    #[serde(default)]
    pub unlock: Vec<String>,
    #[serde(default)]
    pub sources: std::collections::BTreeMap<String, String>,
}
pub async fn edit(
    State(s): State<AppState>,
    a: Auth,
    Path((kind, id)): Path<(String, String)>,
    Json(mut edit): Json<Edit>,
) -> ApiResult<Json<Value>> {
    a.require("library")?;
    if !["album", "artist", "track"].contains(&kind.as_str())
        || id.len() > 512
        || edit.expected_revision < 0
        || edit.expected_revision == i64::MAX
    {
        return Err(ApiError::bad("资料身份或修订号无效"));
    }
    let id=if kind=="artist"{crate::artist_credits::canonical(&s,id).await?}else{id};
    let target = id.clone();
    let category = kind.clone();
    let exists =
        s.db.read(move |c| {
            let condition = if category == "track" {
                "t.id=?1".into()
            } else {
                format!("t.id IN ({})", crate::catalog_detail::direct_ids(&category))
            };
            Ok(c.query_row(
                &format!("SELECT EXISTS(SELECT 1 FROM tracks t WHERE {condition})"),
                [target],
                |r| r.get::<_, bool>(0),
            )?)
        })
        .await?;
    if !exists && (kind != "artist" || crate::catalog_preview::entity(&s, "artist", &id, None).await?.is_empty()) {
        return Err(ApiError::missing());
    }
    let fields = edit
        .fields
        .as_object()
        .ok_or_else(|| ApiError::bad("资料须为字段对象"))?;
    for (k, v) in fields {
        if !FIELDS.contains(&k.as_str()) || v.as_str().is_none_or(|v| v.len() > 80000) {
            return Err(ApiError::bad("资料字段无效或过长"));
        }
        if k == "image_url" {
            let url = v.as_str().unwrap();
            if !url.is_empty()
                && !url.starts_with("https://")
                && !["/api/v1/covers/", "/api/v1/artwork/"]
                    .iter()
                    .any(|prefix| {
                        url.strip_prefix(prefix).is_some_and(|key| {
                            key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())
                        })
                    })
            {
                return Err(ApiError::bad("封面必须使用HTTPS或Core图片地址"));
            }
        }
    }
    if edit.unlock.len() > FIELDS.len() || edit.unlock.iter().any(|k| !FIELDS.contains(&k.as_str()))
    {
        return Err(ApiError::bad("解除保护字段无效"));
    }
    if !edit.sources.is_empty() {
        let (providers, fields) = match kind.as_str() {
            "artist" => (crate::artist_profiles::providers(&s).await, crate::artist_profiles::FIELDS),
            "track" => (crate::connectors::ordered_metadata_providers(&s).await, FIELDS),
            _ => (vec![], &[][..]),
        };
        if edit.sources.iter().any(|(field, source)| !fields.contains(&field.as_str())
            || (!matches!(source.as_str(), "auto" | "manual") && !providers.contains(source))) {
            return Err(ApiError::bad("资料来源无效"));
        }
    }
    let key = id.clone();
    let k = kind.clone();
    let result=s.db.run(move|c|{let tx=c.transaction()?;
 let row=tx.query_row("SELECT automatic,manual,revision FROM catalog_profiles WHERE kind=?1 AND entity_id=?2",params![k,key],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?))).optional()?.unwrap_or(("{}".into(),"{}".into(),0));if row.2!=edit.expected_revision{return Ok(false);}
 let mut automatic:Value=serde_json::from_str(&row.0)?;
 let mut manual:Value=serde_json::from_str(&row.1)?;
 let cover_changed=k=="track" && (edit.fields.get("image_url").is_some() || edit.unlock.iter().any(|f|f=="image_url"));
 if cover_changed && automatic.get("image_url").is_none() && manual.get("image_url").is_none(){
  let old=tx.query_row("SELECT cover_url FROM tracks WHERE id=?1",[&key],|r|r.get::<_,Option<String>>(0))?;automatic["image_url"]=json!(old.unwrap_or_default());
 }
 image(&tx,&mut edit.fields);
 for(field,value)in edit.fields.as_object().unwrap(){
    let changed=manual.get(field)!=Some(value);
    manual[field]=value.clone();
    if changed && k=="artist" && crate::artist_profiles::FIELDS.contains(&field.as_str()){
        manual["_selected_sources"][field]=json!("manual");
    }
 }
 for key in edit.unlock{
    manual.as_object_mut().unwrap().remove(&key);
    if manual["_selected_sources"][&key]=="manual" {
        if let Some(sources)=manual["_selected_sources"].as_object_mut(){sources.remove(&key);}
    }
 }
 for (field,source) in edit.sources {
    manual["_selected_sources"][field]=json!(source);
 }
 tx.execute("INSERT INTO catalog_profiles(kind,entity_id,automatic,manual,revision)VALUES(?1,?2,?3,?4,1) ON CONFLICT(kind,entity_id)DO UPDATE SET automatic=excluded.automatic,manual=excluded.manual,revision=revision+1,updated_at=unixepoch()",params![k,key,automatic.to_string(),manual.to_string()])?;
 if cover_changed {let cover=manual.get("image_url").or_else(||automatic.get("image_url")).and_then(Value::as_str).filter(|s|!s.is_empty());tx.execute("UPDATE tracks SET cover_url=?1 WHERE id=?2",params![cover,key])?;}if k=="album"{crate::album_artwork::refresh(&tx,&key)?;}else if k=="track"&&cover_changed{let track=tx.query_row("SELECT * FROM tracks WHERE id=?1",[&key],crate::models::Track::from_row)?;crate::cached_artwork::refresh(&tx,&track)?;}tx.commit()?;Ok(true)}).await?;
    if !result {
        return Err(ApiError(
            axum::http::StatusCode::CONFLICT,
            "metadata_conflict".into(),
            "资料已在其他设备修改，请重新载入后再保存".into(),
        ));
    }
    if kind == "track" || kind == "album" {
        s.refresh_queue_metadata().await?;
    }
    s.emit("library", json!({"reason":"catalog_metadata"}));
    Ok(Json(profile(&s, &kind, &id).await?))
}
pub async fn get(
    State(s): State<AppState>,
    a: Auth,
    Path((kind, id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    a.require("read")?;
    if !["album", "artist", "track"].contains(&kind.as_str()) || id.len() > 512 {
        return Err(ApiError::bad("资料身份无效"));
    }
    let id=if kind=="artist"{crate::artist_credits::canonical(&s,id).await?}else{id};
    Ok(Json(profile(&s, &kind, &id).await?))
}
/// Read the document and its age in the same SQLite snapshot. Decode outside the
/// read lane so large catalogues do not delay other page or playback requests.
pub async fn snapshot(s: &AppState, key: String, page: u32, ttl: i64) -> ApiResult<(Option<Value>, bool)> {
    let row = s.db.read(move |c| {
        Ok(c.query_row(
            "SELECT data,updated_at>=unixepoch()-?3 FROM catalog_pages WHERE cache_key=?1 AND page=?2",
            params![key, page, ttl],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)),
        ).optional()?)
    }).await?;
    Ok(match row {
        Some((data, fresh)) => {
            let value = serde_json::from_str(&data).ok();
            let usable = fresh && value.is_some();
            (value, usable)
        }
        None => (None, false),
    })
}

#[cfg(test)]
pub async fn load_page(s: &AppState, key: String, page: u32) -> ApiResult<Option<Value>> {
    Ok(snapshot(s,key,page,86400).await?.0)
}
#[cfg(test)]
pub async fn page_fresh(s: &AppState, key: String, page: u32) -> ApiResult<bool> {
    Ok(snapshot(s,key,page,86400).await?.1)
}
pub async fn save_page(
    s: &AppState,
    key: String,
    page: u32,
    value: &Value,
    refresh: bool,
) -> ApiResult<()> {
    let data = value.to_string();
    s.db.run(move|c|{let tx=c.transaction()?;if refresh{tx.execute("DELETE FROM catalog_pages WHERE cache_key=?1",[&key])?;}tx.execute("INSERT INTO catalog_pages(cache_key,page,data)VALUES(?1,?2,?3) ON CONFLICT(cache_key,page)DO UPDATE SET data=excluded.data,updated_at=unixepoch()",params![key,page,data])?;tx.commit()?;Ok(())}).await?;
    Ok(())
}
