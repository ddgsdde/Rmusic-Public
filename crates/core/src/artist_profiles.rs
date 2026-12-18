//! Artist biographies and portraits from independently declared metadata connectors.
use crate::{
    auth::Auth,
    error::{ApiError, ApiResult},
    models::Track,
    state::AppState,
};
use axum::{
    Json,
    extract::{Path, Query, State},
};
use futures_util::{StreamExt, stream};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) const CAPABILITY: &str = "artist_profile_v1";
pub(crate) const FIELDS: &[&str] = &["image_url", "description"];
pub(crate) const PRIORITIES: [&str; 2] = ["artist_image_priority", "artist_description_priority"];
pub(crate) const ACQUISITION: [&str; 2] = ["artist_image_enabled", "artist_description_enabled"];
pub(crate) const LIBRARY_IMAGE: &str = "COALESCE(MAX(NULLIF(json_extract(m.data,'$._resolved.image_url'),'')),MAX(NULLIF(json_extract(m.data,'$.image_url'),'')),MAX(NULLIF(json_extract(legacy.data,'$.image_url'),'')))";
pub(crate) const LIBRARY_DESCRIPTION: &str = "COALESCE(MAX(json_extract(m.data,'$._resolved.description')),MAX(json_extract(m.data,'$.description')),MAX(json_extract(legacy.data,'$.description')))";
pub(crate) const LIBRARY_METADATA_JOINS: &str = "LEFT JOIN artist_metadata m ON m.artist_id=credit.artist_id LEFT JOIN artist_metadata legacy ON legacy.artist_id=t.artist_id AND credit.name=t.artist AND credit.artist_id<>t.artist_id";

