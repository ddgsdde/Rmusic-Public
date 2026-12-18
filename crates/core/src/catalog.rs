//! Shared provider resolution and conservative local-first recording selection.
use crate::{error::{ApiError,ApiResult}, models::Track, state::AppState};
use rusqlite::{params,OptionalExtension};
use serde_json::{json,Value};

pub struct ResolvedSource {
    expires: i64,
    bytes:usize,
    value: Value,
    refresh_after: std::time::Instant,
}
#[derive(Default)]
pub(crate) struct ProviderMisses(std::collections::HashMap<String,(std::time::Instant,Option<ApiError>)>);
impl ProviderMisses {
    pub(crate) fn get(&self,key:&str)->Option<Option<ApiError>> {
        self.0.get(key).filter(|(until,_)|*until>std::time::Instant::now()).map(|(_,error)|error.clone())
    }
    pub(crate) fn remember(&mut self,key:String,error:Option<ApiError>,seconds:u64) {
        let now=std::time::Instant::now();
        self.0.retain(|_,(until,_)|*until>now);
        if self.0.len()>=256 && !self.0.contains_key(&key) {
            if let Some(oldest)=self.0.iter().min_by_key(|(_,entry)|entry.0).map(|(key,_)|key.clone()) {
                self.0.remove(&oldest);
            }
        }
        self.0.insert(key,(now+std::time::Duration::from_secs(seconds),error));
    }
}
pub async fn quality(s:&AppState,source:&str)->String {crate::connectors::quality(s,source).await}
pub async fn resolve_quality(s:&AppState,t:&Track,quality:&str)->ApiResult<Value> {
    resolve_source(s,t,quality,None,true,false).await
}
pub(crate) async fn resolve_original(s:&AppState,t:&Track,quality:&str)->ApiResult<Value> {
    resolve_source(s,t,quality,None,true,true).await
}
pub async fn refresh_quality(s:&AppState,t:&Track,quality:&str,failed:&Value,original:bool)->ApiResult<Value> {
    resolve_source(s,t,quality,Some(failed),true,original).await
}
pub(crate) async fn inspect_quality(s: &AppState, track: &Track, quality: &str) -> ApiResult<Value> {
    resolve_source(s,track,quality,None,false,crate::cache_policy::download_first(s,&track.source).await).await
}
pub(crate) async fn separate_playback(s: &AppState, source: &str) -> bool {
    crate::connectors::manifest(s, source).await.is_ok_and(|manifest| manifest["capabilities"]
        .as_array().is_some_and(|caps| caps.iter().any(|cap| cap == "separate_playback_stream_v1")))
}
async fn resolve_source(s:&AppState,t:&Track,quality:&str,failed:Option<&Value>,persist:bool,original:bool)->ApiResult<Value> {
    if !crate::accounts::scope::online_allowed(&t.source){return Err(ApiError::forbidden());}
    crate::plugin::check_enabled(s,&t.source).await?;
    let generation=crate::provider_session::start(s,&t.source).await?;
    let purpose = if separate_playback(s, &t.source).await {
        if original { "original" } else { "playback" }
    } else { "legacy" };
    let concurrency = if purpose == "original" {
        match crate::connectors::original_downloads(s, &t.source).await {
            Some(options) => options.configured(s, &t.source).await,
            None => 0,
        }
    } else { 0 };
    let key=format!("resolve:{}:{generation}:{purpose}:{concurrency}:{quality}:{}",t.source,t.id);
    let gate={
        let mut gates=s.source_resolutions.lock().await;
        gates.retain(|_,gate|gate.strong_count()>0);
        let gate=gates.get(&key).and_then(std::sync::Weak::upgrade).unwrap_or_default();
        gates.insert(key.clone(),std::sync::Arc::downgrade(&gate));gate
    };
    let _resolution=gate.lock().await;
    let now=std::time::Instant::now();
    {
        let mut sources=s.resolved_sources.lock().await;
        if let Some(cached)=sources.get_mut(&key) {
            if cached.expires>chrono::Utc::now().timestamp() && failed.is_none_or(|v|v!=&cached.value) {
                let value=cached.value.clone();drop(sources);
                crate::provider_session::validate(s,&t.source,generation).await?;
                // A read-only inspection may have filled this cache first.
                if persist && (t.provider_data["source_audio"]["sample_rate"].as_u64().unwrap_or(0)==0
                    || t.provider_data["source_audio"]["quality"]!=value["quality"]) {
                    persist_resolved(s,t,&value,generation).await;
                }
                return Ok(value);
            }
            if now<cached.refresh_after {
                return Err(ApiError(axum::http::StatusCode::BAD_GATEWAY,"source_refresh_cooldown".into(),"音源地址刷新暂不可用，请稍后重试".into()));
            }
            // Keep the failed value if resolution fails, so subsequent requests respect the cooldown.
            if failed.is_some(){cached.refresh_after=now+std::time::Duration::from_secs(30);}
        }
    }
    if let Some(Some(error))=s.provider_misses.lock().await.get(&key) {return Err(error);}
    let mut params = json!({"track_id":t.provider_data["cached_from"]["track_id"].as_str().unwrap_or(&t.id),"quality":quality,"provider_data":t.provider_data});
    if purpose != "legacy" { params["purpose"] = json!(purpose); }
    if concurrency != 0 { params["download_concurrency"] = json!(concurrency); }
    if purpose == "original" && crate::cache_budget::split(s).await? {
        if let Some(root) = crate::cache_budget::provider_memory_root(s, &t.source) {
            params["memory_staging_directory"] = json!(root);
        }
    }
    let mut value=match s.plugin.call(&t.source,"resolve",params).await {
        Ok(value)=>value,
        Err(mut error)=>{
            if error.1 == "quality_unavailable" { error.0 = axum::http::StatusCode::UNPROCESSABLE_ENTITY; }
            if error.1.contains("rate_limit") || matches!(error.1.as_str(),"no_match"|"not_found"|"quality_unavailable") {
                s.provider_misses.lock().await.remember(key,Some(error.clone()),30);
            }
            return Err(error);
        }
    };
    crate::provider_session::validate(s,&t.source,generation).await?;
    if value["preview"].as_bool()==Some(true)||value["protected"].as_bool()==Some(true){return Err(ApiError::bad("音源仅返回试听或受保护音频"));}
    let media_loudness = value["loudness_header"] == true
        && value["recording_id"] == t.recording_id
        && crate::connectors::manifest(s, &t.source).await.is_ok_and(|manifest|
            manifest["capabilities"].as_array().is_some_and(|caps| caps.iter().any(|cap| cap == "media_loudness_v1")));
    if let Some(source) = value.as_object_mut() {
        source.remove("_loudness_generation");
        if media_loudness { source.insert("_loudness_generation".into(), json!(generation)); }
    }
    let bytes=serde_json::to_vec(&value).map_err(anyhow::Error::from)?.len();
    if bytes>64*1024{return Err(ApiError(axum::http::StatusCode::BAD_GATEWAY,"source_response_too_large".into(),"音源播放地址响应超过64 KiB，请检查插件返回的数据".into()));}
    let seconds=value["expires_in"].as_i64().unwrap_or(120).clamp(1,120);
    let mut sources=s.resolved_sources.lock().await;
    let now=chrono::Utc::now().timestamp();
    sources.retain(|_,cached|cached.expires>now||cached.refresh_after>std::time::Instant::now());
    sources.remove(&key);
    while sources.len()>=256||sources.values().map(|v|v.bytes).sum::<usize>()+bytes>8*1024*1024 {
        if let Some(oldest)=sources.iter().min_by_key(|(_,v)|v.expires).map(|(k,_)|k.clone()){sources.remove(&oldest);}
    }
    sources.insert(key,ResolvedSource{bytes,expires:now+seconds,value:value.clone(),refresh_after:std::time::Instant::now()+if failed.is_some(){std::time::Duration::from_secs(30)}else{std::time::Duration::ZERO}});
    drop(sources);
    if persist { persist_resolved(s,t,&value,generation).await; }
    Ok(value)
}
async fn persist_resolved(s:&AppState,t:&Track,value:&Value,generation:i64) {
    if let Some(observed)=crate::source_observation::evidence(value,"source_header") {
        let (id,source)=(t.id.clone(),t.source.clone());
        let gain = value["provider_replay_gain"].clone();
        let has_gain = value["recording_id"] == t.recording_id && crate::loudness::replay_lufs(&gain).is_some()
            && crate::connectors::manifest(s,&source).await.is_ok_and(|manifest|manifest["capabilities"].as_array()
                .is_some_and(|caps|caps.iter().any(|cap|cap=="replay_gain_v1")));
        // Metadata persistence must not turn an otherwise playable source into a failure.
        match s.db.run(move|c|{
            crate::provider_session::check(c,&source,generation)?;
            crate::source_observation::store(c,&id,&source,&observed)?;
            if !has_gain { return Ok(false); }
            Ok(c.execute("UPDATE tracks SET provider_data=json_set(provider_data,'$.provider_replay_gain',json(?2))
                WHERE id=?1 AND COALESCE(json_extract(provider_data,'$.provider_replay_gain'),'')<>?2",
                params![id,gain.to_string()])? > 0)
        }).await {
            Ok(true) => { tokio::spawn(crate::loudness::publish_provider_gain(s.clone(), t.id.clone())); }
            Ok(false) => {}
            Err(error) => tracing::warn!(%error,"source attributes could not be saved"),
        }
    }
}
pub(crate) async fn release_expired(s:&AppState){let now=chrono::Utc::now().timestamp();let instant=std::time::Instant::now();s.resolved_sources.lock().await.retain(|_,v|v.expires>now||v.refresh_after>instant);s.source_resolutions.lock().await.retain(|_,v|v.strong_count()>0);}
pub async fn prefer_local(s:&AppState,tracks:Vec<Track>)->ApiResult<Vec<Track>> {map_local(s,tracks,true).await}
pub async fn prefer_queue(s:&AppState,tracks:Vec<Track>)->ApiResult<Vec<Track>> {map_local(s,tracks,false).await}
async fn map_local(s:&AppState, tracks:Vec<Track>, deduplicate:bool)->ApiResult<Vec<Track>> {
    if tracks.is_empty() || crate::accounts::scope::current().is_some_and(|(_, policy)| policy.is_some()) {
        return Ok(tracks);
    }
    let inputs = serde_json::to_string(&tracks.iter().map(|t| json!({
        "id": t.id, "source": t.source, "recording": t.recording_id, "title": t.title,
        "artist": t.artist, "album": t.album, "duration": t.duration,
        "isrc": crate::music_identity::isrc(&t.provider_data),
    })).collect::<Vec<_>>()).map_err(anyhow::Error::from)?;
    let variants = s.db.read(move |c| {
        Ok(c.prepare(
            "WITH input AS MATERIALIZED (
               SELECT key AS position,value AS data FROM json_each(?1)
             ), online AS MATERIALIZED (
               SELECT position,data FROM input WHERE data->>'source'<>'local'
             ), matches AS (
               SELECT i.position,t.id,0 AS priority
               FROM online i CROSS JOIN tracks t ON t.recording_id=i.data->>'recording'
               WHERE t.recording_id<>'' AND t.source='local' AND t.available=1
               UNION
               SELECT i.position,t.id,0
               FROM online i CROSS JOIN music_entities e ON e.namespace='isrc' AND e.kind='recording' AND e.external_id=i.data->>'isrc'
                 JOIN music_assertions a ON a.entity_id=e.id JOIN tracks t ON t.id=a.track_id
               WHERE t.source='local' AND t.available=1
               UNION ALL
               SELECT i.position,t.id,1
               FROM online i CROSS JOIN tracks t ON t.title=i.data->>'title' COLLATE NOCASE
                 AND t.artist=i.data->>'artist' COLLATE NOCASE AND t.album=i.data->>'album' COLLATE NOCASE
                 AND ABS(t.duration-(i.data->>'duration'))<=2
               WHERE i.data->>'duration'>0 AND i.data->>'album'<>''
                 AND t.source='local' AND t.available=1
             ), ranked AS (
               SELECT m.*,ROW_NUMBER() OVER(PARTITION BY m.position ORDER BY m.priority,
                 json_type(t.provider_data,'$.cached_from.cache_id') IS NOT NULL,t.bit_depth DESC,t.sample_rate DESC,t.id) AS rank,
                 COUNT(*) OVER(PARTITION BY m.position,m.priority) AS match_count
               FROM matches m JOIN tracks t ON t.id=m.id
             )
             SELECT i.position,r.priority,saved.id AS saved_id,
               CASE WHEN json_type(profile.manual,'$.image_url') IS NOT NULL
                    THEN NULLIF(json_extract(profile.manual,'$.image_url'),'') ELSE saved.cover_url END AS saved_cover,t.*
             FROM input i
             LEFT JOIN ranked r ON r.position=i.position AND r.rank=1 AND (r.priority=0 OR r.match_count=1)
             LEFT JOIN tracks t ON t.id=r.id
             LEFT JOIN tracks saved ON saved.id=i.data->>'id' AND saved.source=i.data->>'source'
             LEFT JOIN catalog_profiles profile ON profile.kind='track' AND profile.entity_id=saved.id
             ORDER BY i.position"
        )?.query_map([inputs], |row| {
            let priority = row.get::<_, Option<u8>>(1)?;
            Ok((priority.map(|p| Track::from_row(row).map(|t| (p, t))).transpose()?,
                row.get::<_, Option<String>>(2)?.is_some(), row.get::<_, Option<String>>(3)?))
        })?.collect::<rusqlite::Result<Vec<_>>>()?)
    }).await?;
    let mut seen = std::collections::HashSet::new();
    Ok(tracks.into_iter().zip(variants).filter_map(|(mut cloud, (matched, saved, cover))| {
        if saved { cloud.cover_url = cover; }
        let track = match matched {
            Some((priority, local)) if priority == 0 || crate::related_catalog::same_edition(&local, &cloud) => local,
            _ => cloud,
        };
        (!deduplicate || seen.insert(track.id.clone())).then_some(track)
    }).collect())
}
#[derive(serde::Deserialize)]
pub struct AudioInfoOptions {
    #[serde(default)]
    prepare: bool,
}
pub async fn audio_info(axum::extract::State(s):axum::extract::State<AppState>,a:crate::auth::Auth,axum::extract::Path(id):axum::extract::Path<String>,axum::extract::Query(options):axum::extract::Query<AudioInfoOptions>)->ApiResult<axum::Json<Value>> {
    a.require("read")?;let track=crate::library::get_track(&s,id).await?;
    if options.prepare {a.require("control")?;}
    Ok(axum::Json(audio_info_for(&s,&track,options.prepare).await?))
}
pub(crate) async fn source_audio_info(s:&AppState,t:&Track)->ApiResult<Value> {
    audio_info_for(s,t,false).await
}
async fn audio_info_for(s:&AppState,t:&Track,prepare:bool)->ApiResult<Value> {
    let policy=if crate::accounts::scope::online_allowed(&t.source){quality(s,&t.source).await}else{"cached".into()};
    if t.source=="local" {return Ok(json!({"track_id":t.id,"source":"local","format":t.format,"duration":t.duration,"sample_rate":t.sample_rate,"bit_depth":t.bit_depth,"channels":t.channels,"bitrate":t.bitrate,"verified":t.sample_rate>0,"quality":"original","requested_quality":"original"}));}
    if let Some(info)=cached_audio_info(s,t,&policy).await? {return Ok(info);}
    let download_first=crate::cache_policy::download_first(s,&t.source).await;
    let value=resolve_source(s,t,&policy,None,false,download_first).await?;
    if prepare && !download_first && value["cache_allowed"] == false && separate_playback(s,&t.source).await {
        let _ = tokio::time::timeout(std::time::Duration::from_secs(8),async {
            let key=format!("{}:{policy}",t.id);
            let _permit=s.traffic.song(&key,true).await;
            crate::source_stream::prepare_prefix(s,&value).await;
        }).await;
    }
    let mut info=json!({"track_id":t.id,"source":t.source,"requested_quality":policy});
    for key in ["format","duration","sample_rate","bit_depth","channels","bitrate","verified","quality","quality_label","hires"]{info[key]=value[key].clone();}
    Ok(info)
}
pub(crate) async fn pcm_track(s:&AppState,mut track:Track)->ApiResult<Track> {
    if track.source!="local" {
        let info=source_audio_info(s,&track).await?;
        track.format=info["format"].as_str().unwrap_or("unknown").to_owned();
        track.sample_rate=info["sample_rate"].as_u64().and_then(|n|n.try_into().ok()).unwrap_or(0);
        track.bit_depth=info["bit_depth"].as_u64().and_then(|n|n.try_into().ok()).unwrap_or(0);
        track.channels=info["channels"].as_u64().and_then(|n|n.try_into().ok()).unwrap_or(0);
    }
    if !(8000..=768000).contains(&track.sample_rate)||track.bit_depth==1||matches!(track.format.as_str(),"dsf"|"dff"|"unknown"|"") {
        return Err(ApiError::bad("分组需要已解析的 PCM 音频格式，采样率须为 8–768 kHz"));
    }
    Ok(track)
}

