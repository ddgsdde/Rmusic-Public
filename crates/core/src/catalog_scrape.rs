//! Opt-in, resumable metadata scraping; never downloads audio or guesses entity identities.
use crate::{auth::Auth, error::ApiResult, state::AppState};
use axum::{Json, extract::State};
use futures_util::{stream, StreamExt};
use rusqlite::params;
use serde_json::{Value, json};
// Read track metadata once in table order. Iterating credits by artist would
// look up the larger track rows individually and read the same metadata again for albums.
const DUE: &str = "
WITH eligible AS MATERIALIZED (
    SELECT t.id,
           ({owned}) AS owned,
           CASE WHEN trim(t.album) <> '' THEN
               CASE WHEN NULLIF(json_extract(t.provider_data,'$.release_id'),'') IS NOT NULL
                    THEN 'release:' ||
                         CASE WHEN t.source='local'
                              THEN COALESCE(json_extract(t.provider_data,'$.cached_from.source'),t.source)
                              ELSE t.source END || ':' ||
                         NULLIF(json_extract(t.provider_data,'$.release_id'),'')
                    ELSE t.album_id END
           END AS album_id
    FROM tracks AS t
    WHERE t.available=1 AND t.catalog_browse_only=0
),
entities(kind,id) AS (
    SELECT 'artist', credit.artist_id
    FROM eligible AS t CROSS JOIN track_artists AS credit ON credit.track_id=t.id
    GROUP BY credit.artist_id
    UNION ALL
    SELECT 'album', t.album_id FROM eligible AS t
    WHERE t.owned AND t.album_id IS NOT NULL
    GROUP BY t.album_id
)
SELECT e.kind,e.id
FROM entities AS e LEFT JOIN catalog_scrape_state AS s ON s.kind=e.kind AND s.entity_id=e.id
WHERE COALESCE(s.checked_at,0)<unixepoch()-86400 AND COALESCE(s.retry_at,0)<=unixepoch()
  AND (?2=0 OR e.kind='artist' AND (
       s.checked_at>0
       OR EXISTS(SELECT 1 FROM artist_metadata m WHERE m.artist_id=e.id)
       OR EXISTS(SELECT 1 FROM catalog_profiles p WHERE p.kind='artist' AND p.entity_id=e.id)))
ORDER BY COALESCE(s.checked_at,0),e.kind DESC,e.id
LIMIT ?1";

pub(crate) async fn due(s: &AppState, limit: usize) -> anyhow::Result<Vec<(String, String)>> {
    candidates(s, limit, false).await
}

