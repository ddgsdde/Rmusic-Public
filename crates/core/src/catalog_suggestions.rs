//! Evidence-backed deduplication and reviewable catalog aliases.
use crate::{auth::Auth, catalog_aliases, error::{ApiError, ApiResult}, state::AppState};
use axum::{extract::{Path, Query, State}, http::StatusCode, Json};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const JOB: &str = "catalog_merge_scan";
const BATCH: i64 = 128;

pub(crate) async fn schedule_due(s: &AppState) -> anyhow::Result<()> {
    let due = s.db.read(|c| Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM music_entities WHERE namespace IN ('isrc','barcode','musicbrainz-release-group'))
          AND NOT EXISTS(SELECT 1 FROM jobs WHERE kind=?1 AND (
              status IN ('pending','running','waiting','interrupted','paused') OR updated_at>unixepoch()-43200))",
        [JOB], |r| r.get::<_,bool>(0),
    )?)).await?;
    if due { crate::background::enqueue(s,JOB,"library",json!({}),-40).await?; }
    Ok(())
}

pub(crate) async fn refresh(State(s): State<AppState>, a: Auth) -> ApiResult<Json<Value>> {
    a.require("library")?;
    let id = crate::background::enqueue(&s,JOB,"library",json!({}),-40).await?;
    crate::background::spawn(s.clone());
    Ok(Json(json!({"id":id,"status":"pending"})))
}

fn proof(c: &Connection, kind: &str, left: &str, right: &str) -> anyhow::Result<Option<Value>> {
    if kind=="album" {
        let identifier = c.query_row(
            "SELECT e.namespace,e.external_id
             FROM tracks x JOIN music_assertions a ON a.track_id=x.id AND a.role='release'
             JOIN music_entities e ON e.id=a.entity_id
             JOIN music_assertions b ON b.entity_id=e.id AND b.role='release'
             JOIN tracks y ON y.id=b.track_id
             WHERE x.release_key=?1 AND y.release_key=?2 AND x.available=1 AND y.available=1
               AND COALESCE(x.cached_from_source,x.source)<>COALESCE(y.cached_from_source,y.source)
               AND e.namespace IN ('barcode','musicbrainz-release-group')
             ORDER BY e.namespace,e.external_id LIMIT 1", params![left,right],
            |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)),
        ).optional()?;
        if let Some((namespace, identifier))=identifier {
            return Ok(Some(json!({"basis":namespace,"identifier":identifier})));
        }
    }
    let Some(card) = catalog_aliases::card(c,kind,left)? else {return Ok(None);};
    let Some((_, shared)) = catalog_aliases::evidence(c,kind,left,card["name"].as_str().unwrap_or(""))?
        .into_iter().find(|(id,_)|id==right) else {return Ok(None);};
    if kind=="artist" {
        return Ok((shared>=2).then(||json!({"basis":"single_performer_isrc","matching_recordings":shared})));
    }
    let count = |key| c.query_row("SELECT COUNT(DISTINCT recording_id) FROM tracks WHERE release_key=?1 AND available=1",
        [key], |r| r.get::<_,i64>(0));
    let (a,b)=(count(left)?,count(right)?);
    let n=shared as i64;
    Ok((n>=3 && n*10>=a*7 && n*10>=b*7).then(||
        json!({"basis":"release_structure_isrc","matching_recordings":shared,"left_tracks":a,"right_tracks":b})))
}

