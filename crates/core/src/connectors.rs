//! Provider-independent capability and configuration access.
use crate::{auth::Auth,cache_policy::{self,PlaybackPolicy},error::{ApiError,ApiResult},state::AppState};
use axum::{extract::{Path,State},Json};
use rusqlite::params;
use serde_json::{json,Value};

pub fn valid_id(id:&str)->bool {!id.is_empty()&&id.len()<=64&&id.bytes().all(|c|c.is_ascii_alphanumeric()||b"_-".contains(&c))}
pub async fn manifest(s:&AppState,id:&str)->ApiResult<Value> {
    if !valid_id(id){return Err(ApiError::bad("音源标识无效"));}
    let path=s.config.plugin_dir.join(id).join("manifest.json");
    if tokio::fs::metadata(&path).await.map_err(|_|ApiError::missing())?.len()>64*1024{return Err(ApiError::bad("音源清单过大"));}
    let value:Value=serde_json::from_slice(&tokio::fs::read(path).await.map_err(anyhow::Error::from)?).map_err(anyhow::Error::from)?;
    if value["id"]!=id{return Err(ApiError::bad("音源清单身份不匹配"));}Ok(value)
}
pub async fn providers(s:&AppState,capability:&str)->Vec<String> {
    let Ok(mut dirs)=tokio::fs::read_dir(&s.config.plugin_dir).await else{return vec![];};let mut result=vec![];
    while let Ok(Some(dir))=dirs.next_entry().await {let id=dir.file_name().to_string_lossy().to_string();if let Ok(value)=manifest(s,&id).await {if value["capabilities"].as_array().is_some_and(|c|c.iter().any(|v|v==capability))&&crate::plugin::check_enabled(s,&id).await.is_ok(){result.push(id);}}}
    result.sort();result
}
pub async fn ordered_metadata_providers(s:&AppState)->Vec<String> {
 let enabled=providers(s,"metadata").await;let priority=s.setting("metadata_provider_priority",json!([])).await;
 let mut result=vec![];
 if let Some(ids)=priority.as_array(){for id in ids.iter().filter_map(Value::as_str){if enabled.iter().any(|p|p==id)&&!result.iter().any(|p|p==id){result.push(id.to_owned());}}}
 let legacy=s.setting("metadata_provider",Value::Null).await;
 if let Some(id)=legacy.as_str(){if enabled.iter().any(|p|p==id)&&!result.iter().any(|p|p==id){result.push(id.into());}}
 for id in enabled{if !result.contains(&id){result.push(id);}}result
}
pub async fn metadata_provider(s:&AppState,source:&str)->ApiResult<String> {
    let providers=ordered_metadata_providers(s).await;
    if providers.iter().any(|id|id==source){return Ok(source.into());}
    providers.first().cloned().ok_or_else(||ApiError::bad("尚无已启用的资料连接器"))
}
fn quality_option(manifest: &Value, requested: &str) -> Option<String> {
    let canonical = manifest["quality_aliases"][requested].as_str().unwrap_or(requested);
    manifest["quality_options"].as_array()?
        .iter().any(|item| item["id"] == canonical).then(|| canonical.into())
}

#[derive(Clone)]
pub(crate) struct CacheSelection {
    pub quality: String,
    pub suffixes: String,
    pub actual: Option<String>,
}

pub(crate) async fn cache_selection(s: &AppState, provider: &str, quality: &str) -> CacheSelection {
    let mut suffixes = vec![format!("-q{quality}\"")];
    let mut actual = None;
    if quality != "cached" {
        if let Ok(descriptor) = manifest(s, provider).await {
            if let Some(canonical) = quality_option(&descriptor, quality) {
                if canonical != quality { suffixes.push(format!("-q{canonical}\"")); }
                if let Some(aliases) = descriptor["quality_aliases"].as_object() {
                    suffixes.extend(aliases.iter().filter(|(alias, mapped)| alias.as_str() != quality
                        && valid_id(alias) && **mapped == canonical).map(|(alias, _)| format!("-q{alias}\"")));
                }
                actual = descriptor["quality_options"].as_array().into_iter().flatten()
                    .find(|option| option["id"] == canonical)
                    .and_then(|option| option["cache_actual_quality"].as_str()).filter(|id| valid_id(id)).map(str::to_owned);
            }
        }
    }
    CacheSelection { quality: quality.into(), suffixes: json!(suffixes).to_string(), actual }
}