pub(crate) async fn library_card(s:&AppState, ids:&[String]) -> ApiResult<Value> {
    let ids=json!(ids).to_string();
    Ok(s.db.read(move|c| {
        let (image,description)=c.query_row(&format!("SELECT {LIBRARY_IMAGE},{LIBRARY_DESCRIPTION}
            FROM track_artists credit JOIN tracks t ON t.id=credit.track_id {LIBRARY_METADATA_JOINS}
            WHERE credit.artist_id IN (SELECT value FROM json_each(?1)) AND t.available=1"),[ids],
            |row|Ok((row.get::<_,Option<String>>(0)?,row.get::<_,Option<String>>(1)?)))?;
        let mut profile=json!({});
        if let Some(image)=image.filter(|value|!value.is_empty()){profile["image_url"]=json!(image);}
        if let Some(description)=description.filter(|value|!value.is_empty()){profile["description"]=json!(description);}
        Ok(profile)
    }).await?)
}

pub(crate) async fn providers(s: &AppState) -> Vec<String> {
    provider_order(s, None).await
}

pub(crate) async fn provider_order(s: &AppState, key: Option<&str>) -> Vec<String> {
    let enabled = crate::connectors::providers(s, CAPABILITY).await;
    let default = crate::connectors::ordered_metadata_providers(s).await;
    let priorities = s.setting("artist_profile_priority", json!([])).await;
    let field_priorities = if let Some(key) = key { s.setting(key, json!([])).await } else { json!([]) };
    let mut result = Vec::new();
    for id in field_priorities.as_array().into_iter().flatten().chain(priorities.as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .chain(default.iter().map(String::as_str))
        .chain(enabled.iter().map(String::as_str))
    {
        if enabled.iter().any(|value| value == id) && !result.iter().any(|value| value == id) {
            result.push(id.to_owned());
        }
    }
    result
}

#[derive(Deserialize, Default)]
pub struct Options {
    #[serde(default)]
    refresh: bool,
    #[serde(default)]
    cached: bool,
    #[serde(skip)]
    stale: bool,
    #[serde(skip)]
    portrait: bool,
}

impl Options {
    pub(crate) fn maintenance() -> Self { Self { stale: true, ..Self::default() } }
}

fn valid_artist_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

// Only the rendered cards request a portrait. No plugin calls in the listing query.
pub(crate) async fn link_missing(s: &AppState, items: &mut Value, field: &str) {
    let Some(rows) = items.as_array_mut() else { return };
    if !rows.iter().any(|r| r[field].as_str().is_none_or(str::is_empty))
        || matches!(crate::accounts::scope::current(), Some((_,Some(_))))
        || s.setting(ACQUISITION[0], json!(true)).await != true
        || crate::connectors::providers(s,CAPABILITY).await.is_empty() { return; }
    for row in rows {
        if row[field].as_str().is_none_or(str::is_empty) {
            if let Some(id) = row["id"].as_str().filter(|v| valid_artist_id(v)) {
                let url = format!("/api/v1/portraits/{id}");
                row[field] = json!(url);
            }
        }
    }
}

pub async fn portrait(
    State(s): State<AppState>, a: Auth, Path(id): Path<String>, headers: axum::http::HeaderMap,
) -> ApiResult<axum::response::Response> {
    a.require("read")?;
    if a.role == "external" || !valid_artist_id(&id) || s.setting(ACQUISITION[0],json!(true)).await != true {
        return Err(ApiError::missing());
    }
    // Bound cold metadata lookups independently of image downloads and playback.
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
    let gate = crate::media_assets::gate(&s, &format!("portrait:{id}")).await;
    let _guard = gate.lock().await;
    let slot = SLOTS.acquire().await.expect("portrait semaphore stays open");
    let Json(result) = get(State(s.clone()),a,Path(id),Query(Options { portrait:true, ..Options::default() })).await?;
    drop(slot);
    let url = result["profile"]["image_url"].as_str().ok_or_else(ApiError::missing)?;
    let file = if let Some(key) = url.strip_prefix("/api/v1/artwork/") {
        crate::artwork_recovery::source(&s,key,false).await?
    } else if let Some(key) = url.strip_prefix("/api/v1/covers/") {
        crate::artwork_recovery::cover(&s,key).await?
    } else { return Err(ApiError::missing()); };
    file.response(&headers,false).await
}

pub async fn get(
    State(s): State<AppState>,
    a: Auth,
    Path(id): Path<String>,
    Query(q): Query<Options>,
) -> ApiResult<Json<Value>> {
    a.require("read")?;
    if id.is_empty() || id.len() > 256 {
        return Err(ApiError::bad("歌手身份无效"));
    }
    let id=crate::artist_credits::canonical(&s,id).await?;
    let permission = crate::accounts::scope::predicate("t");
    let key = id.clone();
    let mut anchors = s.db.read(move |c| {
        let member = crate::catalog_detail::direct_ids("artist");
        Ok(c.prepare(&format!("SELECT t.* FROM tracks t WHERE t.id IN (
            SELECT MIN(t.id) FROM tracks t WHERE t.id IN ({member}) AND {permission} GROUP BY t.source
        )"))?.query_map([key], Track::from_row)?.collect::<rusqlite::Result<Vec<_>>>()?)
    }).await?;
    let linked = if a.role == "external" {
        vec![id.clone()]
    } else {
        let key = id.clone();
        s.db.read(move |c| crate::catalog_aliases::component(c, "artist", &key))
            .await?
    };
    for track in crate::catalog_preview::artist_anchors(&s, &linked).await? {
        if !anchors.iter().any(|seed| seed.source == track.source) {
            anchors.push(track);
        }
    }
    let name = anchors
        .iter()
        .flat_map(|t| crate::artist_credits::credits(&t.source, &t.artist, &t.provider_data))
        .find(|credit| linked.contains(&credit.id))
        .map(|credit| credit.name)
        .ok_or_else(ApiError::missing)?;
    let manual = crate::catalog_cache::profile(&s, "artist", &id).await?;
    let selected = manual["selected_sources"]["image_url"].as_str().unwrap_or("");
    if q.portrait && (selected=="manual" || selected.is_empty() && manual["manual"].get("image_url").is_some()) {
        return Ok(Json(present(manual, vec![], [&[],&[]])));
    }
    let (images, descriptions, get_image, get_description) = tokio::join!(
        provider_order(&s, Some(PRIORITIES[0])),
        provider_order(&s, Some(PRIORITIES[1])),
        s.setting(ACQUISITION[0], json!(true)),
        s.setting(ACQUISITION[1], json!(true)),
    );
    let enabled = [get_image == true, get_description == true];
    let orders = [images.as_slice(), descriptions.as_slice()];
    let permitted = images.iter()
        .into_iter()
        .filter(|id| crate::accounts::scope::online_allowed(id))
        .filter(|id| !q.portrait || matches!(selected, "" | "auto") || id.as_str()==selected)
        .cloned()
        .collect::<Vec<_>>();
    let jobs = permitted
        .into_iter()
        .map(|provider| {
            let (s, anchors, linked, name, q) = (&s, &anchors, &linked, &name, &q);
            async move {
                let manifest = crate::connectors::manifest(s, &provider).await.ok()?;
                let direct = anchors.iter().find(|t| t.source == provider);
                let artist_id = direct.and_then(|t| {
                    linked.iter().find_map(|alias| {
                        let credit =
                            crate::artist_credits::credits(&t.source, &t.artist, &t.provider_data)
                                .into_iter()
                                .find(|c| &c.id == alias)?;
                        crate::catalog_detail::provider_artist(t, alias, &credit.name)
                    })
                });
                let seed = direct
                    .or_else(|| anchors.iter().find(|t| t.source == "local"))
                    .or_else(|| anchors.first())?;
                let request = load(
                    s,
                    &provider,
                    &manifest,
                    linked,
                    seed,
                    artist_id.as_deref(),
                    name,
                    q,
                    enabled,
                );
                let value = if q.portrait {
                    tokio::time::timeout(std::time::Duration::from_secs(4),request).await.ok()?
                } else { request.await };
                Some(match value {
                    Ok(mut profile) => {
                        let failed = profile["_refresh_failed"] == true;
                        if let Some(fields) = profile.as_object_mut() {
                            fields.remove("_checked_fields");
                            fields.remove("_refresh_failed");
                        }
                        let mut source = json!({"id":provider,"name":manifest["name"],"profile":profile});
                        if failed { source["notice"] = json!("资料更新失败，继续使用已保存的资料"); }
                        source
                    }
                    Err(_) => {
                        json!({"id":provider,"name":manifest["name"],"notice":"资料暂时无法读取"})
                    }
                })
            }
        })
        .collect::<Vec<_>>();
    let mut sources=Vec::new();
    {
        let mut pending = stream::iter(jobs).buffered(if q.portrait {1} else {4});
        while let Some(source) = pending.next().await {
            let Some(source) = source else {continue};
            let found = source["profile"]["image_url"].as_str().is_some_and(|url|!url.is_empty());
            sources.push(source);
            if q.portrait && found {break;}
        }
    }
    let mut value = present(manual, sources, orders);
    // A partial response must never overwrite the resolved multi-provider biography.
    if q.portrait { return Ok(Json(value)); }
    if a.role != "external" && value["profile"].as_object().is_some_and(|profile| !profile.is_empty()) {
        let card = value["profile"].to_string();
        let changed = s.db.read({ let id=id.clone(); let card=card.clone(); move |c| Ok(c.query_row(
            "SELECT EXISTS(SELECT 1 FROM track_artists WHERE artist_id=?1)
                AND NOT EXISTS(SELECT 1 FROM artist_metadata WHERE artist_id=?1 AND json_extract(data,'$._resolved')=json(?2))",
            rusqlite::params![id,card], |row| row.get::<_,bool>(0))?) }).await?;
        if changed {
            let artist=id.clone();
            s.db.run(move |c| {
                c.execute("INSERT INTO artist_metadata(artist_id,data) VALUES(?1,json_object('_resolved',json(?2)))
                    ON CONFLICT(artist_id) DO UPDATE SET data=json_set(artist_metadata.data,'$._resolved',json(?2))
                    WHERE json_extract(artist_metadata.data,'$._resolved') IS NOT json(?2)", rusqlite::params![id,card])?;
                Ok(())
            }).await?;
            s.emit("library",json!({"reason":"artist_profile","artist_id":artist}));
        }
    }
    if let Some(source)=value["profile"]["image_url"].as_str().and_then(|url|url.strip_prefix("/api/v1/artwork/")) {
        let source=source.to_owned();
        let cover=s.db.read(move|c|Ok(c.query_row("SELECT cover_id FROM artwork_sources WHERE id=?1 AND cover_id IS NOT NULL",
            [source],|row|row.get::<_,String>(0)).optional()?)).await?;
        if let Some(cover)=cover { value["cached_image_url"]=json!(format!("/api/v1/covers/{cover}")); }
    }
    Ok(Json(value))
}

fn present(snapshot: Value, sources: Vec<Value>, orders: [&[String]; 2]) -> Value {
    let mut profile = json!({});
    let mut provenance = json!({});
    for (index, &field) in FIELDS.iter().enumerate() {
        let selected = snapshot["selected_sources"][field].as_str().unwrap_or("");
        let manual = snapshot["manual"].get(field);
        let offered = |id: &str| {
            sources
                .iter()
                .find(|source| source["id"] == id)
                .and_then(|source| {
                    source["profile"][field]
                        .as_str()
                        .map(|value| (id.to_owned(), value))
                })
        };
        let automatic = || orders[index].iter().find_map(|id| offered(id)).or_else(|| {
            let id = snapshot["provenance"][field].as_str()?;
            (id == "manual" || orders[index].iter().any(|allowed| allowed == id) && crate::accounts::scope::online_allowed(id))
                .then(|| snapshot["profile"][field].as_str().map(|value| (id.to_owned(), value))).flatten()
        });
        if (selected == "manual" || selected.is_empty()) && manual.is_some() {
            profile[field] = manual.cloned().unwrap_or_default();
            provenance[field] = json!("manual");
        } else {
            let selected_value = if matches!(selected, "" | "auto") {
                automatic()
            } else {
                offered(selected)
            };
            if let Some((source, value)) = selected_value {
                profile[field] = json!(value);
                provenance[field] = json!(source);
            }
        }
    }
    json!({"profile":profile,"provenance":provenance,"sources":sources,"manual":snapshot["manual"],
        "revision":snapshot["revision"],"selected_sources":snapshot["selected_sources"]})
}

async fn load(
    s: &AppState,
    provider: &str,
    manifest: &Value,
    linked: &[String],
    seed: &Track,
    artist: Option<&str>,
    name: &str,
    options: &Options,
    enabled: [bool; 2],
) -> ApiResult<Value> {
    let epoch = crate::provider_session::start(s, provider).await?;
    let suffix = if crate::plugin_contract::authenticated_catalog(manifest) { format!(":{epoch}") } else { String::new() };
    let owner = linked.iter().min().expect("artist component includes its root");
    let key = format!("artist-profile-v2:{provider}:{owner}{suffix}");
    let reusable=|cached:&Option<(Value,bool)>| options.cached || !enabled.into_iter().any(|value| value)
        || !options.refresh && cached.as_ref().is_some_and(|(profile, fresh)| {
            (*fresh || !options.stale && (!enabled[0] || profile["image_url"].as_str().is_some_and(|v| !v.is_empty())))
            && enabled.iter().enumerate().all(|(index, active)| {
                !active || profile["_checked_fields"][index].as_bool().unwrap_or(true)
            })
        });
    let cached = cached_profile(s, provider, linked, &suffix).await?;
    if reusable(&cached) {
        return Ok(cached.map(|(profile, _)| profile).unwrap_or_else(|| json!({})));
    }
    let gate = crate::media_assets::gate(s, &key).await;
    let _guard = gate.lock().await;
    let cached = cached_profile(s, provider, linked, &suffix).await?;
    if reusable(&cached) {
        return Ok(cached.map(|(profile, _)| profile).unwrap_or_else(|| json!({})));
    }
    // Only the recording tags needed for identity matching leave Core.
    let track = json!({"id":seed.id,"title":seed.title,"artist":seed.artist,"album":seed.album,
        "source":seed.source,"duration":seed.duration,"disc_number":seed.disc_number,"track_number":seed.track_number,
        "provider_data":{"identifiers":seed.provider_data["identifiers"],"subtitle":seed.provider_data["subtitle"].as_str().unwrap_or_default(),"cached_from":{"source":seed.provider_data["cached_from"]["source"],"track_id":seed.provider_data["cached_from"]["track_id"]}}});
    let response = s
        .plugin
        .call(
            provider,
            "artist_profile",
            json!({"artist_id":artist,"artist_name":name,"track":track,"refresh":options.refresh || options.stale}),
        )
        .await;
    crate::provider_session::validate(s, provider, epoch).await?;
    let response = match response {
        Ok(value) => value,
        Err(error) => return cached.map(|(mut profile, _)| {
            profile["_refresh_failed"] = json!(true);
            profile
        }).ok_or(error),
    };
    if response["source"] != provider
        || (response["matched"] != false
            && (response["matched"] != true
                || response["id"].as_str().is_none_or(str::is_empty)
                || artist.is_some_and(|artist| response["id"] != artist)))
    {
        return Err(ApiError::bad("资料插件返回了其他歌手"));
    }
    let checked = std::array::from_fn::<_, 2, _>(|index| enabled[index] || cached.as_ref()
        .is_some_and(|(profile, _)| profile["_checked_fields"][index].as_bool().unwrap_or(true)));
    let mut profile = cached.map(|(profile, _)| profile).unwrap_or_else(|| json!({}));
    profile["_checked_fields"] = json!(checked);
    if response["matched"] == true {
        for (index, &field) in FIELDS.iter().enumerate() {
            if !enabled[index] { continue; }
            if let Some(value) = response[field]
                .as_str()
                .filter(|v| !v.trim().is_empty() && v.len() <= 80000)
            {
                if field != "image_url" || (value.starts_with("https://") && value.len() <= 2048) {
                    profile[field] = json!(value);
                }
            }
        }
        if let Some(url) = response["url"]
            .as_str()
            .filter(|v| v.starts_with("https://") && v.len() <= 2048)
        {
            profile["url"] = json!(url);
        }
    }
    let profile =
        s.db.run(move |c| {
            crate::catalog_cache::image(c, &mut profile);
            Ok(profile)
        })
        .await?;
    crate::catalog_cache::save_page(s, key, 1, &profile, false).await?;
    Ok(profile)
}

pub(crate) async fn cached_profile(s: &AppState, provider: &str, linked: &[String], suffix: &str) -> ApiResult<Option<(Value, bool)>> {
    let keys = json!(linked.iter().map(|id| (format!("artist-profile-v2:{provider}:{id}{suffix}"),format!("artist-profile:{provider}:{id}:"),id)).collect::<Vec<_>>()).to_string();
    let suffix = suffix.to_owned();
    let provider = provider.to_owned();
    Ok(s.db.read(move |c| {
        c.query_row(
            "SELECT data,updated_at>=unixepoch()-86400 FROM (
                SELECT p.data,p.updated_at FROM json_each(?1) j JOIN catalog_pages p ON p.cache_key=j.value->>0 AND p.page=1
                UNION ALL
                SELECT p.data,p.updated_at FROM json_each(?1) j JOIN catalog_pages p
                    ON p.cache_key >= (j.value->>1) AND p.cache_key < (j.value->>1)||char(1114111) AND p.page=1
                    AND (?2='' OR substr(p.cache_key,-length(?2))=?2)
                UNION ALL
                SELECT data,0 FROM json_each(?1) j JOIN artist_metadata m ON m.artist_id=j.value->>2
                    WHERE ?2='' AND json_extract(data,'$.source')=?3
                    AND (json_type(data,'$.image_url')='text' OR json_type(data,'$.description')='text')
            ) ORDER BY updated_at DESC LIMIT 1",
            params![keys, suffix, provider],
            |row| {
                let value: String = row.get(0)?;
                Ok((serde_json::from_str(&value).unwrap_or_else(|_| json!({})), row.get(1)?))
            },
        ).optional().map_err(Into::into)
    }).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_choices_preserve_manual_and_follow_priority() {
        let sources = vec![
            json!({"id":"one","profile":{"image_url":"/one","description":"first"}}),
            json!({"id":"two","profile":{"image_url":"/two","description":"second"}}),
        ];
        let snapshot =
            json!({"manual":{"description":"custom"},"selected_sources":{"image_url":"two"}});
        let order = vec!["one".to_owned(), "two".to_owned()];
        let value = present(snapshot, sources.clone(), [&order, &order]);
        assert_eq!(
            value["profile"],
            json!({"image_url":"/two","description":"custom"})
        );
        let snapshot =
            json!({"manual":{"description":"custom"},"selected_sources":{"description":"two"}});
        let value = present(snapshot, sources, [&order, &order]);
        assert_eq!(
            value["profile"],
            json!({"image_url":"/one","description":"second"})
        );
    }

    #[test]
    fn image_and_description_resolve_with_separate_source_order() {
        let sources = vec![
            json!({"id":"one","profile":{"image_url":"/one","description":"first"}}),
            json!({"id":"two","profile":{"image_url":"/two","description":"second"}}),
        ];
        let images = ["two".into(), "one".into()];
        let descriptions = ["one".into(), "two".into()];
        assert_eq!(present(json!({}), sources, [&images, &descriptions])["profile"],
            json!({"image_url":"/two","description":"first"}));
    }
}