pub(crate) async fn run(s: &AppState, job: &str) -> anyhow::Result<bool> {
    let automatic = s.setting("catalog_scrape_enabled", json!(false)).await == true;
    let key=job.to_owned();
    let (after, last, len, pending)=s.db.read_catalog(move |c| {
        let after: i64 = c.query_row("SELECT COALESCE(json_extract(payload,'$.after'),0) FROM jobs WHERE id=?1",
            [key],|r|r.get(0))?;
        let (last,len):(i64,i64)=c.query_row(
            "SELECT COALESCE(MAX(rowid),?1),COUNT(*) FROM (SELECT rowid FROM tracks WHERE rowid>?1 ORDER BY rowid LIMIT ?2)",
            params![after,BATCH], |r|Ok((r.get(0)?,r.get(1)?)),
        )?;
        let mut pairs=BTreeSet::new();
        let sql="WITH shared AS MATERIALIZED (
            SELECT e.namespace,x.id x_id,y.id y_id,x.release_key lx,y.release_key ly
            FROM tracks x
            JOIN music_assertions a ON a.track_id=x.id
            JOIN music_entities e ON e.id=a.entity_id
            JOIN music_assertions b ON b.entity_id=e.id AND b.role=a.role
            JOIN tracks y ON y.id=b.track_id
            WHERE x.rowid>?1 AND x.rowid<=?2 AND x.available=1 AND y.available=1
              AND COALESCE(x.cached_from_source,x.source)<>COALESCE(y.cached_from_source,y.source)
              AND ((a.role='release' AND e.namespace IN ('barcode','musicbrainz-release-group'))
                OR (a.role='recording' AND e.namespace='isrc' AND x.duration>0 AND y.duration>0 AND ABS(x.duration-y.duration)<=2))
        )
        SELECT 'album', MIN(lx,ly), MAX(lx,ly) FROM shared WHERE lx<>'' AND ly<>'' AND lx<>ly
        UNION SELECT 'artist',MIN(a.artist_id,b.artist_id),MAX(a.artist_id,b.artist_id) FROM shared s
            JOIN track_artists a ON a.track_id=s.x_id JOIN track_artists b ON b.track_id=s.y_id
            WHERE s.namespace='isrc' AND a.artist_id<>b.artist_id";
        for pair in c.prepare(sql)?.query_map(params![after,last],|r|Ok((
            r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,
        )))? { pairs.insert(pair?); }
        let mut pending=Vec::new();
        for (kind,left,right) in pairs {
            let already_reviewed:bool=c.query_row(
                "SELECT EXISTS(SELECT 1 FROM catalog_merge_suggestions
                 WHERE kind=?1 AND left_id=?2 AND right_id=?3 AND (status<>'pending' OR revision>0 OR NOT ?4))",
                params![kind,left,right,automatic],|r|r.get(0),
            )?;
            if already_reviewed || catalog_aliases::component(c,&kind,&left)?.contains(&right) {continue;}
            if let Some(evidence)=proof(c,&kind,&left,&right)? {pending.push((kind,left,right,evidence));}
        }
        Ok((after,last,len,pending))
    }).await?;
    let key=job.to_owned();
    let (added, merged)=s.db.run(move |c| {
        let tx=c.transaction()?;
        let claimed=tx.execute("UPDATE jobs SET processed=processed+?2,payload=json_set(payload,'$.after',?3),phase='比较跨源录音证据',updated_at=unixepoch()
            WHERE id=?1 AND status='running' AND COALESCE(json_extract(payload,'$.after'),0)=?4",params![key,len,last,after])?;
        let mut added=0;
        let mut merged=0;
        if claimed>0 {
            for (kind,left,right,evidence) in pending {
                added+=tx.execute("INSERT OR IGNORE INTO catalog_merge_suggestions(id,kind,left_id,right_id,evidence,created_at)
                    VALUES(?1,?2,?3,?4,?5,unixepoch())",params![uuid::Uuid::new_v4().to_string(),kind,left,right,evidence.to_string()])?;
                if automatic && matches!(evidence["basis"].as_str(), Some("barcode" | "single_performer_isrc")) {
                    merged += usize::from(apply_verified(&tx,&kind,&left,&right,&evidence)?);
                }
            }
        }
        tx.commit()?;
        Ok((added,merged))
    }).await?;
    if added>0 || merged>0 { s.emit("catalog_merge_suggestions",json!({})); }
    if merged>0 { s.emit("library",json!({"reason":"catalog_alias"})); }
    Ok(len<BATCH)
}

fn apply_verified(tx:&rusqlite::Transaction<'_>, kind:&str, left:&str, right:&str, evidence:&Value) -> anyhow::Result<bool> {
    let id = tx.query_row("SELECT id FROM catalog_merge_suggestions s
        WHERE kind=?1 AND left_id=?2 AND right_id=?3 AND status='pending' AND revision=0
          AND NOT EXISTS(SELECT 1 FROM catalog_alias_audit a
                          WHERE a.kind=s.kind AND a.left_id=s.left_id AND a.right_id=s.right_id)",
        params![kind,left,right], |r|r.get::<_,String>(0)).optional()?;
    let Some(id)=id else {return Ok(false);};
    let left_members=catalog_aliases::component(tx,kind,left)?;
    if left_members.iter().any(|id| id==right)
        || left_members.len()+catalog_aliases::component(tx,kind,right)?.len()>32
        || proof(tx,kind,left,right)?.as_ref()!=Some(evidence) {
        return Ok(false);
    }
    let expected_revision=tx.query_row("SELECT COALESCE(MAX(id),0) FROM catalog_alias_audit WHERE kind=?1",
        [kind],|r|r.get::<_,i64>(0))? as u64;
    let actor="system-catalog";
    let edit=catalog_aliases::Edit{other_id:right.into(),linked:true,expected_revision,preview_only:false};
    let value=catalog_aliases::edit(tx,actor,kind,left,&edit)?.map_err(|error|anyhow::anyhow!(error.2))?;
    tx.execute("UPDATE catalog_merge_suggestions SET status='confirmed',revision=1,alias_revision=?2 WHERE id=?1",
        params![id,value["revision"].as_i64()])?;
    tx.execute("INSERT INTO catalog_merge_actions(suggestion_id,action,user_id,created_at)
                VALUES(?1,'auto_confirm',?2,unixepoch())",params![id,actor])?;
    Ok(true)
}

#[derive(Deserialize,Default)]
pub(crate) struct List { status:Option<String>, offset:Option<u32> }

fn row(c:&Connection,id:&str)->anyhow::Result<Option<Value>> {
    let saved=c.query_row(
        "SELECT kind,left_id,right_id,evidence,status,created_at,revision,alias_revision FROM catalog_merge_suggestions WHERE id=?1",
        [id], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,
            r.get::<_,String>(4)?,r.get::<_,i64>(5)?,r.get::<_,i64>(6)?,r.get::<_,Option<i64>>(7)?)),
    ).optional()?;
    let Some((kind,left,right,evidence,status,created_at,revision,alias_revision))=saved else {return Ok(None);};
    let (Some(left_card),Some(right_card))=(catalog_aliases::card(c,&kind,&left)?,catalog_aliases::card(c,&kind,&right)?) else {return Ok(None);};
    Ok(Some(json!({"id":id,"kind":kind,"left":left_card,"right":right_card,"evidence":serde_json::from_str::<Value>(&evidence)?,
        "status":status,"created_at":created_at,"revision":revision,"alias_revision":alias_revision})))
}