pub async fn quality(s: &AppState, id: &str) -> String {
    let Ok(descriptor) = manifest(s, id).await else { return "best".into(); };
    let configured = s.setting(&format!("provider:{id}:quality"), Value::Null).await;
    if let Some(quality) = configured.as_str().and_then(|value| quality_option(&descriptor, value)) {
        return quality;
    }
    descriptor["quality_options"].as_array().and_then(|items| items.first())
        .and_then(|item| item["id"].as_str()).unwrap_or("best").into()
}
pub async fn get(State(s):State<AppState>,a:Auth,Path(id):Path<String>)->ApiResult<Json<Value>> {
    a.require("read")?;let manifest=manifest(&s,&id).await?;
    Ok(Json(json!({"quality":quality(&s,&id).await,"quality_options":manifest["quality_options"],"provider":id})))
}
pub async fn patch(State(s):State<AppState>,a:Auth,Path(id):Path<String>,Json(value):Json<Value>)->ApiResult<Json<Value>> {
    a.require("admin")?;let descriptor=manifest(&s,&id).await?;
    let quality = value["quality"].as_str().filter(|id|valid_id(id) && value.as_object().is_some_and(|v| v.len()==1))
        .and_then(|requested| quality_option(&descriptor, requested)).ok_or_else(||ApiError::bad("此音源未声明该音质选项"))?;
    let key=format!("provider:{id}:quality");let quality=json!(quality);let provider=id.clone();s.db.run(move|c|{let tx=c.transaction()?;
        tx.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![key,quality.to_string()])?;
        tx.execute("DELETE FROM jobs WHERE kind='loudness' AND status IN ('completed','unable','failed') AND cursor IN(SELECT id FROM tracks WHERE source=?1)",[&provider])?;
        tx.execute("UPDATE tracks SET provider_data=json_remove(provider_data,'$.integrated_lufs','$.analysis.loudness','$.provenance.integrated_lufs') WHERE source=?1 AND json_extract(provider_data,'$.provenance.integrated_lufs.source')='ffmpeg_loudnorm_ebu_r128' AND COALESCE(json_extract(provider_data,'$.integrated_lufs_source'),'')!='manual' AND json_type(provider_data,'$.manual_corrections.integrated_lufs') IS NULL",[provider])?;
        tx.commit()?;Ok(())}).await?;
    s.refresh_queue_metadata().await?;
    Ok(Json(json!({"saved":true,"apply":"next_playback"})))
}

pub async fn playback_policy(State(s): State<AppState>, a: Auth, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    a.require("read")?;
    let descriptor = manifest(&s, &id).await?;
    let policy = cache_policy::for_source(&s, &id).await;
    Ok(Json(json!({
        "provider": id,
        "policy": policy,
        "start": if policy == PlaybackPolicy::DownloadFirst {"download_first"} else {"stream"},
        "retention": cache_policy::retention(&s, &id).await,
        "options": descriptor["playback_policies"].as_array().map(Vec::as_slice).unwrap_or(&[]),
    })))
}

