//! Bounded source recovery. Never splice bytes without a strong, unchanged entity validator.
use crate::{catalog, error::{ApiError, ApiResult}, models::Track, state::AppState};
use axum::{body::Bytes, http::{header, StatusCode}};
use futures_util::{stream::BoxStream, StreamExt};
use serde_json::{json, Value};

pub fn strong_etag(response: &reqwest::Response) -> Option<String> {
    response.headers().get(header::ETAG)?.to_str().ok()
        .filter(|v|v.len()>=2&&v.starts_with('"')&&v.ends_with('"')).map(String::from)
}
pub fn content_range(value: &str) -> Option<(u64,u64,u64)> {
    let (bounds,total)=value.strip_prefix("bytes ")?.split_once('/')?;
    let (start,end)=bounds.split_once('-')?;
    let (start,end,total)=(start.parse().ok()?,end.parse().ok()?,total.parse().ok()?);
    (start<=end&&end<total).then_some((start,end,total))
}
fn expired(status: StatusCode) -> bool {
    matches!(status,StatusCode::UNAUTHORIZED|StatusCode::FORBIDDEN|StatusCode::NOT_FOUND|StatusCode::GONE)
}
async fn request(s:&AppState,resolved:&Value,range:Option<&str>,validator:Option<&str>,original:bool,priority:Option<&str>,memory:u64)->ApiResult<reqwest::Response> {
    let url=resolved["url"].as_str().ok_or_else(||ApiError::bad("音源未返回可播放地址"))?;
    let parsed=url::Url::parse(url).map_err(|_|ApiError::bad("音源地址无效"))?;
    if !["http","https"].contains(&parsed.scheme()){return Err(ApiError::bad("音源协议不支持"));}
    // Some plugins send headers only after staging and validating the whole original.
    let staging = original && range.is_none();
    let deferred = staging && resolved["original_priority"] == true;
    let local_stage = deferred && parsed.host_str().is_some_and(|host| matches!(host, "127.0.0.1" | "[::1]"));
    let client = if local_stage { &s.staged_original_http } else if staging { &s.original_http } else { &s.http };
    let mut req=client.get(parsed);
    if let Some(headers)=resolved["headers"].as_object(){for(k,v)in headers {if let Some(v)=v.as_str(){req=req.header(k,v);}}}
    if let Some(range)=range {req=req.header(header::RANGE,range);}
    if let Some(validator)=validator {req=req.header(header::IF_RANGE,validator);}
    if let Some(priority)=priority.filter(|_| deferred) {
        req=req.header("X-RMusic-Original-Priority",priority);
    }
    if local_stage && memory != 0 {
        req=req.header("X-RMusic-Memory-Stage",memory);
    }
    req.send().await.map_err(|error| {
        let code = if error.is_connect() || staging && error.is_request() && !error.is_timeout() {
            "upstream_connect_failed"
        } else {
            "upstream_failed"
        };
        ApiError(StatusCode::BAD_GATEWAY,code.into(),"音源连接失败，请稍后重试".into())
    })
}
pub(crate) async fn prepare_prefix(s:&AppState,resolved:&Value) {
    let Some(total)=resolved["expected_size"].as_u64().filter(|size|*size>0) else {return;};
    let end=total.min(64*1024)-1;
    let range=format!("bytes=0-{end}");
    let Ok(mut response)=request(s,resolved,Some(&range),None,false,None,0).await else {return;};
    let bounds=response.headers().get(header::CONTENT_RANGE).and_then(|v|v.to_str().ok()).and_then(content_range);
    if response.status()!=StatusCode::PARTIAL_CONTENT||bounds!=Some((0,end,total)){return;}
    let mut remaining=end+1;
    while remaining>0 {
        let Ok(Some(bytes))=response.chunk().await else {return;};
        let Some(left)=remaining.checked_sub(bytes.len() as u64) else {return;};
        remaining=left;
    }
}
#[allow(clippy::too_many_arguments)]
async fn request_with_refresh(s:&AppState,t:&Track,quality:&str,resolved:&mut Value,range:Option<&str>,validator:Option<&str>,original:bool,priority:Option<&str>,memory:u64)->ApiResult<reqwest::Response> {
    let initial_denied = match request(s,resolved,range,validator,original,priority,memory).await {
        Ok(response) if !expired(response.status()) => return Ok(response),
        Ok(response) => denied(response.status()),
        Err(error) if error.1=="upstream_connect_failed" => false,
        Err(error) => return Err(error),
    };
    *resolved=match catalog::refresh_quality(s,t,quality,resolved,original).await {
        Ok(source) => source,
        Err(error) => {
            if initial_denied { crate::plugin::upstream_denied(s, &t.source); }
            return Err(error);
        }
    };
    if original { require_cache_allowed(resolved)?; }
    let response = request(s,resolved,range,validator,original,priority,memory).await.map_err(|mut error| {
        if error.1=="upstream_connect_failed" { error.1="upstream_failed".into(); }
        error
    })?;
    if denied(response.status()) { crate::plugin::upstream_denied(s, &t.source); }
    Ok(response)
}
fn denied(status: StatusCode) -> bool {
    matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
}
pub async fn open(s:&AppState,t:&Track,quality:&str,range:Option<&str>)->ApiResult<(Value,reqwest::Response)> {
    let mut resolved = catalog::resolve_quality(s,t,quality).await?;
    let response = request_with_refresh(s,t,quality,&mut resolved,range,None,false,None,0).await?;
    observe_loudness(s, t, &resolved, &response);
    Ok((resolved,response))
}
pub(crate) async fn open_original(s:&AppState,t:&Track,quality:&str,priority:Option<&str>)->ApiResult<(Value,reqwest::Response,Option<crate::cache_budget::MemoryStage>)> {
    let mut resolved = catalog::resolve_original(s,t,quality).await?;
    require_cache_allowed(&resolved)?;
    let stage = if let Some(bytes) = resolved["memory_staging_bytes"].as_u64() {
        let _lock = s.cache_lock.lock().await;
        crate::cache_budget::memory_stage(s, bytes).await?
    } else { None };
    let memory = stage.as_ref().map_or(0, |stage| stage.bytes);
    let mut response=request_with_refresh(s,t,quality,&mut resolved,None,None,true,priority,memory).await?;
    if priority.is_none() &&
        matches!(response.status(), StatusCode::BAD_GATEWAY | StatusCode::SERVICE_UNAVAILABLE)
    {
        // Give a recovering provider a moment before admitting the current song.
        // Background and next-track requests retain their deferral behavior.
        drop(response);
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        response = request_with_refresh(s,t,quality,&mut resolved,None,None,true,priority,memory).await?;
    }
    observe_loudness(s, t, &resolved, &response);
    Ok((resolved,response,stage))
}