/// Warm only the upcoming item. A download-first provider must not be asked
/// for a second rendition just to fill a badge.
pub(crate) async fn next_audio(s:&AppState, t:&Track, quality:&str, streaming:bool) -> ApiResult<Option<Value>> {
    let generation = crate::provider_session::start(s,&t.source).await?;
    let info = if let Some(info) = cached_audio_info(s,t,quality).await? {
        info
    } else if streaming && !s.traffic.cooling_down() && !s.traffic.playback_waiting()
        && crate::connectors::manifest(s,&t.source).await.is_ok_and(|m|
            m["capabilities"].as_array().is_some_and(|caps| caps.iter().any(|v| v=="resolve"))) {
        let _permit = s.traffic.song(&format!("{}:{quality}", t.id), true).await;
        let value = crate::traffic::BACKGROUND.scope(true,resolve_quality(s,t,quality)).await?;
        return Ok(crate::source_observation::evidence(&value,"source_header"));
    } else {
        return Ok(None);
    };
    let Some(observed) = crate::source_observation::evidence(&info,"cached_file_record") else {return Ok(None)};
    let (id,source,copy) = (t.id.clone(), t.source.clone(), observed.clone());
    s.db.run(move |c| {
        crate::provider_session::check(c,&source,generation)?;
        crate::source_observation::store(c,&id,&source,&copy)
    }).await?;
    Ok(Some(observed))
}

