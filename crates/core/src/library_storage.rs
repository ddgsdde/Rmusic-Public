use crate::{auth::Auth, error::{ApiError, ApiResult}, state::AppState};
use axum::{Json, extract::State};
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) const DIRECTORY: &str = "(t.source='local' AND t.path IS NOT NULL AND t.cached_from_cache_id_present=0)";
const CACHE: &str = "(CASE WHEN t.source='local' THEN
    EXISTS(SELECT 1 FROM cache_entries e WHERE e.complete=1 AND (e.id=t.cached_from_cache_id OR e.path=t.path))
    ELSE EXISTS(SELECT 1 FROM cache_entries e LEFT JOIN cache_exports x ON x.cache_id=e.id
         WHERE e.track_id=t.id AND e.complete=1 AND NOT EXISTS(SELECT 1 FROM tracks l
            WHERE l.source='local' AND l.available=1 AND l.path IN (e.path,x.path)))
    END)";
pub(crate) fn storage_class() -> String {
    format!("CASE WHEN {DIRECTORY} THEN 'local' WHEN {CACHE} THEN 'cache' WHEN t.source<>'local' THEN 'online' END")
}
pub(crate) const FILE_PATH: &str = "COALESCE(t.path,(SELECT e.path FROM cache_entries e WHERE e.track_id=t.id AND e.complete=1 ORDER BY e.last_access DESC,e.id LIMIT 1))";

pub(crate) fn predicate(storage: &str) -> ApiResult<String> {
    Ok(match storage {
        "" => "1".into(),
        "local" => DIRECTORY.into(),
        "cache" => CACHE.into(),
        "owned" => format!("({DIRECTORY} OR {CACHE})"),
        _ => return Err(ApiError::bad("库类型无效")),
    })
}

pub(crate) fn counts(c: &rusqlite::Connection, scope: &str) -> anyhow::Result<Value> {
    let (directory, cache): (i64, i64) = c.query_row(&format!(
        "SELECT COUNT(*) FILTER(WHERE {DIRECTORY}),COUNT(*) FILTER(WHERE NOT {DIRECTORY} AND {CACHE})
         FROM tracks t WHERE t.available=1 AND {scope}"
    ), [], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(json!({"total":directory+cache,"directory":directory,"cache":cache}))
}

#[derive(Deserialize)]
pub(crate) struct Availability {
    track_ids: Vec<String>,
}

pub(crate) async fn availability(
    State(s): State<AppState>, a: Auth, Json(input): Json<Availability>,
) -> ApiResult<Json<Value>> {
    a.require("read")?;
    if input.track_ids.len() > 200 {
        return Err(ApiError::bad("每批最多查询 200 首歌曲"));
    }
    let scope = crate::accounts::scope::predicate("t");
    let family = a.role != "external";
    let previews = crate::catalog_preview::matching(&s, &input.track_ids).await.into_iter()
        .map(|entry| (entry.track.id.clone(), entry)).collect::<std::collections::HashMap<_, _>>();
    let inputs = json!(input.track_ids.into_iter().map(|id| match previews.get(&id) {
        Some(p) => json!({"id":id,"source":p.track.source,"generation":p.generation,
            "recording":p.track.recording_id,"isrc":crate::music_identity::isrc(&p.track.provider_data)}),
        None => json!({"id":id}),
    }).collect::<Vec<_>>()).to_string();
    let items = s.db.read(move |c| {
        let directory = DIRECTORY.replace("t.", "l.");
        let sql = format!(
            "WITH requested AS (
                SELECT value->>'id' AS id,value AS data FROM json_each(?1)
             )
             SELECT q.id, CASE WHEN {DIRECTORY} OR ({family} AND EXISTS(
                SELECT 1 FROM tracks l WHERE l.available=1 AND {directory}
                AND l.recording_id=COALESCE(NULLIF(t.recording_id,''),NULLIF(q.data->>'recording',''))
                UNION ALL
                SELECT 1 FROM music_entities m JOIN music_assertions a ON a.entity_id=m.id
                    JOIN tracks l ON l.id=a.track_id WHERE l.available=1 AND {directory}
                    AND m.kind='recording' AND m.namespace='isrc'
                    AND (m.external_id=COALESCE(q.data->>'isrc',t.provider_data->>'$.identifiers.isrc',t.provider_data->>'isrc')
                         OR a.entity_id IN (SELECT own.entity_id FROM music_assertions own WHERE own.track_id=t.id))
                )) THEN 'local'
                WHEN EXISTS(SELECT 1 FROM cache_entries e WHERE e.complete=1
                    AND (e.track_id=t.id OR e.id=t.cached_from_cache_id OR e.path=t.path)) THEN 'cache'
                ELSE 'online' END
             FROM requested q LEFT JOIN tracks t ON t.id=q.id AND t.available=1 AND {scope}
             LEFT JOIN provider_generations g ON g.provider=q.data->>'source'
             LEFT JOIN plugins p ON p.id=q.data->>'source'
             WHERE t.id IS NOT NULL OR (q.data->>'generation'=COALESCE(g.revision,0) AND COALESCE(p.enabled,1)=1)",
            family=i32::from(family)
        );
        Ok(c.prepare(&sql)?.query_map([inputs], |row| {
            Ok((row.get::<_, String>(0)?, json!(row.get::<_, String>(1)?)))
        })?.collect::<rusqlite::Result<serde_json::Map<_, _>>>()?)
    }).await?;
    Ok(Json(json!({"items":items})))
}