pub async fn set_playback_policy(State(s): State<AppState>, a: Auth, Path(id): Path<String>, Json(value): Json<Value>) -> ApiResult<Json<Value>> {
    a.require("admin")?;
    let descriptor = manifest(&s, &id).await?;
    let options = descriptor["playback_policies"].as_array().ok_or_else(|| ApiError::bad("此音源未声明播放策略"))?;
    let (policy, retention) = if value.as_object().is_some_and(|body| body.len()==2)
        && matches!(value["start"].as_str(), Some("stream" | "download_first")) {
        let retention = serde_json::from_value::<cache_policy::Retention>(value["retention"].clone())
            .map_err(|_| ApiError::bad("长期保留策略无效"))?;
        (PlaybackPolicy::for_settings(value["start"]=="download_first", retention), retention)
    } else {
        if value.as_object().is_none_or(|body| body.len()!=1) { return Err(ApiError::bad("播放策略无效")); }
        let policy = serde_json::from_value::<PlaybackPolicy>(value["policy"].clone())
            .map_err(|_| ApiError::bad("播放策略无效"))?;
        (policy, policy.retention())
    };
    let mode = serde_json::to_value(policy).map_err(anyhow::Error::from)?;
    if !options.contains(&mode) {
        return Err(ApiError::bad("此音源未声明该播放策略"));
    }
    let key = cache_policy::key(&id);
    let retention_key = cache_policy::retention_key(&id);
    let encoded = serde_json::to_string(&policy).map_err(anyhow::Error::from)?;
    s.db.run(move |db| {
        let tx = db.transaction()?;
        tx.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value WHERE value<>excluded.value",
            params![key, encoded])?;
        tx.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value WHERE value<>excluded.value",
            params![retention_key, serde_json::to_string(&retention)?])?;
        tx.commit()?;
        Ok(())
    }).await?;
    Ok(Json(json!({"provider":id,"policy":policy,"start":if policy==PlaybackPolicy::DownloadFirst{"download_first"}else{"stream"},
        "retention":retention,"apply":"next_request"})))
}

#[derive(Clone, Copy, serde::Deserialize)]
pub(crate) struct DownloadConcurrency {
    max: u8,
    default: u8,
}

impl DownloadConcurrency {
    pub(crate) fn from_manifest(manifest: &Value) -> Option<Self> {
        let options = serde_json::from_value::<Self>(manifest["original_download_concurrency"].clone()).ok()?;
        (options.max <= 16 && (1..=options.max).contains(&options.default)).then_some(options)
    }

    pub(crate) async fn configured(self, s: &AppState, id: &str) -> u8 {
        s.setting(&download_key(id), Value::Null).await.as_u64()
            .and_then(|value| u8::try_from(value).ok())
            .filter(|value| (1..=self.max).contains(value)).unwrap_or(self.default)
    }
}

fn download_key(id: &str) -> String {
    format!("provider:{id}:download_concurrency")
}

pub(crate) async fn original_downloads(s: &AppState, id: &str) -> Option<DownloadConcurrency> {
    DownloadConcurrency::from_manifest(&manifest(s, id).await.ok()?)
}

pub async fn download_concurrency(State(s): State<AppState>, a: Auth, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    a.require("admin")?;
    let options = original_downloads(&s, &id).await.ok_or_else(ApiError::missing)?;
    Ok(Json(json!({"provider":id,"concurrency":options.configured(&s, &id).await,"max":options.max})))
}

pub async fn set_download_concurrency(State(s): State<AppState>, a: Auth, Path(id): Path<String>, Json(value): Json<Value>) -> ApiResult<Json<Value>> {
    a.require("admin")?;
    let options = original_downloads(&s, &id).await.ok_or_else(ApiError::missing)?;
    let limit = value["concurrency"].as_u64()
        .filter(|limit| (1..=u64::from(options.max)).contains(limit))
        .filter(|_| value.as_object().is_some_and(|data| data.len() == 1))
        .ok_or_else(|| ApiError::bad("完整下载并发数超出音源声明的范围"))?;
    let key = download_key(&id);
    s.db.run(move |db| {
        db.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value WHERE value<>excluded.value",
            params![key, limit.to_string()])?;
        Ok(())
    }).await?;
    let prefix = format!("resolve:{id}:");
    s.resolved_sources.lock().await.retain(|key, _| !key.starts_with(&prefix));
    Ok(Json(json!({"provider":id,"concurrency":limit,"max":options.max})))
}