fn observe_loudness(s: &AppState, track: &Track, resolved: &Value, response: &reqwest::Response) {
    let Some(generation) = resolved["_loudness_generation"].as_i64() else { return; };
    if !response.status().is_success()
        || !response.url().host_str().is_some_and(|host| matches!(host, "127.0.0.1" | "[::1]"))
    {
        return;
    }
    let Some(lufs) = response.headers().get("X-RMusic-Integrated-Lufs")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|value| (-58.0..=6.0).contains(value)) else { return; };
    let Some(quality) = resolved["quality"].as_str() else { return; };
    let measurement = json!({"integrated_lufs":lufs,"quality":quality});
    if track.provider_data["provider_media_loudness"] == measurement
        && track.provider_data["source_audio"]["quality"] == quality
    {
        return;
    }
    let mut properties = resolved.clone();
    properties["verified"] = json!(true);
    let Some(observed) = crate::source_observation::evidence(&properties, "source_header") else { return; };
    let (state, id, source) = (s.clone(), track.id.clone(), track.source.clone());
    tokio::spawn(async move {
        let key = id.clone();
        let updated = state.db.run(move |c| {
            crate::provider_session::check(c, &source, generation)?;
            crate::source_observation::store(c, &key, &source, &observed)?;
            let value = measurement.to_string();
            Ok(c.execute("UPDATE tracks SET provider_data=json_set(provider_data,'$.provider_media_loudness',json(?2))
                WHERE id=?1 AND source=?3 AND COALESCE(json_extract(provider_data,'$.provider_media_loudness'),'')<>?2",
                rusqlite::params![key, value, source])? > 0)
        }).await;
        if let Ok(true) = updated {
            crate::loudness::publish_media_loudness(state, id).await;
        }
    });
}
fn require_cache_allowed(source: &Value) -> ApiResult<()> {
    if source["cache_allowed"] == true { return Ok(()); }
    Err(ApiError(StatusCode::UNPROCESSABLE_ENTITY, "source_not_cacheable".into(), "音源不允许保存完整缓存".into()))
}
struct SourceStream {
    s: AppState,
    track: Track,
    quality: String,
    resolved: Value,
    original: bool,
    input: BoxStream<'static,Result<Bytes,reqwest::Error>>,
    next: u64,
    end: u64,
    total: u64,
    validator: Option<String>,
    retries: u8,
    finished: bool,
}
impl SourceStream {
    async fn next_chunk(&mut self)->Option<Result<Bytes,std::io::Error>> {
        if self.finished||self.next>self.end {return None;}
        loop {
            match self.input.next().await {
                Some(Ok(bytes)) if bytes.is_empty()=>continue,
                Some(Ok(bytes)) if bytes.len() as u64<=self.end-self.next+1=>{
                    self.next+=bytes.len() as u64;return Some(Ok(bytes));
                }
                Some(Ok(_))=>return self.fail("音源返回了超出请求范围的数据"),
                Some(Err(_))|None=>{}
            }
            let Some(validator)=self.validator.clone() else{return self.fail("音源中断，缺少可靠的文件校验信息，无法续传");};
            let format=self.resolved["format"].clone();
            let quality=self.resolved["quality"].clone();
            let cache_allowed=self.resolved["cache_allowed"].as_bool()==Some(true);
            loop {
                if self.retries>=2 {return self.fail("音源中断，续传重试次数已用尽");}
                self.retries+=1;
                let range=format!("bytes={}-{}",self.next,self.end);
                let response=match request_with_refresh(&self.s,&self.track,&self.quality,&mut self.resolved,Some(&range),Some(&validator),self.original,None,0).await {
                    Ok(response)=>response,
                    Err(error) if error.1=="upstream_failed"=>continue,
                    Err(_)=>return self.fail("音源地址无法恢复，请稍后重试"),
                };
                let bounds=response.headers().get(header::CONTENT_RANGE).and_then(|v|v.to_str().ok()).and_then(content_range);
                if response.status()!=StatusCode::PARTIAL_CONTENT||strong_etag(&response).as_deref()!=Some(&validator)
                    ||bounds!=Some((self.next,self.end,self.total))
                    ||self.resolved["format"]!=format||self.resolved["quality"]!=quality
                    ||(cache_allowed&&self.resolved["cache_allowed"].as_bool()!=Some(true))
                    ||response.content_length().is_some_and(|n|n!=self.end-self.next+1) {
                    return self.fail("音源文件或续传范围发生变化，已停止拼接");
                }
                self.input=response.bytes_stream().boxed();break;
            }
        }
    }
    fn fail(&mut self,message:&str)->Option<Result<Bytes,std::io::Error>> {
        self.finished=true;Some(Err(std::io::Error::other(message)))
    }
}
#[allow(clippy::too_many_arguments)]
pub fn stream(s:AppState,track:Track,quality:String,resolved:Value,response:reqwest::Response,start:u64,end:u64,total:u64,original:bool)->BoxStream<'static,Result<Bytes,std::io::Error>> {
    let validator=strong_etag(&response);
    let state=SourceStream{s,track,quality,resolved,original,input:response.bytes_stream().boxed(),next:start,end,total,validator,retries:0,finished:false};
    futures_util::stream::unfold(state,|mut state|async move {let chunk=state.next_chunk().await?;Some((chunk,state))}).boxed()
}