async fn cached_audio_info(s:&AppState,t:&Track,policy:&str)->ApiResult<Option<Value>> {
    let selection=crate::connectors::cache_selection(s,&t.source,policy).await;
    let _lock=s.cache_lock.lock().await;
    let id=t.id.clone();
    let query = format!("SELECT c.path,c.format,c.total_size,json_extract(q.data,'$.quality'),json_extract(q.data,'$.quality_label') FROM ({}) c
        LEFT JOIN cache_quality q ON q.cache_id=c.id", crate::media::COMPLETE_CACHE_QUERY);
    let cached = s.db.read(move |c| Ok(c.query_row(&query, params![id, selection.suffixes, selection.quality, selection.actual], |r| Ok((
        r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, Option<String>>(3)?, r.get::<_, Option<String>>(4)?,
    ))).optional()?)).await?;
    let Some((path, format, size, quality, label)) = cached else { return Ok(None); };
    if tokio::fs::metadata(&path).await.ok().is_none_or(|m|m.len()!=size as u64){return Ok(None);}
    let mut info=json!({"track_id":t.id,"source":t.source,"requested_quality":policy,"quality":quality.as_deref().unwrap_or(policy),"quality_label":label.as_deref().unwrap_or("核心完整缓存"),"duration":t.duration,"format":format,"verified":false});
    drop(_lock);
    let attributes=tokio::task::spawn_blocking(move||{
        use lofty::file::AudioFile;
        let file=lofty::probe::Probe::open(path).ok()?.guess_file_type().ok()?
            .options(lofty::config::ParseOptions::new().read_tags(false).read_cover_art(false)).read().ok()?;
        let p=file.properties();Some((p.sample_rate(),p.bit_depth(),p.channels(),p.audio_bitrate()))
    }).await.map_err(anyhow::Error::from)?;
    if let Some((rate,bits,channels,bitrate))=attributes {
        info["sample_rate"]=json!(rate);info["bit_depth"]=json!(bits);info["channels"]=json!(channels);info["bitrate"]=json!(bitrate.map(|v|v*1000));info["verified"]=json!(rate.is_some());
    }
    Ok(Some(info))
}

#[derive(serde::Deserialize)]
pub struct Search {
    q: String,
    storage: Option<String>,
    #[serde(default)]
    online_only: bool,
    provider: Option<String>,
}

pub async fn search(axum::extract::State(s):axum::extract::State<AppState>,a:crate::auth::Auth,axum::extract::Query(query):axum::extract::Query<Search>)->ApiResult<axum::Json<Value>> {
    a.require("read")?;
    search_impl(&s, &query, false).await.map(axum::Json)
}

pub async fn search_local(axum::extract::State(s):axum::extract::State<AppState>,a:crate::auth::Auth,axum::extract::Query(query):axum::extract::Query<Search>)->ApiResult<axum::Json<Value>> {
    a.require("read")?;
    search_impl(&s, &query, true).await.map(axum::Json)
}

async fn search_impl(s:&AppState, query:&Search, local:bool)->ApiResult<Value> {
    use futures_util::{stream, StreamExt};

    let q = query.q.trim();
    if q.is_empty() || q.len() > 500 { return Err(ApiError::bad("搜索词长度须为 1–500 字节")); }
    let provider_filter = query.provider.as_deref();
    let online_only = !local && (query.online_only || provider_filter.is_some());
    let mut tracks = if online_only {
        Vec::new()
    } else {
        let term = crate::library::query_tokens(q);
        let predicate = crate::accounts::scope::predicate("t");
        let storage = match query.storage.as_deref().filter(|value| local && !value.is_empty()) {
            Some(value) => crate::library_storage::predicate(value)?,
            None if local => "t.source='local' AND t.path IS NOT NULL".into(),
            None => "1".into(),
        };
        s.db.read(move |c| {
            let order = if local { "rank" } else { "t.source!='local',rank" };
            Ok(c.prepare(&format!("SELECT t.* FROM track_search CROSS JOIN tracks t ON t.rowid=track_search.rowid WHERE track_search MATCH ?1 AND t.available=1 AND {predicate} AND {storage} ORDER BY {order} LIMIT 100"))?
                .query_map([term], Track::from_row)?.collect::<Result<Vec<_>,_>>()?)
        }).await?
    };
    if local {
        let mut result = crate::search_catalog::present(q, tracks, None);
        result["source"] = json!("local");
        return crate::search_catalog::artwork(s,result).await;
    }

    let providers: Vec<_> = crate::connectors::providers(s, "search").await.into_iter()
        .filter(|provider| crate::accounts::scope::online_allowed(provider))
        .filter(|provider| provider_filter.is_none_or(|requested| requested == provider))
        .collect();
    if provider_filter.is_some() && providers.is_empty() {
        return Err(ApiError::bad("此音源未启用搜索或当前账号不可使用"));
    }
    let mut cloud = stream::iter(providers.into_iter().map(|provider| {
        async move {
            let response = async {
                let epoch = crate::provider_session::start(s, &provider).await?;
                let response = s.plugin.call(&provider, "search", json!({"query":q,"limit":50})).await?;
                Ok::<_, ApiError>((epoch, response))
            }.await;
            (provider, response)
        }
    })).buffered(4);
    let mut notice = None;
    let mut seen = std::collections::HashSet::new();
    while let Some((provider, response)) = cloud.next().await {
        let (epoch, mut value) = match response {
            Ok(result) => result,
            Err(error) if provider_filter.is_some() => return Err(error),
            Err(_) => {
                notice = Some("部分音源暂时无法搜索，已保留其他结果");
                continue;
            }
        };
        if let Some(items) = value["items"].as_array_mut() { items.truncate(50); }
        match crate::plugin::remember_page(s, &provider, &value, epoch).await {
            Ok(previews) => tracks.extend(previews.into_iter().filter(|t| seen.insert(t.id.clone()))),
            Err(error) if provider_filter.is_some() => return Err(error),
            Err(_) => notice = Some("部分音源数据暂不可用，已保留其他结果"),
        }
    }
    tracks.reverse(); // Keep fresher previews when a persisted row has the same ID.
    seen.clear();
    tracks.retain(|t| seen.insert(t.id.clone()));
    tracks.reverse();
    let variants = tracks.clone();
    let items=if online_only || crate::accounts::scope::current().is_some_and(|(_,p)|p.is_some()){
        tracks
    }else{prefer_local(s,tracks).await?};
    let mut presented = crate::search_catalog::present(q, variants.into_iter().chain(items.iter().cloned()).collect(), notice);
    presented["total"] = json!(items.len());
    presented["items"] = serde_json::to_value(items).map_err(anyhow::Error::from)?;
    if online_only { presented["source"] = json!("online"); }
    crate::search_catalog::artwork(s,presented).await
}
pub async fn background(axum::extract::State(s):axum::extract::State<AppState>,a:crate::auth::Auth,axum::extract::Path(id):axum::extract::Path<String>,axum::extract::Query(q):axum::extract::Query<BackgroundOptions>)->ApiResult<axum::Json<Value>> {
    a.require("read")?;let track=crate::library::get_track(&s,id.clone()).await?;
    let mut value=metadata_for_track_refresh(&s,&track,q.refresh).await?;
    if q.refresh {if let Some(url)=value["track"]["cover_url"].as_str().filter(|v|v.starts_with("https://")) {
        let url=url.to_owned();let source=s.db.run(move|c|crate::media_assets::register(c,&url)).await?;
        if let Some(id)=source.strip_prefix("/api/v1/artwork/"){let _=crate::artwork_recovery::source(&s,id,true).await;}
    }}
    let existing = crate::catalog_cache::profile(&s, "track", &track.id).await?;
    if q.refresh || existing["updated_at"] == 0 {
        let mut automatic = json!({});
        collect_profile_fields(&mut automatic, &value);
        if q.refresh {
            let mut remaining = metadata_sources(&s, &track).await;
            remaining.retain(|id| value["source"] != *id);
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
            for provider in remaining {
                match tokio::time::timeout_at(deadline, provider_metadata(&s, &track, &provider, true)).await {
                    Ok(Ok(candidate)) => collect_profile_fields(&mut automatic, &candidate),
                    Ok(Err(_)) => {},
                    Err(_) => break,
                }
            }
        }
        if let Some(url)=track.cover_url.as_ref() {
            automatic["image_url"]=json!(url);
            automatic["_provenance"]["image_url"]=json!(track.source);
        }
        crate::catalog_cache::save(&s,"track",&track.id,automatic).await?;
    }
    let profile=crate::catalog_cache::profile(&s,"track",&track.id).await?;
    let mut background=value["background"].as_object().cloned().unwrap_or_default();
    if let Some(fields)=profile["profile"].as_object() {
        background.extend(fields.clone());
    }
    value["background"]=Value::Object(background);
    value["field_sources"]=profile["field_sources"].clone();
    value["provenance"]=profile["provenance"].clone();
    Ok(axum::Json(value))
}

fn collect_profile_fields(profile: &mut Value, result: &Value) {
    let Some(source) = result["source"].as_str().filter(|source| crate::connectors::valid_id(source)) else { return; };
    if result["matched"] != true { return; }
    for field in crate::catalog_cache::FIELDS {
        let value = if *field == "image_url" { result["track"]["cover_url"].as_str() }
            else { result["background"][*field].as_str() };
        let Some(value) = value.filter(|value| !value.trim().is_empty()) else { continue; };
        if profile.get(*field).is_none() {
            profile[*field] = json!(value);
            profile["_provenance"][*field] = json!(source);
        }
        let mut options = profile["_alternatives"][*field].as_array().cloned().unwrap_or_default();
        options.push(json!({"source":source,"value":value}));
        profile["_alternatives"][*field] = json!(options);
    }
    if profile.get("credits").is_none() && result["background"]["credits"].is_array() {
        profile["credits"] = result["background"]["credits"].clone();
        profile["_provenance"]["credits"] = json!(source);
    }
    if profile.get("album_description").is_none() {
        if let Some(description) = result["background"]["album_description"].as_str().filter(|text| !text.trim().is_empty()) {
            profile["album_description"] = json!(description);
            profile["_provenance"]["album_description"] = json!(source);
        }
    }
}

async fn metadata_sources(s: &AppState, track: &Track) -> Vec<String> {
    let mut sources = crate::connectors::ordered_metadata_providers(s).await;
    sources.retain(|id| crate::accounts::scope::online_allowed(id));
    if let Some(position) = sources.iter().position(|id| *id == track.source) {
        let own = sources.remove(position);
        sources.insert(0, own);
    }
    sources
}

async fn provider_metadata(s: &AppState, track: &Track, provider: &str, refresh: bool) -> ApiResult<Value> {
    let epoch = crate::provider_session::start(s, provider).await?;
    let value = s.plugin.call(provider, "metadata", json!({"track":track,"track_id":track.id,"refresh":refresh,"catalog_strict":true,"recording_fallback":true})).await?;
    crate::provider_session::validate(s, provider, epoch).await?;
    if value["source"] != provider { return Err(ApiError::bad("资料连接器返回的来源不匹配")); }
    let conflict = crate::music_identity::isrc(&track.provider_data)
        .zip(crate::music_identity::isrc(&value["track"]["provider_data"]))
        .is_some_and(|(a,b)| a != b);
    Ok(if conflict { json!({"source":provider,"matched":false}) } else { value })
}
#[derive(Default,serde::Deserialize)] pub struct BackgroundOptions {#[serde(default)] refresh:bool}
pub(crate) async fn metadata_for_track_refresh(s:&AppState,track:&Track,refresh:bool)->ApiResult<Value> {
    let cached=&track.provider_data["provider_metadata"];
    if !refresh && cached["matched"]==true
        && cached["source"].as_str().is_none_or(crate::accounts::scope::online_allowed) {
        return Ok(cached.clone());
    }
    let sources=metadata_sources(s,track).await;
    let mut last=Ok(json!({"matched":false}));
    let mut recording_only=None;
    for provider in sources {
        last=provider_metadata(s,track,&provider,refresh).await;
        if let Ok(value)=&last {
            if value["matched"]==true {
                if value["match_scope"]=="recording" { recording_only.get_or_insert_with(||value.clone()); }
                else { break; }
            }
        }
    }
    let value=if last.as_ref().is_ok_and(|value|value["matched"]==true&&value["match_scope"]!="recording") {
        last?
    } else if let Some(value)=recording_only {value} else {last?};
    if crate::metadata::save_track(s,track.id.clone(),value.clone()).await? {
        s.refresh_queue_metadata().await?;
        s.emit("library",json!({"reason":"provider_metadata"}));
    }
    Ok(value)
}