async fn candidates(s: &AppState, limit: usize, refresh_artists: bool) -> anyhow::Result<Vec<(String, String)>> {
    let sql=DUE.replace("{owned}",&crate::library_storage::predicate("owned").map_err(|error|anyhow::anyhow!(error.2))?);
    s.db.read_catalog(move |c| {
        let mut statement = c.prepare(&sql)?;
        let entities = statement.query_map(params![limit as i64, refresh_artists], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(entities.collect::<rusqlite::Result<_>>()?)
    }).await
}
pub async fn schedule(s: &AppState) -> anyhow::Result<()> {
    if s.setting("catalog_scrape_enabled", json!(false)).await != true {
        return Ok(());
    }
    if !due(s, 1).await?.is_empty() {
        crate::background::enqueue(s, "catalog_scrape", "all", json!({}), -20).await?;
    }
    Ok(())
}
pub async fn refresh_artists(State(s): State<AppState>, a: Auth) -> ApiResult<Json<Value>> {
    a.require("admin")?;
    let id = crate::background::enqueue(&s, "catalog_scrape", "refresh_artists",
        json!({"manual":true,"refresh_artists":true}), -20).await?;
    Ok(Json(json!({"job_id":id})))
}

pub async fn run(s: &AppState, job: &str, manual: bool, refresh_artists: bool) -> anyhow::Result<bool> {
    if !manual && s.setting("catalog_scrape_enabled", json!(false)).await != true {
        return Ok(true);
    }
    let n = s
        .setting("catalog_scrape_concurrency", json!(1))
        .await
        .as_u64()
        .unwrap_or(1)
        .clamp(1, 4) as usize;
    let items = candidates(s, n, refresh_artists).await?;
    if items.is_empty() {
        return Ok(true);
    }
    let mut work=stream::iter(items.into_iter().map(|(kind,id)|async move {
  let auth=Auth{id:"system-catalog".into(),username:"后台资料刮削".into(),totp_enabled:false,interactive:false,role:"admin".into(),scopes:vec!["read".into()],session_hash:String::new()};
  let result = if kind=="artist" {
   crate::artist_profiles::get(State(s.clone()),auth,axum::extract::Path(id.clone()),axum::extract::Query(crate::artist_profiles::Options::maintenance())).await
  } else {
   let q=crate::catalog_detail::Options{artist_view:false,owned_only:false,page:Some(1),local_page:Some(1),provider:None,sort:None,platform_sort:None,remote:Some(true),refresh:false,client_metadata:false};
   crate::catalog_detail::detail(State(s.clone()),auth,axum::extract::Path((kind.clone(),id.clone())),axum::extract::Query(q)).await
  };
  let error=match result{Ok(value)=>{
   let mut artwork_failed = false;
   if kind != "artist" || s.setting(crate::artist_profiles::ACQUISITION[0],json!(true)).await == true {
    if let Some(image)=value.0["profile"]["image_url"].as_str().and_then(|v|v.strip_prefix("/api/v1/artwork/")){
     let mut refresh = false;
     if kind=="artist" && value.0["provenance"]["image_url"]!="manual" {
      let key = image.to_owned();
      refresh = s.db.read(move |c| Ok(c.query_row(
       "SELECT EXISTS(SELECT 1 FROM artwork_sources WHERE id=?1 AND fetched_at<unixepoch()-86400)",[key],|row|row.get(0),
      )?)).await?;
     }
     match crate::artwork_recovery::source(s,image,refresh).await {
      Ok(file) if kind=="artist" && value.0["cached_image_url"].as_str()!=Some(&format!("/api/v1/covers/{}",file.id)) => {
       s.emit("library",json!({"reason":"artist_artwork","artist_id":id}));
      }
      Ok(_) => {}
      Err(_) => artwork_failed=true,
     }
    }
   }
   let results = if kind=="artist" { &value.0["sources"] } else { &value.0["platforms"] };
   let notices=results.as_array().is_some_and(|rows| {
    let mut failed = rows.iter().filter(|v|v["notice"].as_str().is_some_and(|v|!v.is_empty()));
    if kind=="artist" { failed.next().is_some() } else { !rows.is_empty() && failed.count()==rows.len() }
   });
   if notices || artwork_failed {Some("资料暂不可用，稍后重试".to_owned())}else{None}
  },Err(e)=>Some(e.2)};
  let(error,kind,id)=(error,kind,id);
  s.db.run(move|c|{c.execute("INSERT INTO catalog_scrape_state(kind,entity_id,checked_at,retry_at,error)VALUES(?1,?2,CASE WHEN ?3 IS NULL THEN unixepoch() ELSE 0 END,CASE WHEN ?3 IS NULL THEN 0 ELSE unixepoch()+300 END,?3) ON CONFLICT(kind,entity_id)DO UPDATE SET checked_at=CASE WHEN excluded.error IS NULL THEN excluded.checked_at ELSE checked_at END,retry_at=excluded.retry_at,error=excluded.error",params![kind,id,error])?;Ok(())}).await
 })).buffer_unordered(n);
    while let Some(result) = work.next().await {
        result?;
        if !crate::background::disposition(s, job).await? {
            return Ok(false);
        }
        let key = job.to_owned();
        s.db.run(move|c|{c.execute("UPDATE jobs SET processed=processed+1,phase='后台刮削专辑与艺术家',updated_at=unixepoch() WHERE id=?1",[key])?;Ok(())}).await?;
    }
    Ok(candidates(s, 1, refresh_artists).await?.is_empty())
}
