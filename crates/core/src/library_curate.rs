//! Corrections to indexed local tracks. The original files are managed separately.
use axum::{extract::{Query, State}, Json};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{auth::Auth, error::{ApiError, ApiResult}, models::Track, state::AppState};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Fields {
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    album_artist: Option<String>,
    disc_number: Option<u32>,
    track_number: Option<u32>,
}

impl Fields {
    fn validate(&self) -> bool {
        [&self.title, &self.artist, &self.album, &self.album_artist].into_iter().flatten()
            .all(|text| !text.trim().is_empty() && text.len() <= 512)
            && self.disc_number.is_none_or(|n| (1..=999).contains(&n))
            && self.track_number.is_none_or(|n| (1..=9999).contains(&n))
    }

    fn apply(&self, track: &mut Track) {
        if let Some(value) = &self.title { track.title = value.trim().to_owned(); }
        if let Some(value) = &self.artist {
            let name = value.trim();
            if track.artist != name {
                if let Some(data) = track.provider_data.as_object_mut() {
                    for key in ["artist_credits", "artist_ids", "canonical_artist_names"] { data.remove(key); }
                }
                if self.album_artist.is_none() && track.album_artist == track.artist {
                    track.album_artist = name.to_owned();
                }
            }
            track.artist = name.to_owned();
        }
        if let Some(value) = &self.album { track.album = value.trim().to_owned(); }
        if let Some(value) = &self.album_artist { track.album_artist = value.trim().to_owned(); }
        if let Some(value) = self.disc_number { track.disc_number = value; }
        if let Some(value) = self.track_number { track.track_number = value; }
    }
}

pub(crate) fn retained(c: &Connection, track: &Track) -> anyhow::Result<Option<Track>> {
    if track.source != "local" { return Ok(None); }
    let value = c.query_row("SELECT json_extract(provider_data,'$.manual_tags') FROM tracks WHERE id=?1",
        [&track.id], |row| row.get::<_,Option<String>>(0)).optional()?.flatten();
    let Some(value) = value else { return Ok(None); };
    let mut edited = track.clone();
    let fields: Fields = serde_json::from_str(&value)?;
    fields.apply(&mut edited);
    edited.provider_data["manual_tags"] = serde_json::from_str(&value)?;
    Ok(Some(edited))
}

#[derive(Deserialize)]
pub struct Review {
    filter: Option<String>,
    #[serde(default)]
    offset: u32,
}

pub async fn review(State(s): State<AppState>, a: Auth, Query(q): Query<Review>) -> ApiResult<Json<Value>> {
    a.require("admin")?;
    let filter = match q.filter.as_deref().unwrap_or("incomplete") {
        "all" => "1",
        "incomplete" => "(LOWER(TRIM(t.artist)) IN ('','未知艺术家','unknown artist')
            OR LOWER(TRIM(t.album)) IN ('','未知专辑','unknown album') OR t.disc_number=0 OR t.track_number=0)",
        "missing_cover" => "COALESCE(t.cover_url,'')=''",
        "unmatched" => "t.cached_from_present=0 AND COALESCE(json_extract(t.provider_data,'$.provider_metadata.matched'),0)=0
            AND json_type(t.provider_data,'$.manual_tags') IS NULL",
        "conflict" => "json_extract(t.provider_data,'$.provider_metadata.matched')=1 AND (
            (json_type(t.provider_data,'$.manual_tags.artist') IS NULL AND
                NULLIF(json_extract(t.provider_data,'$.provider_metadata.track.artist'),'') COLLATE NOCASE <> t.artist)
            OR (json_type(t.provider_data,'$.manual_tags.album') IS NULL AND
                NULLIF(json_extract(t.provider_data,'$.provider_metadata.track.album'),'') COLLATE NOCASE <> t.album)
            OR (json_type(t.provider_data,'$.manual_tags.disc_number') IS NULL AND
                json_extract(t.provider_data,'$.provider_metadata.track.disc_number') > 0 AND
                json_extract(t.provider_data,'$.provider_metadata.track.disc_number') <> t.disc_number)
            OR (json_type(t.provider_data,'$.manual_tags.track_number') IS NULL AND
                json_extract(t.provider_data,'$.provider_metadata.track.track_number') > 0 AND
                json_extract(t.provider_data,'$.provider_metadata.track.track_number') <> t.track_number))",
        _ => return Err(ApiError::bad("未知资料筛选")),
    };
    let value = s.db.read(move |c| {
        let condition = format!("t.source='local' AND t.available=1 AND t.path IS NOT NULL AND {filter}");
        let total = c.query_row(&format!("SELECT COUNT(*) FROM tracks t WHERE {condition}"),[],|r|r.get::<_,i64>(0))?;
        let rows = c.prepare(&format!("SELECT t.* FROM tracks t WHERE {condition} ORDER BY t.album,t.disc_number,t.track_number,t.id LIMIT 50 OFFSET ?1"))?
            .query_map([q.offset], Track::from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(json!({"items":rows,"total":total,"offset":q.offset,"limit":50}))
    }).await?;
    Ok(Json(value))
}

