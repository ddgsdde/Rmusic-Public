//! Count and apply the same dimensions for browsing and saved smart rules.
use crate::{auth::Auth, error::{ApiError, ApiResult}, library::{self, Page}, state::AppState};
use axum::{extract::{Query, State}, Json};
use rusqlite::{params_from_iter, types::Value as Sql};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(crate) type Selection = BTreeMap<String, String>;

const DIMENSIONS: &[&str] = &[
    "format", "sample_rate", "bit_depth", "year", "decade", "platform", "storage", "genre", "role",
];
const YEAR: &str = "CASE WHEN length(t.release_date)=4 AND t.release_date GLOB '[0-9][0-9][0-9][0-9]'
    AND t.release_date<>'0000' THEN t.release_date ELSE strftime('%Y',t.release_date) END";
pub(crate) const ROLES: &[&str] = &[
    "performer", "album_artist", "composer", "conductor", "lyricist", "producer", "engineer",
];

fn expression(dimension: &str) -> Option<String> {
    Some(match dimension {
        "format" => "lower(t.format)".into(),
        "sample_rate" => "CASE WHEN t.sample_rate<1 THEN 'unknown' WHEN t.sample_rate<=48000 THEN 'standard'
            WHEN t.sample_rate<=96000 THEN 'double' WHEN t.sample_rate<=192000 THEN 'quad'
            WHEN t.sample_rate<=768000 THEN 'ultra' ELSE 'dsd' END".into(),
        "bit_depth" => "CASE WHEN t.bit_depth<1 THEN 'unknown' WHEN t.bit_depth IN (1,16,24,32)
            THEN CAST(t.bit_depth AS TEXT) ELSE 'other' END".into(),
        "year" => YEAR.into(),
        "decade" => format!("substr(({YEAR}),1,3)||'0'"),
        "platform" => "COALESCE(t.cached_from_source,t.source)".into(),
        "storage" => crate::library_storage::storage_class(),
        "genre" => "lower(trim(COALESCE(t.provider_data->>'genre',t.provider_data->>'$.provider_metadata.background.genre')))".into(),
        _ => return None,
    })
}

pub(crate) fn validate(selection: &Selection) -> ApiResult<()> {
    if selection.iter().any(|(key, value)| !DIMENSIONS.contains(&key.as_str())
        || value.trim().is_empty() || value.len()>500 || value.chars().any(char::is_control)
        || key=="role" && !ROLES.contains(&value.as_str())) {
        return Err(ApiError::bad("Focus 筛选条件无效"));
    }
    Ok(())
}

pub(crate) fn apply(selection: &Selection, condition: &mut String, args: &mut Vec<Sql>) -> ApiResult<()> {
    validate(selection)?;
    for (dimension, value) in selection {
        if dimension == "role" {
            if value == "performer" {
                condition.push_str(" AND (EXISTS(SELECT 1 FROM track_artists ar WHERE ar.track_id=t.id)
                    OR EXISTS(SELECT 1 FROM music_assertions a WHERE a.track_id=t.id AND a.role=?))");
            } else {
                condition.push_str(" AND EXISTS(SELECT 1 FROM music_assertions a WHERE a.track_id=t.id AND a.role=?)");
            }
        } else if let Some(expression) = expression(dimension) {
            condition.push_str(&format!(" AND ({expression})=?"));
        }
        args.push(value.clone().into());
    }
    Ok(())
}

pub(crate) async fn facets(State(s): State<AppState>, a: Auth, Query(page): Query<Page>) -> ApiResult<Json<Value>> {
    a.require("read")?;
    let (mut condition, mut args, searching) = library::track_filter(&page)?;
    crate::library_query::predicates(&page.filters, &a.id, &mut condition, &mut args)?;
    let condition = crate::accounts::scope::stats_sql(&condition);
    let from = if searching {"track_search CROSS JOIN tracks t ON t.rowid=track_search.rowid"} else {"tracks t"};
    let scalars: Vec<_> = DIMENSIONS.iter().filter_map(|key| expression(key).map(|sql| (*key, sql))).collect();
    let columns = scalars.iter().map(|(key, sql)| format!("({sql}) AS {key}")).collect::<Vec<_>>().join(",");
    let unions = scalars.iter().map(|(key, _)| format!(
        "SELECT '{key}' dimension,{key} AS value,COUNT(*) AS count FROM scoped
         WHERE {key} IS NOT NULL AND {key}<>'' GROUP BY {key}",
    )).collect::<Vec<_>>().join(" UNION ALL ");
    let role_values = ROLES.iter().map(|role|format!("'{role}'")).collect::<Vec<_>>().join(",");
    let sql = format!("WITH scoped AS MATERIALIZED (SELECT t.id,{columns} FROM {from} WHERE {condition}),
        roles AS (
            SELECT scoped.id,a.role FROM scoped JOIN music_assertions a ON a.track_id=scoped.id
             WHERE a.role IN ({role_values})
            UNION SELECT scoped.id,'performer' FROM scoped JOIN track_artists ar ON ar.track_id=scoped.id
        ), buckets AS (
            {unions} UNION ALL SELECT 'role',role,COUNT(*) FROM roles GROUP BY role
        ), ranked AS (
            SELECT *,ROW_NUMBER() OVER(PARTITION BY dimension ORDER BY count DESC,value) AS n FROM buckets
        )
        SELECT dimension,value,count FROM ranked WHERE n<=200
        UNION ALL SELECT '', '', COUNT(*) FROM scoped ORDER BY dimension,count DESC,value");
    Ok(Json(s.db.read_catalog(move |c| {
        let mut facets = DIMENSIONS.iter().map(|name|(*name, Vec::<Value>::new())).collect::<BTreeMap<_,_>>();
        let mut total = 0;
        let mut statement = c.prepare(&sql)?;
        let mut rows = statement.query(params_from_iter(args))?;
        while let Some(row) = rows.next()? {
            let dimension: String = row.get(0)?;
            let value: String = row.get(1)?;
            let count: i64 = row.get(2)?;
            if let Some(bucket) = facets.get_mut(dimension.as_str()) {
                bucket.push(json!({"value":value,"count":count}));
            } else {
                total = count;
            }
        }
        Ok(json!({"total":total,"facets":facets}))
    }).await?))
}
