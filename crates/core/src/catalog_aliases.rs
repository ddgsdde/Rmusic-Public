//! Explicit, audited entity aliases. Only human-confirmed edges connect provider catalogs.
use crate::{
    auth::Auth,
    error::{ApiError, ApiResult},
    state::AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
pub fn component(c: &Connection, kind: &str, id: &str) -> anyhow::Result<Vec<String>> {
    let rows=c.prepare("WITH RECURSIVE linked(id) AS(SELECT ?2 UNION SELECT CASE WHEN a.left_id=l.id THEN a.right_id ELSE a.left_id END FROM catalog_aliases a JOIN linked l ON a.left_id=l.id OR a.right_id=l.id WHERE a.kind=?1) SELECT id FROM linked LIMIT 33")?.query_map(params![kind,id],|r|r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    anyhow::ensure!(rows.len() <= 32, "实体关联超过32个，请先整理关联");
    Ok(rows)
}
pub(crate) fn card(c: &Connection, kind: &str, id: &str) -> anyhow::Result<Option<Value>> {
    let permission=crate::accounts::scope::predicate("t");
    let sql = if kind == "artist" {
        "SELECT a.name,t.source FROM track_artists a JOIN tracks t ON t.id=a.track_id WHERE a.artist_id=?1 AND {permission} LIMIT 1"
    } else {
        "SELECT t.album,t.source FROM tracks t WHERE (t.album_id=?1 OR t.release_key=?1) AND {permission} LIMIT 1"
    };
    let row = c
        .query_row(&sql.replace("{permission}",&permission), [id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .optional()?;
    Ok(row.map(|(name,source)|json!({"id":id,"name":name,"source":source,"basis":"manual_confirmation_required"})))
}
pub fn direct(kind: &str) -> String {
    let linked=format!("WITH RECURSIVE linked(entity_id) AS (SELECT ?1 UNION SELECT CASE WHEN a.left_id=l.entity_id THEN a.right_id ELSE a.left_id END FROM catalog_aliases a JOIN linked l ON a.left_id=l.entity_id OR a.right_id=l.entity_id WHERE a.kind='{kind}')");
    if kind == "artist" {
        return format!("{linked} SELECT track_id FROM track_artists WHERE artist_id IN(SELECT entity_id FROM linked)");
    }
    format!("{linked}, direct(id) AS (SELECT t.id FROM tracks t JOIN linked l ON t.album_id=l.entity_id UNION SELECT a.track_id FROM music_assertions a JOIN music_entities e ON e.id=a.entity_id JOIN linked l ON substr(l.entity_id,1,8)='release:' AND e.namespace||':'||e.external_id=substr(l.entity_id,9) WHERE e.kind='release' AND a.role='release' AND a.basis='source_identity') SELECT id FROM direct UNION SELECT copy.id FROM tracks origin JOIN tracks copy ON copy.recording_id=origin.recording_id AND copy.source='local' AND origin.recording_id<>'' AND copy.cached_from_track_id=origin.id AND copy.cached_from_source=origin.source WHERE origin.id IN (SELECT id FROM direct) UNION SELECT origin.id FROM tracks copy JOIN tracks origin ON origin.id=copy.cached_from_track_id AND origin.source=copy.cached_from_source AND origin.recording_id=copy.recording_id AND origin.recording_id<>'' WHERE copy.source='local' AND copy.id IN (SELECT id FROM direct)")
}
/// Identify verified artist peers and structural album candidates using the indexed recording edges.
pub(crate) fn evidence(c: &Connection, kind: &str, id: &str, name: &str) -> anyhow::Result<Vec<(String, usize)>> {
    let direct = direct(kind);
    let sql = format!(
        "SELECT a.*,b.id AS peer_id,e.external_id AS shared_recording FROM ({direct}) d
         JOIN tracks a ON a.id=d.track_id
         JOIN music_assertions aa ON aa.track_id=a.id
         JOIN music_entities e ON e.id=aa.entity_id AND e.kind='recording' AND e.namespace='isrc'
         JOIN music_assertions bb ON bb.entity_id=e.id
         JOIN tracks b ON b.id=bb.track_id AND b.source<>a.source
         WHERE ABS(a.duration-b.duration)<=2 AND a.duration>0 AND a.available=1 AND b.available=1
         ORDER BY a.id,b.id LIMIT 1200"
    ).replace("a.id=d.track_id", if kind == "artist" { "a.id=d.track_id" } else { "a.id=d.id" });
    let pairs = c.prepare(&sql)?.query_map([id], |row| {
        Ok((crate::models::Track::from_row(row)?, row.get::<_, String>("peer_id")?, row.get::<_, String>("shared_recording")?))
    })?.collect::<rusqlite::Result<Vec<_>>>()?;
    let peers = crate::library::by_ids(c, &pairs.iter().map(|(_, id, _)| id.clone()).collect::<std::collections::BTreeSet<_>>()
        .into_iter().collect::<Vec<_>>())?.into_iter().map(|t| (t.id.clone(),t)).collect::<std::collections::HashMap<_,_>>();
    let mut matched = std::collections::BTreeMap::<String, std::collections::HashSet<String>>::new();
    for (track, peer, recording) in pairs {
        let Some(peer) = peers.get(&peer) else { continue; };
        let key = if kind == "artist" && crate::music_identity::same_performer_recording(&track, peer, Some(name)) {
            crate::artist_credits::credits(&peer.source, &peer.artist, &peer.provider_data).remove(0).id
        } else if kind == "album" && track.track_number > 0 && track.track_number == peer.track_number
            && track.disc_number == peer.disc_number && !track.album.trim().is_empty()
            && crate::music_identity::normalized_name(&track.album) == crate::music_identity::normalized_name(&peer.album)
            && crate::music_identity::normalized_name(&track.album_artist) == crate::music_identity::normalized_name(&peer.album_artist)
        {
            crate::artist_credits::release_key(&peer.source, &peer.provider_data).unwrap_or_else(||
                crate::auth::hash(&format!("{}\0{}\0{}",peer.source,peer.album_artist,peer.album)))
        } else { continue; };
        if key != id { matched.entry(key).or_default().insert(recording); }
    }
    Ok(matched.into_iter().map(|(id, recordings)| (id, recordings.len())).collect())
}

pub(crate) fn verified_performer_ids(c: &Connection, id: &str, name: &str) -> anyhow::Result<String> {
    let omitted = c.prepare("SELECT CASE WHEN a.left_id=?1 THEN a.right_id ELSE a.left_id END
      FROM catalog_alias_audit a WHERE a.kind='artist' AND a.linked=0 AND (a.left_id=?1 OR a.right_id=?1)
        AND a.id=(SELECT MAX(b.id) FROM catalog_alias_audit b WHERE b.kind=a.kind AND b.left_id=a.left_id AND b.right_id=a.right_id)")?
       .query_map([id], |r| r.get::<_,String>(0))?.collect::<rusqlite::Result<std::collections::HashSet<_>>>()?;
    let ids = evidence(c, "artist", id, name)?.into_iter()
        .filter_map(|(peer, _)| (!omitted.contains(&peer)).then_some(peer)).collect::<Vec<_>>();
    Ok(json!(ids).to_string())
}

#[derive(Default, Deserialize)]
pub struct Search {
    #[serde(default)]
    q: String,
}
fn validate(kind: &str, id: &str) -> ApiResult<()> {
    if !["artist", "album"].contains(&kind) || id.is_empty() || id.len() > 256 {
        return Err(ApiError::bad("资料实体无效"));
    }
    Ok(())
}
pub async fn get(
    State(s): State<AppState>,
    a: Auth,
    Path((kind, id)): Path<(String, String)>,
    Query(q): Query<Search>,
) -> ApiResult<Json<Value>> {
    a.require("read")?;
    validate(&kind, &id)?;
    if q.q.len() > 200 {
        return Err(ApiError::bad("搜索过长"));
    }
    Ok(Json(s.db.read(move|c|{let root=card(c,&kind,&id)?;let ids=component(c,&kind,&id)?;let mut linked=ids.iter().filter_map(|id|card(c,&kind,id).transpose()).collect::<anyhow::Result<Vec<_>>>()?;for item in &mut linked{let other=item["id"].as_str().unwrap_or("");item["direct"]=json!(c.query_row("SELECT EXISTS(SELECT 1 FROM catalog_aliases WHERE kind=?1 AND ((left_id=?2 AND right_id=?3) OR (right_id=?2 AND left_id=?3)))",params![kind,id,other],|r|r.get::<_,bool>(0))?);}
 if kind == "artist" {
  if let Some(name) = root.as_ref().and_then(|item| item["name"].as_str()) {
   let peers: Vec<String> = serde_json::from_str(&verified_performer_ids(c,&id,name)?)?;
   for peer in peers.into_iter().filter(|peer| !ids.contains(peer)) {
    if let Some(mut item) = card(c,&kind,&peer)? {
     item["basis"] = json!("shared_recordings");
     item["direct"] = json!(true);
     linked.push(item);
    }
   }
  }
 }
 let sql=if kind=="artist"{"SELECT DISTINCT artist_id,name FROM track_artists WHERE instr(lower(name),lower(?1))>0 ORDER BY name COLLATE NOCASE,artist_id LIMIT 20"}else{"SELECT DISTINCT release_key,album FROM tracks WHERE trim(album)<>'' AND instr(lower(album),lower(?1))>0 ORDER BY album COLLATE NOCASE LIMIT 20"};
 let mut candidates=Vec::new();
 if let Some(name)=root.as_ref().and_then(|item| item["name"].as_str()) {
    for (other, count) in evidence(c, &kind, &id, name)? {
        if !linked.iter().any(|item| item["id"] == other) {
            if let Some(mut card) = card(c, &kind, &other)? {
                card["basis"] = json!("shared_recordings");
                card["matching_recordings"] = json!(count);
                candidates.push(card);
            }
        }
    }
 }
 if !q.q.trim().is_empty() {
    for other in c.prepare(sql)?.query_map([q.q], |row| row.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()? {
        if !ids.contains(&other) && !candidates.iter().any(|item| item["id"] == other) {
            if let Some(card) = card(c, &kind, &other)? { candidates.push(card); }
        }
    }
 }
 let revision=c.query_row("SELECT COALESCE(MAX(id),0) FROM catalog_alias_audit WHERE kind=?1",[kind],|r|r.get::<_,i64>(0))?;
 Ok(json!({"entity":root,"items":linked,"candidates":candidates,"revision":revision,"automatic_merge":false}))}).await?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub(crate) other_id: String,
    pub(crate) linked: bool,
    pub(crate) expected_revision: u64,
    #[serde(default)]
    pub(crate) preview_only: bool,
}
pub async fn put(
    State(s): State<AppState>,
    a: Auth,
    Path((kind, id)): Path<(String, String)>,
    Json(q): Json<Edit>,
) -> ApiResult<Json<Value>> {
    a.require("library")?;
    validate(&kind, &id)?;
    validate(&kind, &q.other_id)?;
    if id == q.other_id {
        return Err(ApiError::bad("不能关联自身"));
    }
    let (candidate_kind, candidate_id) = (kind.clone(), q.other_id.clone());
    let mut preview = None;
    if q.linked && s.db.read(move |c| Ok(card(c, &candidate_kind, &candidate_id)?.is_none())).await? {
        if let Some(track) = crate::catalog_preview::entity(&s, &kind, &q.other_id, None).await?.first() {
            preview = crate::catalog_preview::matching(&s, std::slice::from_ref(&track.id)).await.pop();
        }
    }
    let value = s.db.run(move |c| {
        let tx = c.transaction()?;
        if let Some(mut preview) = preview {
            if !tx.query_row("SELECT EXISTS(SELECT 1 FROM tracks WHERE id=?1)", [&preview.track.id], |r| r.get::<_,bool>(0))? {
                crate::provider_session::check(&tx, &preview.track.source, preview.generation)?;
                preview.track.provider_data["catalog_browse_only"] = json!(1);
                crate::library::upsert(&tx, &preview.track, None, None, 0, 0, None, None)?;
            }
        }
        let result = edit(&tx, &a.id, &kind, &id, &q)?;
        if result.is_ok() && !q.preview_only { tx.commit()?; }
        Ok(result)
    }).await??;
    if value["preview_only"] != true {
        s.emit("library", json!({"reason":"catalog_alias"}));
    }
    Ok(Json(value))
}

#[derive(Deserialize)]
pub struct Merge {
    other_ids: Vec<String>,
    expected_revision: Option<u64>,
}

pub async fn merge(
    State(s): State<AppState>,
    a: Auth,
    Path((kind, id)): Path<(String, String)>,
    Json(q): Json<Merge>,
) -> ApiResult<Json<Value>> {
    a.require("library")?;
    validate(&kind, &id)?;
    let others = q.other_ids.into_iter().collect::<std::collections::BTreeSet<_>>();
    if others.is_empty() || others.len() >= 32 || others.contains(&id) {
        return Err(ApiError::bad("请选择 2–32 个不同的资料条目"));
    }
    for other in &others { validate(&kind, other)?; }
    let value = s.db.run(move |c| {
        let tx = c.transaction()?;
        let revision = tx.query_row(
            "SELECT COALESCE(MAX(id),0) FROM catalog_alias_audit WHERE kind=?1",
            [&kind], |row| row.get::<_, i64>(0).map(|revision| revision as u64),
        )?;
        if q.expected_revision.is_some_and(|expected| expected != revision) {
            return Ok(Err(ApiError(StatusCode::CONFLICT,"catalog_alias_conflict".into(),"资料关联已变化，请重新预览".into())));
        }
        let mut next = revision;
        for other_id in others {
            let value = match edit(&tx, &a.id, &kind, &id, &Edit {
                other_id, linked: true, expected_revision: next, preview_only: false,
            })? {
                Ok(value) => value,
                Err(error) => return Ok(Err(error)),
            };
            next = value["revision"].as_u64().unwrap_or(next);
        }
        let members = component(&tx, &kind, &id)?.iter()
            .filter_map(|id| card(&tx, &kind, id).transpose())
            .collect::<anyhow::Result<Vec<_>>>()?;
        if q.expected_revision.is_some() { tx.commit()?; }
        Ok(Ok(json!({"revision":revision,"items":members,"preview_only":q.expected_revision.is_none()})))
    }).await??;
    if value["preview_only"] != true { s.emit("library", json!({"reason":"catalog_alias"})); }
    Ok(Json(value))
}

pub(crate) fn grouping(kind: &str) -> String {
    format!(
        "WITH RECURSIVE alias_walk(node,member) AS (
            SELECT left_id,left_id FROM catalog_aliases WHERE kind='{kind}'
            UNION SELECT right_id,right_id FROM catalog_aliases WHERE kind='{kind}'
            UNION SELECT w.node,CASE WHEN a.left_id=w.member THEN a.right_id ELSE a.left_id END
            FROM alias_walk w JOIN catalog_aliases a ON a.kind='{kind}' AND (a.left_id=w.member OR a.right_id=w.member)
        ), alias_groups AS (SELECT node,MIN(member) AS group_id FROM alias_walk GROUP BY node)"
    )
}


pub(crate) fn edit(tx:&rusqlite::Transaction<'_>,user:&str,kind:&str,id:&str,q:&Edit)
    -> anyhow::Result<ApiResult<Value>>
{
 let revision=tx.query_row("SELECT COALESCE(MAX(id),0) FROM catalog_alias_audit WHERE kind=?1",[kind],|r|r.get::<_,i64>(0).map(|v|v as u64))?;
 if revision!=q.expected_revision{return Ok(Err(ApiError(StatusCode::CONFLICT,"catalog_alias_conflict".into(),"资料关联已变化，请重新读取".into())));}
 let (Some(left),Some(right))=(card(tx,kind,id)?,card(tx,kind,&q.other_id)?)else{return Ok(Err(ApiError::missing()));};
 let before_left=component(tx,kind,id)?;let before_right=component(tx,kind,&q.other_id)?;
 let mut affected=before_left.clone();affected.extend(before_right.clone());affected.sort();affected.dedup();
 if q.linked { for node in &affected { if component(tx,kind,node)?.len()==1 {tx.execute("INSERT INTO catalog_alias_profile_baselines(kind,entity_id,data) VALUES(?1,?2,COALESCE((SELECT automatic FROM catalog_profiles WHERE kind=?1 AND entity_id=?2),'{}')) ON CONFLICT(kind,entity_id) DO UPDATE SET data=excluded.data",params![kind,node])?;} } }
 let (lo,hi)=if id<q.other_id.as_str(){(id,q.other_id.as_str())}else{(q.other_id.as_str(),id)};
 if q.linked{tx.execute("INSERT OR IGNORE INTO catalog_aliases(kind,left_id,right_id,user_id,created_at)VALUES(?1,?2,?3,?4,unixepoch())",params![kind,lo,hi,user])?;}else{tx.execute("DELETE FROM catalog_aliases WHERE kind=?1 AND left_id=?2 AND right_id=?3",params![kind,lo,hi])?;}
 let members=match component(tx,kind,id){Ok(v)=>v,Err(_)=>return Ok(Err(ApiError::bad("实体关联不能超过32个，请先整理已有关系")))};
 if q.preview_only{return Ok(Ok(json!({"left":left,"right":right,"members":members,"preview_only":true,"files_unchanged":true,"revision":revision})));}
 if !q.linked {for node in &affected {tx.execute("UPDATE catalog_profiles SET automatic=COALESCE((SELECT data FROM catalog_alias_profile_baselines b WHERE b.kind=catalog_profiles.kind AND b.entity_id=catalog_profiles.entity_id),automatic),updated_at=unixepoch() WHERE kind=?1 AND entity_id=?2",params![kind,node])?;
 // The source binding must move with restored metadata, including an absent image.
 let image=tx.query_row("SELECT CASE WHEN json_type(manual,'$.image_url') IS NOT NULL THEN json_extract(manual,'$.image_url') ELSE json_extract(automatic,'$.image_url') END FROM catalog_profiles WHERE kind=?1 AND entity_id=?2",params![kind,node],|r|r.get::<_,Option<String>>(0)).optional()?.flatten();
 tx.execute("DELETE FROM artwork_entities WHERE kind=?1 AND entity_id=?2",params![kind,node])?;
 if let Some(url)=image {crate::artwork_recovery::bind(tx,kind,node,&url)?;}
 }}
 tx.execute("INSERT INTO catalog_alias_audit(kind,left_id,right_id,linked,user_id,created_at)VALUES(?1,?2,?3,?4,?5,unixepoch())",params![kind,lo,hi,q.linked,user])?;let revision=tx.last_insert_rowid();Ok(Ok(json!({"revision":revision,"files_unchanged":true,"automatic_merge":false})))

}