pub(crate) async fn list(State(s): State<AppState>, a: Auth, Query(query): Query<List>) -> ApiResult<Json<Value>> {
    a.require("library")?;
    let status=query.status.unwrap_or_else(||"pending".into());
    if !matches!(status.as_str(),"pending"|"confirmed"|"ignored") {return Err(ApiError::bad("合并建议状态无效"));}
    let offset=query.offset.unwrap_or(0).min(1_000_000);
    Ok(Json(s.db.read(move |c| {
        let total:i64=c.query_row("SELECT COUNT(*) FROM catalog_merge_suggestions WHERE status=?1",[&status],|r|r.get(0))?;
        let ids=c.prepare("SELECT id FROM catalog_merge_suggestions WHERE status=?1 ORDER BY created_at DESC,id LIMIT 30 OFFSET ?2")?
            .query_map(params![status,offset],|r|r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        let items=ids.iter().filter_map(|id|row(c,id).transpose()).collect::<anyhow::Result<Vec<_>>>()?;
        Ok(json!({"items":items,"total":total,"offset":offset,"limit":30}))
    }).await?))
}

pub(crate) async fn detail(State(s): State<AppState>, a: Auth, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    a.require("library")?;
    let result = s.db.read(move |c| {
        let Some(suggestion)=row(c,&id)? else { return Ok(None); };
        let mut stmt=c.prepare("SELECT action,user_id,created_at FROM catalog_merge_actions WHERE suggestion_id=?1 ORDER BY id")?;
        let history=stmt.query_map([id],|r|Ok(json!({
            "action":r.get::<_,String>(0)?,"user_id":r.get::<_,String>(1)?,"created_at":r.get::<_,i64>(2)?
        })))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Some(json!({"suggestion":suggestion,"history":history})))
    }).await?;
    result.map(Json).ok_or_else(ApiError::missing)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Decision { action:String, revision:i64 }

fn conflict() -> ApiError {
    ApiError(StatusCode::CONFLICT,"merge_suggestion_changed".into(),"合并建议或关联已变化，请重新读取".into())
}

pub(crate) async fn decide(State(s): State<AppState>, a:Auth, Path(id):Path<String>, Json(request):Json<Decision>) -> ApiResult<Json<Value>> {
    a.require("library")?;
    if !matches!(request.action.as_str(),"preview"|"confirm"|"ignore"|"undo") {return Err(ApiError::bad("合并建议操作无效"));}
    let changes_library = matches!(request.action.as_str(),"confirm"|"undo");
    let value=s.db.run(move |c| {
        let tx=c.transaction()?;
        let Some(current)=row(&tx,&id)? else {return Ok(Err(ApiError::missing()));};
        if current["revision"]!=request.revision {return Ok(Err(conflict()));}
        let kind=current["kind"].as_str().unwrap_or_default();
        let left=current["left"]["id"].as_str().unwrap_or_default();
        let right=current["right"]["id"].as_str().unwrap_or_default();
        let status=current["status"].as_str().unwrap_or_default();
        let action=request.action.as_str();
        if (action=="undo" && status=="pending") || (action!="undo" && status!="pending") {
            return Ok(Err(conflict()));
        }
        let mut alias_revision=None;
        if matches!(action,"confirm"|"preview") || action=="undo" && status=="confirmed" {
            let linked=action!="undo";
            if linked {
                if catalog_aliases::component(&tx,kind,left)?.iter().any(|id|id==right) || proof(&tx,kind,left,right)?.is_none() {
                    return Ok(Err(conflict()));
                }
            } else {
                let last:Option<i64>=tx.query_row("SELECT MAX(id) FROM catalog_alias_audit WHERE kind=?1 AND left_id=?2 AND right_id=?3",
                    params![kind,left,right],|r|r.get(0))?;
                if current["alias_revision"].as_i64()!=last || last.is_none() {return Ok(Err(conflict()));}
            }
            let revision=tx.query_row("SELECT COALESCE(MAX(id),0) FROM catalog_alias_audit WHERE kind=?1",[kind],|r|r.get::<_,i64>(0))? as u64;
            let edit=catalog_aliases::Edit{other_id:right.into(),linked,expected_revision:revision,preview_only:action=="preview"};
            match catalog_aliases::edit(&tx,&a.id,kind,left,&edit)? {
                Ok(value) if action=="preview" => return Ok(Ok(json!({"suggestion":current,"preview":value}))),
                Ok(value) if linked => alias_revision=value["revision"].as_i64(),
                Ok(_) => {},
                Err(error) => return Ok(Err(error)),
            }
        }
        let status=match action {"ignore"=>"ignored","confirm"=>"confirmed",_=>"pending"};
        tx.execute("UPDATE catalog_merge_suggestions SET status=?2,revision=revision+1,alias_revision=?3 WHERE id=?1",
            params![id,status,alias_revision])?;
        tx.execute("INSERT INTO catalog_merge_actions(suggestion_id,action,user_id,created_at) VALUES(?1,?2,?3,unixepoch())",
            params![id,action,a.id])?;
        let value=row(&tx,&id)?.unwrap_or(Value::Null);
        tx.commit()?;
        Ok(Ok(value))
    }).await??;
    if changes_library { s.emit("library",json!({"reason":"catalog_alias"})); }
    Ok(Json(value))
}
