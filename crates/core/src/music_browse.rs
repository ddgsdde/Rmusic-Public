//! Read-only credits and work navigation backed by indexed assertions.
use crate::{auth::Auth, error::{ApiError, ApiResult}, library::{self, Page}, models::Track, state::AppState};
use axum::{extract::{Path, Query, State}, Json};
use rusqlite::{params_from_iter, types::Value as Sql, OptionalExtension};
use serde_json::{json, Value};

fn scope(page: &Page, user: &str) -> ApiResult<(&'static str, String, Vec<Sql>)> {
    let (mut where_clause, mut args, searching) = library::track_filter(page)?;
    crate::library_query::predicates(&page.filters, user, &mut where_clause, &mut args)?;
    let from = if searching {"track_search CROSS JOIN tracks t ON t.rowid=track_search.rowid"} else {"tracks t"};
    Ok((from, crate::accounts::scope::stats_sql(&where_clause), args))
}

pub(crate) async fn credits(State(s): State<AppState>, a: Auth, Query(page): Query<Page>) -> ApiResult<Json<Value>> {
    a.require("read")?;
    let (from, condition, mut args) = scope(&page, &a.id)?;
    let mut selection=String::from("1");
    if let Some(role) = page.credit_role {
        if !crate::library_focus::ROLES.contains(&role.as_str()) {return Err(ApiError::bad("演职员角色无效"));}
        selection.push_str(" AND role=?");
        args.push(role.into());
    }
    if let Some(id) = page.credit_id.filter(|value| !value.is_empty()) {
        selection.push_str(" AND entity_id=?");
        args.push(id.into());
    }
    let query = format!("WITH scoped AS MATERIALIZED (SELECT t.id,t.source FROM {from} WHERE {condition}),
        entries AS (
            SELECT e.id entity_id,e.title,e.namespace,ar.role,scoped.id track_id
            FROM scoped JOIN music_assertions ar ON ar.track_id=scoped.id JOIN music_entities e ON e.id=ar.entity_id
            WHERE e.kind='artist' AND (ar.basis<>'unresolved_credit' OR ar.role<>'performer')
            UNION ALL SELECT ar.artist_id,ar.name,scoped.source,'performer',scoped.id
            FROM scoped JOIN track_artists ar ON ar.track_id=scoped.id
        ), credits AS (
            SELECT entity_id,MAX(title) title,MAX(namespace) namespace,role,COUNT(DISTINCT track_id) track_count
            FROM entries WHERE {selection} GROUP BY entity_id,role
        ) SELECT *,COUNT(*) OVER() FROM credits ORDER BY role,title COLLATE NOCASE,entity_id LIMIT ? OFFSET ?");
    args.extend([i64::from(page.limit.unwrap_or(50).clamp(1,200)).into(),
        (page.offset.unwrap_or(0).min(1_000_000) as i64).into()]);
    Ok(Json(s.db.read_catalog(move |c| {
        let mut stmt = c.prepare(&query)?;
        let rows = stmt.query_map(params_from_iter(args), |r| {
            let role: String = r.get(3)?;
            Ok((r.get::<_,i64>(5)?, json!({"id":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?,
                "namespace":r.get::<_,String>(2)?,"role":role,"track_count":r.get::<_,i64>(4)?,
                "group":if matches!(role.as_str(),"performer"|"album_artist"){"performance"}else{"production"}})))
        })?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(json!({"total":rows.first().map_or(0,|row|row.0),
            "items":rows.into_iter().map(|row|row.1).collect::<Vec<_>>()}))
    }).await?))
}

pub(crate) async fn works(State(s): State<AppState>, a: Auth, Query(page): Query<Page>) -> ApiResult<Json<Value>> {
    a.require("read")?;
    let (from, condition, mut args) = scope(&page, &a.id)?;
    let sql = format!("WITH scoped AS MATERIALIZED (SELECT t.id,t.recording_id FROM {from} WHERE {condition}),
        positions AS (
            SELECT e.id work_id,e.title,scoped.id track_id FROM scoped
                JOIN music_assertions a ON a.track_id=scoped.id AND a.role='work'
                JOIN music_entities e ON e.id=a.entity_id AND e.kind='work'
            UNION SELECT w.id,w.title,scoped.id FROM scoped
                JOIN recordings r ON r.id=scoped.recording_id JOIN works w ON w.id=r.work_id
        ), works_found AS (
            SELECT work_id,MAX(title) title,COUNT(DISTINCT track_id) tracks FROM positions GROUP BY work_id
        ) SELECT *,COUNT(*) OVER() FROM works_found ORDER BY title COLLATE NOCASE,work_id LIMIT ? OFFSET ?");
    args.extend([i64::from(page.limit.unwrap_or(50).clamp(1,200)).into(),
        (page.offset.unwrap_or(0).min(1_000_000) as i64).into()]);
    Ok(Json(s.db.read_catalog(move |c| {
        let mut stmt = c.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(args), |r| Ok((r.get::<_,i64>(3)?,
            json!({"id":r.get::<_,String>(0)?,"title":r.get::<_,String>(1)?,"track_count":r.get::<_,i64>(2)?}))))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(json!({"total":rows.first().map_or(0,|row|row.0),
            "items":rows.into_iter().map(|row|row.1).collect::<Vec<_>>()}))
    }).await?))
}

pub(crate) async fn work(State(s): State<AppState>, a: Auth, Path(id): Path<String>, Query(mut page): Query<Page>) -> ApiResult<Json<Value>> {
    a.require("read")?;
    page.work_id=Some(id.clone());
    let (from, condition, mut args) = scope(&page, &a.id)?;
    let limit = page.limit.unwrap_or(50).clamp(1,200);
    let offset = page.offset.unwrap_or(0).min(1_000_000);
    let value = s.db.read_catalog(move |c| {
        let total: i64 = c.query_row(&format!("SELECT COUNT(*) FROM {from} WHERE {condition}"),
            params_from_iter(&args), |r| r.get(0))?;
        if total==0 {return Ok(None);}
        let title = c.query_row("SELECT title FROM music_entities WHERE id=?1 AND kind='work'
            UNION ALL SELECT title FROM works WHERE id=?1 LIMIT 1", [&id], |r|r.get::<_,String>(0)).optional()?;
        let Some(title) = title else {return Ok(None);};
        args.extend([id.clone().into(),i64::from(limit).into(),(offset as i64).into()]);
        let mut stmt = c.prepare(&format!("SELECT t.* FROM {from} WHERE {condition}
            ORDER BY COALESCE((SELECT MIN(w.position) FROM music_assertions w
                WHERE w.track_id=t.id AND w.role='work' AND w.entity_id=?),t.track_number),
                t.disc_number,t.track_number,t.id LIMIT ? OFFSET ?"))?;
        let items = stmt.query_map(params_from_iter(args), Track::from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Some(json!({"work":{"id":id,"title":title,"track_count":total},"items":items,"total":total,"limit":limit,"offset":offset})))
    }).await?.ok_or_else(ApiError::missing)?;
    Ok(Json(value))
}