#[derive(Deserialize)]
pub struct Batch {
    ids: Vec<String>,
    fields: Fields,
    start_track_number: Option<u32>,
    #[serde(default)]
    preview: bool,
}

pub async fn batch(State(s): State<AppState>, a: Auth, Json(q): Json<Batch>) -> ApiResult<Json<Value>> {
    a.require("admin")?;
    let mut unique = std::collections::HashSet::new();
    if q.ids.is_empty() || q.ids.len() > 50 || !q.ids.iter().all(|id| unique.insert(id))
        || !q.fields.validate()
        || q.start_track_number.is_some_and(|n| n == 0 || n > 10000 - q.ids.len() as u32)
    {
        return Err(ApiError::bad("请选择 1–50 首不同歌曲并填写有效资料"));
    }
    let fields = serde_json::to_value(&q.fields).map_err(anyhow::Error::from)?;
    if q.start_track_number.is_none() && fields.as_object().unwrap().values().all(Value::is_null) {
        return Err(ApiError::bad("请填写需要校对的字段"));
    }
    let preview = q.preview;
    let rows = s.db.run(move |c| {
        let tx = c.transaction()?;
        let mut changes = Vec::new();
        for (index, id) in q.ids.iter().enumerate() {
            let Some((track,path,root,mtime,size,scan,lyrics)) = tx.query_row(
                "SELECT * FROM tracks WHERE id=?1 AND source='local' AND available=1 AND path IS NOT NULL",
                [id], |r| Ok((Track::from_row(r)?,r.get::<_,String>("path")?,r.get::<_,Option<String>>("root_id")?,
                r.get::<_,i64>("mtime")?,r.get::<_,i64>("size")?,r.get::<_,Option<String>>("scan_id")?,r.get::<_,Option<String>>("lyrics")?)),
            ).optional()? else { return Ok(Err(ApiError::bad("有曲目已移除或离线，请刷新校对列表"))); };
            let mut manual = track.provider_data["manual_tags"].as_object().cloned().unwrap_or_default();
            for (key,value) in fields.as_object().unwrap().iter().filter(|(_,v)| !v.is_null()) {
                manual.insert(key.clone(),value.clone());
            }
            if let Some(start) = q.start_track_number {
                manual.insert("track_number".into(),json!(start+index as u32));
            }
            let mut edited = track.clone();
            let updated = Value::Object(manual);
            serde_json::from_value::<Fields>(updated.clone())?.apply(&mut edited);
            changes.push(json!({"id":id,"before":summary(&track),"after":summary(&edited)}));
            if !preview {
                // Store the field locks before upsert so a later scan keeps the same display and identity.
                tx.execute("UPDATE tracks SET provider_data=json_set(provider_data,'$.manual_tags',json(?2)) WHERE id=?1",
                    params![id,updated.to_string()])?;
                crate::library::upsert(&tx,&edited,Some(&path),root.as_deref(),mtime,size as u64,scan.as_deref(),lyrics.as_deref())?;
            }
        }
        tx.commit()?;
        Ok(Ok(changes))
    }).await??;
    if !preview {
        s.refresh_queue_metadata().await?;
        s.emit("library",json!({"reason":"manual_tags"}));
    }
    Ok(Json(json!({"preview":preview,"items":rows})))
}

fn summary(track: &Track) -> Value {
    json!({"title":track.title,"artist":track.artist,"album":track.album,"album_artist":track.album_artist,
        "disc_number":track.disc_number,"track_number":track.track_number})
}
