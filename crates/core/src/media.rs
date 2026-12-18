use crate::{
    auth::{authenticate, Auth},
    cache_policy::{self, Retention},
    error::{ApiError, ApiResult},
    state::AppState,
};
use axum::{
    body::{Body, Bytes},
    extract::{Path, Query, State},
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use futures_util::{stream::BoxStream, FutureExt, StreamExt};
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;
use std::{collections::HashMap, sync::Mutex};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
#[derive(Deserialize, Default)]
pub struct TicketQuery {
    pub ticket: Option<String>,
}
pub async fn authorize(s: &AppState, h: &HeaderMap, q: &TicketQuery, scope: &str) -> ApiResult<Option<Auth>> {
    let mut principal=None;let mut admitted=false;
    if let Some(t)=q.ticket.as_deref(){if s.check_ticket(t,scope).await{admitted=true;let owner=s.tickets.lock().await.get(&crate::auth::hash(t)).and_then(|t|t.owner.clone());if let Some(owner)=owner{principal=Some(crate::auth::authenticate_hash(s,owner).await?);}}}
    if !admitted {let token=h.get(header::AUTHORIZATION).and_then(|v|v.to_str().ok()).and_then(|v|v.strip_prefix("Bearer ")).ok_or_else(ApiError::auth)?;let a=authenticate(s,token).await?;a.require("read")?;principal=Some(a);}
    if let Some(a)=principal.as_ref(){if let Some(p)=crate::accounts::policy(s,a).await?{if let Some(id)=scope.strip_prefix("media:").or_else(||scope.strip_prefix("embedded-pcm:")){crate::accounts::scope::track(s,&p,id).await?;}if let Some(id)=scope.strip_prefix("cover:"){crate::accounts::scope::artwork(s,&p,id,true).await?;}}}
    Ok(principal)
}

#[derive(Deserialize, Default)]
pub struct IssueTicket {
    zone: Option<String>,
    #[serde(default)]
    prepare: bool,
}

pub async fn ticket(
    State(s): State<AppState>,
    a: Auth,
    Path(id): Path<String>,
    Query(query): Query<IssueTicket>,
) -> ApiResult<Json<Value>> {
    a.require("read")?;
    let track=crate::library::get_track(&s, id.clone()).await?;
    let api_path=if let Some(zone_id)=query.zone {
        let zone=s.zones.read().await.get(&zone_id).cloned().ok_or_else(ApiError::missing)?;
        if !s.bridge_owners.read().await.get(&zone.endpoint_id).is_some_and(|owner|owner==&a.session_hash)
            || zone.track.as_ref().is_none_or(|current|current.id!=id) {
            return Err(ApiError::forbidden());
        }
        crate::render_media::path(&s,&zone,&track,Some(a.session_hash)).await?
    } else {
        if query.prepare {
            a.require("control")?;
            if track.source != "local" && cache_policy::download_first(&s, &track.source).await {
                if crate::accounts::scope::online_allowed(&track.source) {
                    crate::catalog_preview::promote(&s, std::slice::from_ref(&id)).await?;
                    let quality = crate::catalog::quality(&s, &track.source).await;
                    let cancel = tokio_util::sync::CancellationToken::new();
                    let _file = prepare_download(&s, track, &quality, &cancel, None).await?;
                } else if retain_complete(&s, &track, "cached").await?.is_none() {
                    return Err(authorized_cache_missing());
                }
            }
        }
        let token=s.ticket_for(format!("media:{id}"),86400,Some(a.session_hash)).await;
        let encoded:String=url::form_urlencoded::byte_serialize(id.as_bytes()).collect();
        format!("api/v1/media/{encoded}?ticket={token}")
    };
    Ok(Json(
        json!({"url":format!("{}/{api_path}",s.config.base_path),"api_path":api_path,"expires_at":chrono::Utc::now().timestamp()+86400}),
    ))
}
pub fn range(value: Option<&str>, total: u64) -> Result<(u64, u64, bool), ()> {
    if total == 0 {
        return Err(());
    }
    let Some(value) = value else {
        return Ok((0, total - 1, false));
    };
    let Some(v) = value.strip_prefix("bytes=") else {
        return Err(());
    };
    if v.contains(',') {
        return Err(());
    }
    let Some((start, end)) = v.split_once('-') else {
        return Err(());
    };
    if start.is_empty() {
        let length = end.parse::<u64>().map_err(|_| ())?;
        if length == 0 {
            return Err(());
        }
        return Ok((total.saturating_sub(length), total - 1, true));
    }
    let start = start.parse::<u64>().map_err(|_| ())?;
    let end = if end.is_empty() {
        total - 1
    } else {
        end.parse::<u64>().map_err(|_| ())?.min(total - 1)
    };
    if start >= total || end < start {
        return Err(());
    }
    Ok((start, end, true))
}
fn range_error(total: u64) -> Response {
    (
        StatusCode::RANGE_NOT_SATISFIABLE,
        [(header::CONTENT_RANGE, format!("bytes */{total}"))],
    )
        .into_response()
}
pub fn mime(format: &str) -> &'static str {
    match format.to_lowercase().as_str() {
        "flac" => "audio/flac",
        "mp3" => "audio/mpeg",
        "m4a" | "aac" | "alac" => "audio/mp4",
        "ogg" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "aiff" | "aif" => "audio/aiff",
        _ => "application/octet-stream",
    }
}
pub async fn media(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<TicketQuery>,
    h: HeaderMap,
    method: Method,
) -> ApiResult<Response> {
    let principal=authorize(&s, &h, &q, &format!("media:{id}")).await?;
    let track = crate::library::get_track(&s, id.clone()).await?;
    if method == Method::GET { crate::catalog_preview::promote(&s, std::slice::from_ref(&id)).await?; }
    let requested = h
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(String::from);
    let cached_only=if let Some(a)=principal.as_ref(){crate::accounts::policy(&s,a).await?.is_some_and(|p|!p.providers.contains(&track.source))}else{false};
    let quality=if cached_only{"cached".into()}else{crate::catalog::quality(&s,&track.source).await};
    if track.source != "local" {
        let cache_id = original_track_id(&track);
        let lookup = crate::connectors::cache_selection(&s, &track.source, &quality).await;
        let archive_provider = (!cached_only && !crate::traffic::background()).then_some(track.source.as_str());
        if let Some(response) = cached_source(&s, cache_id, requested.as_deref(), &h, &method, &lookup, archive_provider).await? {
            return Ok(response);
        }
        if cached_only { return Err(authorized_cache_missing()); }
        if cache_policy::download_first(&s, &track.source).await {
            let cancel = tokio_util::sync::CancellationToken::new();
            let cache_id = cache_id.to_owned();
            let _cached = prepare_download(&s, track, &quality, &cancel, None).await?;
            return cached_source(&s, &cache_id, requested.as_deref(), &h, &method, &lookup, None)
                .await?.ok_or_else(|| download_failed("完整缓存文件已不可用"));
        }
    }
    if track.source == "local" {
        let tid = id.clone();
        let path=crate::library::local_path(&s,tid).await?;
        let mut f = tokio::fs::File::open(&path)
            .await
            .map_err(|_| ApiError::missing())?;
        let m = f.metadata().await.map_err(anyhow::Error::from)?;
        let total = m.len();
        let etag = format!(
            "\"{}-{}\"",
            total,
            m.modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|t| t.as_nanos())
                .unwrap_or(0)
        );
        if h.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(&etag)
            && requested.is_none()
        {
            return Ok(StatusCode::NOT_MODIFIED.into_response());
        }
        let request = if h
            .get(header::IF_RANGE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v != etag)
        {
            None
        } else {
            requested.as_deref()
        };
        let Ok((start, end, partial)) = range(request, total) else {
            return Ok(range_error(total));
        };
        f.seek(std::io::SeekFrom::Start(start))
            .await
            .map_err(anyhow::Error::from)?;
        let guard=retain_path(&s,&path).await?;
        let input=tokio_util::io::ReaderStream::with_capacity(f.take(end-start+1),64*1024);
        let stream=futures_util::stream::unfold((input,guard),|(mut input,guard)|async move{input.next().await.map(|chunk|(chunk,(input,guard)))}).boxed();
        return serve(&track.format, total, start, end, partial, etag, stream, method);
    }
    remote(s,track,quality,requested,method).await
}
async fn remote(s:AppState,track:crate::models::Track,quality:String,requested:Option<String>,method:Method)->ApiResult<Response> {
    let key = format!("{}:{quality}", track.id);
    let background = crate::traffic::background();
    let source = {
        let _permit = s.traffic.song(&key, background).await;
        crate::source_stream::open(&s,&track,&quality,requested.as_deref()).await?
    };
    remote_response(s, track, quality, requested, method, source).await
}

pub(crate) async fn remote_response(
    s: AppState, track: crate::models::Track, quality: String, requested: Option<String>, method: Method,
    (resolved, upstream): (Value, reqwest::Response),
) -> ApiResult<Response> {
    let id = track.id.clone();
    let key = format!("{id}:{quality}");
    let background = crate::traffic::background();
    if upstream.status() == StatusCode::RANGE_NOT_SATISFIABLE {
        return Ok(StatusCode::RANGE_NOT_SATISFIABLE.into_response());
    }
    if !upstream.status().is_success() {
        return Err(ApiError(
            StatusCode::BAD_GATEWAY,
            "upstream_denied".into(),
            "音源未授权或播放地址已过期".into(),
        ));
    }
    let contentrange = upstream
        .headers()
        .get(header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .map(String::from);
    let total = contentrange
        .as_deref()
        .and_then(|v| v.rsplit('/').next()?.parse::<u64>().ok())
        .or(upstream.content_length())
        .or(resolved["expected_size"].as_u64())
        .ok_or_else(|| ApiError::bad("音源没有返回长度，无法验证缓存完整性"))?;
    let partial = upstream.status() == StatusCode::PARTIAL_CONTENT;
    let (start, end) = if partial {
        let (start,end,range_total) = contentrange.as_deref().and_then(crate::source_stream::content_range)
            .ok_or_else(||ApiError::bad("音源 Range 响应无效"))?;
        if range_total!=total||upstream.content_length().is_some_and(|n|n!=end-start+1){return Err(ApiError::bad("音源 Range 长度不一致"));}
        (start,end)
    } else {
        if requested
            .as_deref()
            .is_some_and(|r| !r.starts_with("bytes=0-"))
        {
            return Err(ApiError::bad("该音源暂不支持定位"));
        }
        if total==0{return Err(ApiError::bad("音源返回空文件"));}
        (0, total-1)
    };
    let format = resolved["format"]
        .as_str()
        .unwrap_or(&track.format)
        .to_string();
    // The playback entity stays separate from the original-file download.
    let entity=crate::source_stream::strong_etag(&upstream).map(|v|crate::auth::hash(&v))
        .unwrap_or_else(||uuid::Uuid::new_v4().to_string());
    let etag = format!("\"stream-{id}-{total}-{format}-e{entity}-q{quality}\"");
    let cache_allowed=resolved["cache_allowed"].as_bool().unwrap_or(false);
    let stream_all = !background && method == Method::GET && archives_on_playback(&s, &track.source).await;
    let original = original_track_id(&track).to_owned();
    let provider = track.source.clone();
    let separate = stream_all && crate::catalog::separate_playback(&s, &track.source).await;
    let complete_source = cache_allowed && !separate && start == 0 && end == total - 1
        && resolved["expected_size"].as_u64().is_none_or(|size| size == total);
    let staging = (stream_all && complete_source).then(|| Original::new(
        original.clone(), format.clone(), total, &entity, &quality, &resolved,
    ));
    let input = crate::source_stream::stream(s.clone(),track,quality.clone(),resolved,upstream,start,end,total,false);
    let mut stream = if method == Method::HEAD { input } else {
        let transfer = PlaybackTransfer { traffic: s.traffic.clone(), key, background };
        managed_stream(&s, &id, end - start + 1, input, Some(transfer)).await
    };
    if let Some(staging) = staging {
        stream = tee_playback_cache(&s, staging, provider, quality, stream);
    } else if separate {
        // The original of a separate playback source has its own permission and URL.
        tokio::spawn(schedule_missing_stream_cache(s, original, provider, quality));
    } else if stream_all && cache_allowed {
        let fallback = StreamCacheFallback { s, track: original, provider, quality };
        stream = futures_util::stream::unfold((stream, fallback), |(mut stream, fallback)| async move {
            stream.next().await.map(|chunk| (chunk, (stream, fallback)))
        }).boxed();
    }
    serve(&format, total, start, end, partial, etag, stream, method)
}
#[allow(clippy::too_many_arguments)]
fn serve(
    format: &str,
    total: u64,
    start: u64,
    end: u64,
    partial: bool,
    etag: String,
    stream: BoxStream<'static, Result<Bytes, std::io::Error>>,
    method: Method,
) -> ApiResult<Response> {
    let body = if method == Method::HEAD { Body::empty() } else { Body::from_stream(stream) };
    let mut r = Response::builder()
        .status(if partial {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        })
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_TYPE, mime(format))
        .header(header::CONTENT_LENGTH, end - start + 1)
        .header(header::ETAG, etag)
        .header(header::CACHE_CONTROL, "private, no-store")
        .header("X-Content-Type-Options", "nosniff");
    if partial {
        r = r.header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{end}/{total}"),
        );
    }
    Ok(r.body(body).map_err(anyhow::Error::from)?)
}
pub(crate) struct Active {
    s: AppState,
    id: String,
}
const PLAYBACK_FRAME_BYTES: usize = 64 * 1024;
const PLAYBACK_READ_AHEAD: u64 = 4 * 1024 * 1024;
const ORPHAN_IDLE: std::time::Duration = std::time::Duration::from_secs(30);

type PlaybackStream = BoxStream<'static, Result<Bytes, std::io::Error>>;

pub(crate) struct PlaybackTransfer {
    traffic: std::sync::Arc<crate::traffic::Traffic>,
    key: String,
    background: bool,
}

impl PlaybackTransfer {
    async fn admit(transfer: Option<&Self>) -> Option<crate::traffic::Song> {
        if let Some(transfer) = transfer {
            return Some(transfer.traffic.song(&transfer.key, transfer.background).await);
        }
        None
    }
}

#[derive(Default)]
pub(crate) struct PlaybackBuffers(Mutex<HashMap<uuid::Uuid, PlaybackBuffer>>);

struct PlaybackBuffer {
    track: String,
    zones: Vec<(String, Option<String>)>,
    cancel: tokio_util::sync::CancellationToken,
    input: PlaybackStream,
    _memory: Option<std::sync::Arc<crate::resources::Permit>>,
    last_read: tokio::time::Instant,
}

impl Drop for PlaybackBuffer {
    fn drop(&mut self) { self.cancel.cancel(); }
}

struct PlaybackLease {
    id: uuid::Uuid,
    buffers: std::sync::Arc<PlaybackBuffers>,
}

impl Drop for PlaybackLease {
    fn drop(&mut self) { self.buffers.0.lock().unwrap().remove(&self.id); }
}

impl PlaybackBuffers {
    pub(crate) fn is_empty(&self) -> bool { self.0.lock().unwrap().is_empty() }

    pub(crate) fn discard_inactive(&self, zones: &HashMap<String, crate::models::Zone>) {
        self.0.lock().unwrap().retain(|_, buffer| if buffer.zones.is_empty() {
            buffer.last_read.elapsed() < ORPHAN_IDLE
        } else {
            buffer.zones.iter().any(|(id, playback)| zones.get(id).is_some_and(|zone|
                zone.status == "playing" && zone.playback_id == *playback
                    && zone.track.as_ref().is_some_and(|track| track.id == buffer.track)))
        });
    }
}

pub(crate) async fn managed_stream(s: &AppState, track: &str, length: u64, input: PlaybackStream,
    transfer: Option<PlaybackTransfer>,
) -> PlaybackStream {
    let limit = crate::resources::limit(s).await;
    let frame = length.min(PLAYBACK_FRAME_BYTES as u64).max(1) as usize;
    let slots = length.min(PLAYBACK_READ_AHEAD).div_ceil(frame as u64).max(1) as usize;
    let memory = s.resources.memory((slots * frame) as u64, limit).map(|permit| (slots, permit))
        .or_else(|| s.resources.memory(frame as u64, limit).map(|permit| (1, permit)));
    let zones = s.zones.read().await;
    let attached: Vec<_> = zones.values().filter(|zone| zone.status == "playing"
        && zone.track.as_ref().is_some_and(|item| item.id == track))
        .map(|zone| (zone.id.clone(), zone.playback_id.clone())).collect();
    let id = uuid::Uuid::new_v4();
    let cancel = tokio_util::sync::CancellationToken::new();
    let buffers = s.playback_buffers.clone();
    let (input, permit) = if let Some((slots, permit)) = memory {
        let permit = std::sync::Arc::new(permit);
        let input = read_ahead(input, frame, slots, length, cancel.clone(), permit.clone(), transfer);
        (input, Some(permit))
    } else {
        // The registered stream remains cancellable without allocating an optional buffer.
        let stream = futures_util::stream::unfold((input, transfer), |(mut input, transfer)| async move {
            let _song = PlaybackTransfer::admit(transfer.as_ref()).await;
            let chunk = input.next().await?;
            Some((chunk, (input, transfer)))
        }).boxed();
        (stream, None)
    };
    let orphan = attached.is_empty();
    buffers.0.lock().unwrap().insert(id, PlaybackBuffer {
        track: track.to_owned(), zones: attached, cancel: cancel.clone(), input, _memory: permit,
        last_read: tokio::time::Instant::now(),
    });
    drop(zones);
    if orphan {
        tokio::spawn(expire_orphan(std::sync::Arc::downgrade(&buffers), id, cancel.clone()));
    }
    let lease = PlaybackLease { id, buffers };
    futures_util::stream::unfold(Some((lease, cancel, length)), |state| async move {
        let (lease, cancel, remaining) = state?;
        let read = std::future::poll_fn(|cx| {
            let mut buffers = lease.buffers.0.lock().unwrap();
            match buffers.get_mut(&lease.id) {
                Some(buffer) => {
                    let read = buffer.input.as_mut().poll_next(cx);
                    if matches!(read, std::task::Poll::Ready(Some(Ok(_)))) {
                        buffer.last_read = tokio::time::Instant::now();
                    }
                    read
                }
                None => std::task::Poll::Ready(None),
            }
        });
        let chunk = tokio::select! {
            biased;
            _ = cancel.cancelled() => return None,
            chunk = read => chunk?,
        };
        let next = match &chunk {
            Ok(bytes) if (bytes.len() as u64) < remaining => Some((lease, cancel, remaining - bytes.len() as u64)),
            _ => None,
        };
        Some((chunk, next))
    }).boxed()
}

fn read_ahead(input: PlaybackStream, frame: usize, slots: usize, mut remaining: u64,
    cancel: tokio_util::sync::CancellationToken, permit: std::sync::Arc<crate::resources::Permit>,
    transfer: Option<PlaybackTransfer>,
) -> PlaybackStream {
    let (tx, rx) = tokio::sync::mpsc::channel(slots);
    tokio::spawn(async move {
        let _permit = permit;
        let reader = tokio_util::io::StreamReader::new(input);
        let mut input = tokio_util::io::ReaderStream::with_capacity(reader, frame);
        while remaining > 0 {
            // Reserve the slot before allocating/reading its block, including while the socket waits.
            let more = tokio::select! {
                biased;
                _ = cancel.cancelled() => return,
                more = async {
                    let Ok(slot) = tx.reserve().await else { return false; };
                    let _song = PlaybackTransfer::admit(transfer.as_ref()).await;
                    let Some(chunk) = input.next().await else { return false; };
                    let mut send = |slot: tokio::sync::mpsc::Permit<'_, Result<Bytes, std::io::Error>>, chunk: Result<Bytes, std::io::Error>| {
                        remaining = chunk.as_ref().map_or(0, |bytes| remaining.saturating_sub(bytes.len() as u64));
                        slot.send(chunk);
                        remaining > 0
                    };
                    if !send(slot, chunk) { return false; }
                    // Batch ready frames without keeping the slot while waiting for downstream space.
                    for _ in 1..4 {
                        let Ok(slot) = tx.try_reserve() else { break; };
                        match input.next().now_or_never() {
                            Some(Some(chunk)) => if !send(slot, chunk) { return false; },
                            Some(None) => return false,
                            None => break,
                        }
                    }
                    true
                } => more,
            };
            if !more { return; }
        }
    });
    futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|bytes| (bytes, rx))
    }).boxed()
}

async fn expire_orphan(buffers: std::sync::Weak<PlaybackBuffers>, id: uuid::Uuid,
    cancel: tokio_util::sync::CancellationToken,
) {
    loop {
        let deadline = {
            let Some(buffers) = buffers.upgrade() else { return; };
            let mut entries = buffers.0.lock().unwrap();
            let Some(entry) = entries.get(&id) else { return; };
            let deadline = entry.last_read + ORPHAN_IDLE;
            if deadline <= tokio::time::Instant::now() {
                entries.remove(&id);
                return;
            }
            deadline
        };
        tokio::select! {
            _ = cancel.cancelled() => return,
            _ = tokio::time::sleep_until(deadline) => {},
        }
    }
}

pub(crate) async fn flush_buffers(s: &AppState) -> anyhow::Result<()> {
    s.playback_buffers.0.lock().unwrap().clear();
    Ok(())
}

pub(crate) const COMPLETE_CACHE_QUERY:&str="SELECT id,path,format,total_size,etag,content_etag FROM cache_entries
    WHERE track_id=?1 AND complete=1 AND (?3='cached' OR (?3='best' AND COALESCE(etag,'') NOT LIKE '%-q%\"')
      OR EXISTS(SELECT 1 FROM json_each(?2) WHERE substr(etag,-length(value))=value)
      OR (?4 IS NOT NULL AND EXISTS(SELECT 1 FROM cache_quality q WHERE q.cache_id=cache_entries.id
          AND json_extract(q.data,'$.quality')=?4 AND COALESCE(json_extract(q.data,'$.enhanced'),0)=0)))
    ORDER BY size DESC LIMIT 1";
struct CachedFile {
    id: String,
    file: tokio::fs::File,
    format: String,
    total: u64,
    etag: Option<String>,
    archived: bool,
}

fn original_track_id(track: &crate::models::Track) -> &str {
    track.provider_data["cached_from"]["track_id"].as_str().unwrap_or(&track.id)
}

async fn complete_file(s: &AppState, track: &str, selection: &crate::connectors::CacheSelection) -> ApiResult<Option<CachedFile>> {
    let track = track.to_owned();
    let selection = selection.clone();
    let cached = s.db.read(move |c| Ok(c.query_row(COMPLETE_CACHE_QUERY, params![track, selection.suffixes, selection.quality, selection.actual], |r| {
        Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,
            r.get::<_,i64>(3)? as u64,r.get::<_,Option<String>>(4)?,r.get::<_,Option<String>>(5)?))
    }).optional()?)).await?;
    let Some((id, path, format, total, etag, content_etag)) = cached else { return Ok(None); };
    if let Some((file, _)) = open_complete(&path, total).await {
        let archived = content_etag.is_some();
        return Ok(Some(CachedFile { id, file, format, total, etag: content_etag.or(etag), archived }));
    }
    if content_etag.is_some() { return Ok(None); }
    let key = id.clone();
    let ready = s.db.read(move |c| Ok(c.query_row(
        "SELECT path,size FROM cache_exports WHERE cache_id=?1 AND status='ready' AND finalize_single=1",
        [key], |row| Ok((row.get::<_,String>(0)?,row.get::<_,i64>(1)?)),
    ).optional()?)).await?;
    let Some((path, total)) = ready else { return Ok(None); };
    let root = s.portable_dir().await;
    if std::path::Path::new(&path).parent() != Some(root.join(&id).as_path())
        || crate::cache_budget::split(s).await? && !root.join(crate::cache_budget::ARCHIVE_MARKER).is_file() {
        return Ok(None);
    }
    let total = total as u64;
    let Some((file, info)) = open_complete(&path, total).await else { return Ok(None); };
    let modified = info.modified().ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |age| age.as_nanos());
    s.cache_exports_wake.notify_one();
    Ok(Some(CachedFile { etag: Some(format!("\"prepared-{id}-{total}-{modified}\"")),
        id, file, format, total, archived: true }))
}

async fn open_complete(path: &str, total: u64) -> Option<(tokio::fs::File, std::fs::Metadata)> {
    let file = tokio::fs::File::open(path).await.ok()?;
    let info = file.metadata().await.ok()?;
    (info.is_file() && total > 0 && info.len() == total).then_some((file, info))
}

pub(crate) async fn retain_complete(s: &AppState, track: &crate::models::Track, quality: &str) -> ApiResult<Option<Active>> {
    let selection = crate::connectors::cache_selection(s, &track.source, quality).await;
    retain_selection(s, original_track_id(track), &selection).await
}

pub(crate) async fn retain_for_playback(
    s: &AppState, track: &crate::models::Track, quality: &str, cache_only: bool,
) -> ApiResult<Option<Active>> {
    let cached = retain_complete(s, track, quality).await?;
    if let Some(cached) = &cached {
        if !cache_only && archives_on_playback(s, &track.source).await {
            enqueue_playback_archive(s, &cached.id).await?;
        }
    }
    Ok(cached)
}

async fn archives_on_playback(s: &AppState, source: &str) -> bool {
    cache_policy::enabled(s).await && cache_policy::retention(s, source).await == Retention::Always
}

async fn enqueue_playback_archive(s: &AppState, id: &str) -> anyhow::Result<()> {
    if crate::cache_budget::split(s).await? {
        let id = id.to_owned();
        s.db.run(move |c| Ok(crate::cache_entries::enqueue_archive(c, &id)?)).await?;
        s.cache_exports_wake.notify_one();
    }
    Ok(())
}

async fn retain_selection(s: &AppState, track: &str, selection: &crate::connectors::CacheSelection) -> ApiResult<Option<Active>> {
    let _lock = s.cache_lock.lock().await;
    let Some(file) = complete_file(s, track, selection).await? else { return Ok(None); };
    Ok(Some(activate(s, file.id).await))
}

async fn activate(s: &AppState, id: String) -> Active {
    *s.cache_active.lock().await.entry(id.clone()).or_default() += 1;
    Active { s: s.clone(), id }
}

async fn cached_source(s:&AppState,track_id:&str,requested:Option<&str>,headers:&HeaderMap,method:&Method,selection:&crate::connectors::CacheSelection,archive_provider:Option<&str>)->ApiResult<Option<Response>> {
    let _lock = s.cache_lock.lock().await;
    let Some(CachedFile { id, mut file, format, total, etag, archived }) = complete_file(s, track_id, selection).await? else { return Ok(None); };
    if requested.is_none()&&etag.as_deref().is_some_and(|etag|headers.get(header::IF_NONE_MATCH).and_then(|v|v.to_str().ok())==Some(etag)){return Ok(Some(StatusCode::NOT_MODIFIED.into_response()));}
    let requested=if headers.get(header::IF_RANGE).and_then(|v|v.to_str().ok()).is_some_and(|value|Some(value)!=etag.as_deref()){None}else{requested};
    let Ok((start,end,partial))=range(requested,total)else{return Ok(Some(range_error(total)));};file.seek(std::io::SeekFrom::Start(start)).await.map_err(anyhow::Error::from)?;
    let guard=activate(s,id.clone()).await;let input=tokio_util::io::ReaderStream::with_capacity(file.take(end-start+1),64*1024);
    let stream=futures_util::stream::unfold((input,guard),|(mut input,guard)|async move{input.next().await.map(|chunk|(chunk,(input,guard)))}).boxed();
    if *method == Method::GET && !archived {
        if let Some(provider) = archive_provider {
            if archives_on_playback(s, provider).await {
                enqueue_playback_archive(s, &id).await?;
            }
        }
    }
    if *method != Method::HEAD {
        s.db.run(move |c| {
            c.execute("UPDATE cache_entries SET last_access=unixepoch() WHERE id=?1 AND last_access<=unixepoch()-60", [id])?;
            Ok(())
        }).await?;
    }
    let mut response=serve(&format,total,start,end,partial,etag.unwrap_or_default(),stream,method.clone())?;response.headers_mut().insert("X-RMusic-Cache","complete".parse().unwrap());Ok(Some(response))
}
pub(crate) async fn retain_path(s:&AppState,path:&str)->anyhow::Result<Option<Active>> {
    let _lock=s.cache_lock.lock().await;let path=path.to_owned();
    let id=s.db.run(move|c|Ok(c.query_row("SELECT id FROM cache_entries WHERE path=?1 AND complete=1",[path],|r|r.get::<_,String>(0)).optional()?)).await?;
    if let Some(id)=id{Ok(Some(activate(s,id).await))}else{Ok(None)}
}
impl Drop for Active {
    fn drop(&mut self) {
        let s = self.s.clone();
        let id = self.id.clone();
        tokio::spawn(async move {
            let mut a = s.cache_active.lock().await;
            if let Some(n) = a.get_mut(&id) {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    a.remove(&id);drop(a);
                    let finalize = s.db.run(move |c| {
                        c.execute("UPDATE cache_entries SET allocated_size=0 WHERE id=?1 AND complete=0 AND size=0",[&id])?;
                        Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM cache_exports WHERE cache_id=?1 AND finalize_single=1)",
                            [id], |r| r.get::<_, bool>(0))?)
                    }).await.unwrap_or(false);
                    if finalize { s.cache_exports_wake.notify_one(); }
                }
            }
        });
    }
}
const WRITE_BLOCK: usize = 1024 * 1024;

struct Temporary { path: std::path::PathBuf }
impl Drop for Temporary {
    fn drop(&mut self) { let _ = std::fs::remove_file(&self.path); }
}

pub(crate) async fn cleanup_incoming(s: &AppState) -> anyhow::Result<()> {
    let _lock = s.cache_lock.lock().await;
    anyhow::ensure!(s.cache_active.lock().await.is_empty(), "当前有缓存正在使用，稍后再回收");
    let root = s.cache_dir().await;
    let entries = s.db.read(|c| {
        Ok(c.prepare("SELECT id,path FROM cache_entries e WHERE complete=0
            AND NOT EXISTS(SELECT 1 FROM cache_exports x WHERE x.cache_id=e.id)
            AND NOT EXISTS(SELECT 1 FROM tracks t WHERE t.source='local' AND t.cached_from_present=1 AND t.path=e.path)
            AND NOT EXISTS(SELECT 1 FROM file_bin b WHERE b.cache_id=e.id AND b.status IN ('planned','trashed','restoring'))")?
            .query_map([], |r| Ok((r.get::<_,String>(0)?, r.get::<_,String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }).await?;
    let missing_volatile = s.db.read(|c| Ok(c.prepare("SELECT id,path FROM cache_entries e WHERE volatile=1 AND complete=1
        AND NOT EXISTS(SELECT 1 FROM cache_exports x WHERE x.cache_id=e.id AND x.status='ready' AND x.finalize_single=1)")?
        .query_map([], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?)).await?;
    for (id, path) in missing_volatile {
        if !tokio::fs::metadata(&path).await.is_ok_and(|meta| meta.is_file()) {
            s.db.run(move |c| {
                let tx=c.transaction()?;
                crate::cache_policy::defer_archive(&tx,&id)?;
                tx.execute("DELETE FROM cache_entries WHERE id=?1 AND volatile=1", [id])?;
                tx.commit()?;
                Ok(())
            }).await?;
        }
    }
    let mut roots = std::collections::HashSet::from([root.clone()]);
    roots.extend(s.memory_cache_directory.clone());
    for (id, path) in entries {
        let path = std::path::PathBuf::from(path);
        if let Some(parent) = path.parent().filter(|parent| parent.is_absolute()) {
            if path.file_name().is_some_and(|name| name == id.as_str()) {
                roots.insert(parent.to_owned());
                remove_staging(&path).await?;
            } else if parent == root {
                remove_staging(&path).await?;
            }
        }
        s.db.run(move |c| { c.execute("DELETE FROM cache_entries WHERE id=?1 AND complete=0", [id])?; Ok(()) }).await?;
    }
    for root in roots {
        let mut files = match tokio::fs::read_dir(root).await {
            Ok(files) => files,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        while let Some(file) = files.next_entry().await? {
            let name = file.file_name();
            let name = name.to_string_lossy();
            if file.file_type().await?.is_file() && (name.strip_suffix(".partial").is_some_and(|id| id.len()==64 && id.bytes().all(|b| b.is_ascii_hexdigit()))
                || name.strip_prefix(".rmusic-incoming-").is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())) {
                remove_staging(&file.path()).await?;
            }
        }
    }
    Ok(())
}

async fn remove_staging(path: &std::path::Path) -> anyhow::Result<()> {
    match tokio::fs::remove_file(path).await {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

pub(crate) async fn fill_cache(s:&AppState,job:&str,payload:&Value)->anyhow::Result<bool> {
    if !crate::cache_policy::enabled(s).await {crate::cache_policy::pause(s,job,"Core 音频缓存已关闭，未拉取音源").await?;return Ok(false);}
    let track=crate::library::get_track(s,payload["track_id"].as_str().unwrap_or("").into()).await.map_err(|e|anyhow::anyhow!(e.2))?;
    if !crate::cache_policy::guard_fill(s,job,payload).await? {return Ok(false);}
    if track.source=="local"{return Ok(true);}
    let listened = payload["origin"] == "listened";
    let stream_all = payload["origin"] == "stream_all";
    let policy = cache_policy::retention(s, &track.source).await;
    if listened && policy != Retention::AfterListening || stream_all && policy != Retention::Always
        || payload["origin"] == "playback" {
        return Ok(true);
    }
    if (listened || payload["upgrade"] == true) && crate::catalog::separate_playback(s, &track.source).await {
        let supports_original = crate::connectors::manifest(s, &track.source).await.is_ok_and(|manifest|
            manifest["capabilities"].as_array().is_some_and(|caps| caps.iter().any(|cap| cap == "original_cache")));
        if !supports_original { return Ok(true); }
    }
    let Some(_fill) = s.resources.job(&format!("cache-fill:{}", track.id)) else { return Ok(false); };
    let manual = matches!(payload["origin"].as_str(), Some("manual" | "repair"));
    let quality=if listened { crate::catalog::quality(s, &track.source).await } else { payload["quality"].as_str().unwrap_or("best").to_owned() };
    if payload["upgrade"] != true {
        let selection = crate::connectors::cache_selection(s, &track.source, &quality).await;
        let _lock = s.cache_lock.lock().await;
        if let Some(file) = complete_file(s, &track.id, &selection).await.map_err(|e| anyhow::anyhow!(e.2))? {
            if manual { crate::cache_entries::retain_manual(s, &file.id).await?; }
            else if crate::cache_budget::split(s).await? {
                let id = file.id;
                s.db.run(move |c| Ok(crate::cache_entries::enqueue_archive(c, &id)?)).await?;
                s.cache_exports_wake.notify_one();
            }
            return Ok(true);
        }
    }
    if payload["upgrade"]==true{
        let resolved=crate::catalog::resolve_original(s,&track,&quality).await.map_err(|e|anyhow::anyhow!(e.2))?;
        let Some(candidate)=rmusic_audio::probe::verified_pcm(&resolved)else{return Ok(true);};if resolved["enhanced"]==true||resolved["upscaled"]==true{return Ok(true);}
        let recording=track.recording_id.clone();let channel=candidate.channels as u32;
        let best=s.db.run(move|c|{let rows=c.prepare("SELECT * FROM tracks WHERE source='local' AND available=1 AND recording_id=?1 AND channels=?2 AND json_type(provider_data,'$.cached_from.cache_id')='text'")?.query_map(params![recording,channel],crate::models::Track::from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;Ok(rows.into_iter().map(|t|rmusic_audio::probe::quality_rank(&t.format,t.sample_rate,u16::try_from(t.bit_depth).unwrap_or(0),t.bitrate)).max().unwrap_or(0))}).await?;
        if candidate.quality_rank<=best{return Ok(true);}
    }
    match fill_original(s, track, quality, Fill::Background { job, manual }).await {
        Err(error) if (stream_all || listened) && matches!(error.downcast_ref(), Some(FillFailure::NotCacheable)) => Ok(true),
        result => result,
    }
}

pub(crate) fn authorized_cache_missing() -> ApiError {
    ApiError(StatusCode::GONE,"authorized_cache_missing".into(),"授权范围内的完整缓存已不可用，请联系管理员补齐缓存".into())
}

fn download_failed(message: impl Into<String>) -> ApiError {
    ApiError(StatusCode::BAD_GATEWAY, "download_first_failed".into(), message.into())
}

pub(crate) type DownloadProgress = tokio::sync::watch::Sender<(u64, u64)>;

pub(crate) async fn prepare_download(
    s: &AppState,
    track: crate::models::Track,
    quality: &str,
    cancel: &tokio_util::sync::CancellationToken,
    progress: Option<&DownloadProgress>,
) -> ApiResult<Active> {
    prepare_original(s, track, quality, cancel, progress, false).await
}

pub(crate) async fn prefetch_original(
    s: &AppState,
    track: crate::models::Track,
    quality: &str,
    cancel: &tokio_util::sync::CancellationToken,
) {
    let _ = prepare_original(s, track, quality, cancel, None, true).await;
}

async fn prepare_original(
    s: &AppState,
    mut track: crate::models::Track,
    quality: &str,
    cancel: &tokio_util::sync::CancellationToken,
    progress: Option<&DownloadProgress>,
    next: bool,
) -> ApiResult<Active> {
    let original = original_track_id(&track).to_owned();
    if original != track.id { track = crate::library::get_track(s, original).await?; }
    let archive = !next && archives_on_playback(s, &track.source).await;
    let key = format!("cache-fill:{}", track.id);
    let selection = crate::connectors::cache_selection(s, &track.source, quality).await;
    while !cancel.is_cancelled() {
        if let Some(guard) = retain_selection(s, &track.id, &selection).await? {
            if archive {
                enqueue_playback_archive(s, &guard.id).await?;
            }
            return Ok(guard);
        }
        if let Some(_fill) = s.resources.job(&key) {
            match fill_original(s, track.clone(), quality.to_owned(), Fill::Playback { cancel, progress, next, archive }).await {
                Ok(true) => return retain_selection(s, &track.id, &selection).await?
                    .ok_or_else(|| download_failed("完整缓存文件未通过磁盘校验")),
                Ok(false) => {},
                Err(error) => return Err(match error.downcast_ref::<FillFailure>() {
                    Some(FillFailure::Capacity(_)) => ApiError(StatusCode::INSUFFICIENT_STORAGE, "cache_capacity_exhausted".into(), error.to_string()),
                    Some(FillFailure::NotCacheable) => ApiError(StatusCode::UNPROCESSABLE_ENTITY, "source_not_cacheable".into(), error.to_string()),
                    Some(FillFailure::Quality(error)) => error.clone(),
                    None => download_failed(error.to_string()),
                }),
            }
        }
        tokio::select! {
            _ = cancel.cancelled() => break,
            _ = tokio::time::sleep(std::time::Duration::from_millis(100)) => {},
        }
    }
    Err(ApiError(StatusCode::CONFLICT, "zone_preparation_superseded".into(), "播放准备已被新的操作取消".into()))
}

enum Fill<'a> {
    Background { job: &'a str, manual: bool },
    Playback { cancel: &'a tokio_util::sync::CancellationToken, progress: Option<&'a DownloadProgress>, next: bool, archive: bool },
}
impl Fill<'_> {
    async fn stop(&self, s: &AppState) -> anyhow::Result<()> {
        match self {
            Self::Background { job, .. } => wait_to_yield(s, job).await,
            Self::Playback { cancel, .. } => { cancel.cancelled().await; Ok(()) }
        }
    }

    async fn report(&self, s: &AppState, done: u64, total: u64) -> anyhow::Result<bool> {
        match self {
            Self::Background { job, .. } => crate::background::progress(s, job, "保存完整歌曲", done, total).await,
            Self::Playback { progress, cancel, .. } => {
                if let Some(progress) = progress { progress.send_replace((done, total)); }
                Ok(!cancel.is_cancelled())
            }
        }
    }

    async fn insufficient(&self, s: &AppState, capacity: crate::cache_entries::CapacityShortfall) -> anyhow::Result<bool> {
        if let Self::Background { job, .. } = self {
            crate::cache_policy::pause(s, job, "缓存空间不足，清理后可继续补齐").await?;
            return Ok(false);
        }
        Err(FillFailure::Capacity(capacity).into())
    }
}

#[derive(Debug)]
enum FillFailure { Capacity(crate::cache_entries::CapacityShortfall), NotCacheable, Quality(ApiError) }
impl std::fmt::Display for FillFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Capacity(space) => write!(f,
                "缓存空间不足：需要 {} 字节，当前可用 {} 字节，受保护缓存占用 {} 字节，可清理缓存 {} 字节。请前往缓存管理清理或提高预算。",
                space.required_bytes, space.available_bytes, space.protected_bytes, space.reclaimable_bytes),
            Self::NotCacheable => f.write_str("音源不允许保存完整缓存"),
            Self::Quality(error) => f.write_str(&error.2),
        }
    }
}
impl std::error::Error for FillFailure {}

struct Original {
    id: String,
    track: String,
    format: String,
    etag: String,
    total: u64,
    provenance: Value,
}

impl Original {
    fn new(track: String, format: String, total: u64, entity: &str, quality: &str, resolved: &Value) -> Self {
        let etag = format!("\"{track}-{total}-{format}-e{entity}-q{quality}\"");
        Self {
            id: crate::auth::hash(&format!("{track}:{etag}")),
            track, format, etag, total,
            provenance: json!({"enhanced":resolved["enhanced"]==true||resolved["upscaled"]==true,
                "quality":resolved["quality"],"quality_label":resolved["quality_label"],"verified":resolved["verified"]}),
        }
    }
}

async fn schedule_missing_stream_cache(s: AppState, track: String, provider: String, quality: String) {
    let selection = crate::connectors::cache_selection(&s, &provider, &quality).await;
    let absent = {
        let _lock = s.cache_lock.lock().await;
        matches!(complete_file(&s, &track, &selection).await, Ok(None))
    };
    if absent {
        if let Err(error) = crate::cache_policy::schedule_stream_all(&s, &track, &quality).await {
            tracing::warn!(%track, %error, "could not enqueue complete playback cache");
        }
    }
}

struct StreamCacheFallback { s: AppState, track: String, provider: String, quality: String }

impl Drop for StreamCacheFallback {
    fn drop(&mut self) {
        tokio::spawn(schedule_missing_stream_cache(self.s.clone(), self.track.clone(), self.provider.clone(), self.quality.clone()));
    }
}

fn tee_playback_cache(s: &AppState, original: Original, provider: String, quality: String, stream: PlaybackStream) -> PlaybackStream {
    let Some(fill_guard) = s.resources.job(&format!("cache-fill:{}", original.track)) else { return stream; };
    let (sender, receiver) = tokio::sync::mpsc::channel(2);
    let state = s.clone();
    let track = original.track.clone();
    let total = original.total;
    tokio::spawn(async move {
        let input = futures_util::stream::unfold(receiver, |mut rx| async move {
            rx.recv().await.map(|bytes| (Ok(bytes), rx))
        }).boxed();
        let cancel = tokio_util::sync::CancellationToken::new();
        let fill = Fill::Playback { cancel: &cancel, progress: None, next: false, archive: true };
        let stop = fill.stop(&state);
        tokio::pin!(stop);
        let saved = save_original(&state, original, &fill, stop, input, None).await;
        drop(fill_guard);
        if !matches!(saved, Ok(true)) && !saved.as_ref().err().is_some_and(|e|
            matches!(e.downcast_ref::<FillFailure>(), Some(FillFailure::Capacity(_)))) {
            schedule_missing_stream_cache(state.clone(), track, provider, quality).await;
        }
    });
    futures_util::stream::unfold((stream, Some(sender), total), |(mut stream, mut sender, mut remaining)| async move {
        let chunk = stream.next().await?;
        if let (Ok(bytes), Some(tx)) = (&chunk, &sender) {
            remaining = remaining.saturating_sub(bytes.len() as u64);
            if tx.send(bytes.clone()).await.is_err() || remaining == 0 { sender = None; }
        }
        if chunk.is_err() { sender = None; }
        Some((chunk, (stream, sender, remaining)))
    }).boxed()
}

async fn fill_original(s: &AppState, track: crate::models::Track, quality: String, fill: Fill<'_>) -> anyhow::Result<bool> {
    let background = matches!(fill, Fill::Background { .. });
    let priority = match fill {
        Fill::Playback { next: true, .. } => Some("next"),
        Fill::Background { .. } => Some("background"),
        _ => None,
    };
    let stop = fill.stop(s);
    tokio::pin!(stop);
    let traffic_key = format!("{}:{quality}",track.id);
    let _song = if crate::connectors::original_downloads(s, &track.source).await.is_some() {
        None
    } else {
        Some(tokio::select! {
            biased;
            result = &mut stop => { result?; return Ok(false); }
            permit = s.traffic.song(&traffic_key, background) => permit,
        })
    };
    let (resolved, response, memory_stage) = tokio::select! {
        biased;
        result = &mut stop => { result?; return Ok(false); }
        result = crate::source_stream::open_original(s,&track,&quality,priority) => result.map_err(|error| {
            match error.1.as_str() {
                "source_not_cacheable" => FillFailure::NotCacheable.into(),
                "quality_unavailable" => FillFailure::Quality(error).into(),
                _ => anyhow::anyhow!(error.2),
            }
        })?,
    };
    match response.status() {
        StatusCode::OK => {},
        StatusCode::PAYLOAD_TOO_LARGE => anyhow::bail!("音源原文件超过插件的暂存上限"),
        StatusCode::GATEWAY_TIMEOUT => anyhow::bail!("音源准备完整文件超时，请稍后重试"),
        status => anyhow::bail!("完整缓存未收到有效文件（音源 HTTP {}）", status.as_u16()),
    }
    let total = response.content_length().or(resolved["expected_size"].as_u64()).filter(|n| *n > 0)
        .ok_or_else(|| anyhow::anyhow!("音源没有返回完整文件长度"))?;
    let format = resolved["format"].as_str().unwrap_or(&track.format).to_owned();
    let entity = crate::source_stream::strong_etag(&response).map(|v| crate::auth::hash(&v))
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let original = Original::new(track.id.clone(), format, total, &entity, &quality, &resolved);
    let staged = if crate::cache_budget::split(s).await?
        && response.url().host_str().is_some_and(|host| matches!(host,"127.0.0.1"|"[::1]"))
        && crate::connectors::valid_id(&track.source) {
        if let Some((directory,file)) = response.headers().get("X-RMusic-Staged-File")
            .and_then(|value| value.to_str().ok()).and_then(|name| name.split_once('/'))
            .filter(|(dir, file)| dir.len()==24 && dir.bytes().all(|b| b.is_ascii_hexdigit())
                && !file.starts_with('.') && file.bytes().all(|b| b.is_ascii_alphanumeric() || b==b'.' || b==b'-')) {
            let memory = response.headers().get("X-RMusic-Staged-Tier").is_some_and(|tier| tier == "memory");
            crate::connectors::manifest(s,&track.source).await.ok()
                .and_then(|manifest| manifest["ephemeral_media_directory"].as_str().filter(|name| crate::connectors::valid_id(name))
                    .and_then(|root| if memory { crate::cache_budget::provider_memory_root(s, &track.source) }
                        else { Some(s.config.data.join("providers").join(&track.source).join(root)) })
                    .map(|root| StagedOriginal { path: root.join(directory).join(file),
                        memory: if memory { memory_stage.filter(|stage| stage.bytes >= total) } else { None } }))
        } else { None }
    } else { None };
    // Recovery within this download still validates the same source and byte range.
    let input = crate::source_stream::stream(s.clone(),track,quality,resolved,response,0,total-1,total,true);
    save_original(s, original, &fill, stop, input, staged).await
}

struct StagedOriginal {
    path: std::path::PathBuf,
    memory: Option<crate::cache_budget::MemoryStage>,
}

async fn save_original(
    s: &AppState, original: Original, fill: &Fill<'_>,
    mut stop: std::pin::Pin<&mut impl std::future::Future<Output = anyhow::Result<()>>>,
    mut input: PlaybackStream,
    staged: Option<StagedOriginal>,
) -> anyhow::Result<bool> {
    let Original { id, track, format, etag, total, provenance } = original;
    let total_sql = i64::try_from(total)?;
    let manual = matches!(fill, Fill::Background { manual: true, .. });
    let background = matches!(fill, Fill::Background { .. });
    let archive = background || matches!(fill, Fill::Playback { archive:true, .. });
    let (path, _active, previous) = {
        let _lock = s.cache_lock.lock().await;
        if s.cache_active.lock().await.contains_key(&id) { return Ok(false); }
        let key = id.clone();
        let mut previous = s.db.read(move |c| Ok(c.query_row(
            "SELECT path,MAX(size,allocated_size),complete,total_size,content_etag IS NOT NULL,volatile FROM cache_entries WHERE id=?1",
            [key], |r| Ok((r.get::<_,String>(0)?, r.get::<_,i64>(1)?, r.get::<_,bool>(2)?,r.get::<_,i64>(3)?,r.get::<_,bool>(4)?,r.get::<_,bool>(5)?)),
        ).optional()?)).await?;
        if let Some((path, _, true, saved_total, ..)) = &previous {
            if tokio::fs::metadata(path).await.is_ok_and(|m| m.is_file() && m.len() == *saved_total as u64) {
                if manual { crate::cache_entries::retain_manual(s, &id).await?; }
                return Ok(true);
            }
        }
        let active = activate(s, id.clone()).await;
        let disk = s.cache_dir().await;
        let split = crate::cache_budget::split(s).await?;
        let bad_archive = split && previous.as_ref().is_some_and(|entry| entry.4);
        if bad_archive {
            let entry = previous.as_mut().unwrap();
            crate::cache_tags::album_archive_root(std::path::Path::new(&entry.0))
                .ok_or_else(|| anyhow::anyhow!("入库文件路径不在专辑目录中"))?;
            if !crate::cache_budget::archive_path_online(s, std::path::Path::new(&entry.0)).await {
                anyhow::bail!("长期入库磁盘离线或目录映射已改变，曲库记录已保留");
            }
            let key = id.clone();
            entry.0 = disk.join(&id).to_string_lossy().into_owned();
            entry.1 = 0;
            let new_path = entry.0.clone();
            s.db.run(move |c| {
                let tx = c.transaction()?;
                tx.execute("INSERT INTO cache_exports(cache_id,status,updated_at)
                    VALUES(?1,'missing',unixepoch()) ON CONFLICT(cache_id)
                    DO UPDATE SET status='missing',finalize_single=0", [&key])?;
                tx.execute("UPDATE cache_entries SET path=?2,content_etag=NULL,size=0,allocated_size=0,
                    complete=0 WHERE id=?1",params![key,new_path])?;
                tx.execute("UPDATE tracks SET available=0 WHERE cached_from_cache_id=?1",[&key])?;
                tx.commit()?;
                Ok(())
            }).await?;
        }
        let reuse = previous.as_ref().filter(|entry| !split || entry.1 > 0);
        let mut volatile = reuse.is_some_and(|entry| entry.5);
        let mut root = disk;
        if reuse.is_none() && split {
            if let Some(memory) = s.memory_cache_directory.as_ref() {
                let staged_in_memory = staged.as_ref().is_some_and(|source| source.memory.is_some());
                if staged_in_memory || staged.is_none()
                    && crate::cache_entries::tier_shortfall(s, crate::cache_budget::Tier::Memory, total).await?.is_none()
                    && crate::cache_budget::free_bytes(memory).is_some_and(|available| available >= total) {
                    volatile = true;
                    root = memory.clone();
                }
            }
        }
        if volatile && reuse.is_some() {
            if let Some(shortfall) = crate::cache_entries::tier_shortfall(s, crate::cache_budget::Tier::Memory, total).await? {
                return fill.insufficient(s, shortfall).await;
            }
        } else if !volatile {
            if let Some(shortfall) = crate::cache_entries::capacity_shortfall(s, total).await? {
                return fill.insufficient(s, shortfall).await;
            }
        }
        let path = if let Some((path, ..)) = reuse { path.into() } else { root.join(&id) };
        let previously_allocated = previous.as_ref().map_or(0, |entry| entry.1.max(0));
        let (key, p) = (id.clone(), path.to_string_lossy().into_owned());
        s.db.run(move |c| {
            c.execute("INSERT INTO cache_entries(id,track_id,format,total_size,last_access,path,etag,single_file,allocated_size,manual_retained,volatile)
                VALUES(?1,?2,?3,?4,unixepoch(),?5,?6,1,?7,?8,?9)
                ON CONFLICT(id) DO UPDATE SET allocated_size=excluded.allocated_size,complete=0,
                    path=excluded.path,volatile=excluded.volatile",
                params![key,track,format,total_sql,p,etag,previously_allocated.checked_add(total_sql)
                    .ok_or_else(|| anyhow::anyhow!("缓存大小超出范围"))?,manual,volatile])?;
            Ok(())
        }).await?;
        (path, active, previous)
    };
    let root = path.parent().ok_or_else(||anyhow::anyhow!("缓存路径缺少目录"))?;
    let temporary = Temporary { path: root.join(format!(".rmusic-incoming-{}", uuid::Uuid::new_v4())) };
    let mut published = false;
    let result = async {
        if !background && !fill.report(s, 0, total).await? { return Ok(false); }
        let adopted = if let Some(source) = staged.as_ref() {
            tokio::fs::symlink_metadata(&source.path).await.is_ok_and(|info| info.is_file() && info.len()==total)
                && tokio::fs::hard_link(&source.path, &temporary.path).await.is_ok()
        } else { false };
        if !adopted {
        let file = tokio::fs::OpenOptions::new().create_new(true).write(true).open(&temporary.path).await?;
        let mut output = tokio::io::BufWriter::with_capacity(total.min(WRITE_BLOCK as u64) as usize, file);
        let mut done = 0_u64;
        let mut reported = 0;
        loop {
            let next = tokio::select! {
                biased;
                result = &mut stop => { result?; return Ok(false); }
                chunk = input.next() => chunk,
            };
            let Some(chunk) = next else { break; };
            let chunk = chunk?;
            done = done.checked_add(chunk.len() as u64).filter(|done| *done <= total)
                .ok_or_else(|| anyhow::anyhow!("完整歌曲长度超过预期，未发布文件"))?;
            output.write_all(&chunk).await?;
            if !background || done - reported >= WRITE_BLOCK as u64 {
                reported = done;
                if !fill.report(s, done, total).await? { return Ok(false); }
            }
        }
        anyhow::ensure!(done == total, "完整歌曲长度不匹配，未发布文件");
        output.flush().await?;
        let file = output.into_inner();
        file.sync_all().await?;
        drop(file);
        } else {
            drop(input);
            tokio::fs::File::open(&temporary.path).await?.sync_all().await?;
        }
        let _lock = s.cache_lock.lock().await;
        if !fill.report(s, total, total).await? { return Ok(false); }
        tokio::fs::rename(&temporary.path, &path).await?;
        published = true;
        let key = id.clone();
        s.db.run(move |c| {
            let tx = c.transaction()?;
            tx.execute("UPDATE cache_entries SET size=?2,total_size=?2,allocated_size=?2,ranges=?3,complete=1,
                last_access=unixepoch(),content_etag=NULL,manual_retained=MAX(manual_retained,?4) WHERE id=?1",
                params![key,total_sql,json!([[0,total]]).to_string(),manual])?;
            tx.execute("INSERT INTO cache_quality(cache_id,data)VALUES(?1,?2)ON CONFLICT(cache_id)DO UPDATE SET data=excluded.data",
                params![key,provenance.to_string()])?;
            if crate::cache_budget::archive_limit(&tx)?.is_some() && (archive
                || tx.query_row("SELECT EXISTS(SELECT 1 FROM cache_exports WHERE cache_id=?1 AND status='missing')",
                    [&key], |r| r.get::<_,bool>(0))?) {
                crate::cache_entries::enqueue_archive(&tx, &key)?;
            }
            invalidate_analysis(&tx,&key)?;
            tx.commit()?;
            Ok(())
        }).await?;
        Ok(true)
    }.await;
    drop(temporary);
    if !matches!(result, Ok(true)) {
        let _lock = s.cache_lock.lock().await;
        if published { remove_staging(&path).await?; }
        s.db.run(move |c| {
            if let Some((path, allocated, _, _, _, volatile)) = previous {
                c.execute("UPDATE cache_entries SET allocated_size=?2,path=?3,volatile=?4 WHERE id=?1 AND complete=0",
                    params![id,allocated,path,volatile])?;
            } else {
                c.execute("DELETE FROM cache_entries WHERE id=?1 AND complete=0", [id])?;
            }
            Ok(())
        }).await?;
        return result;
    }
    if let Some(source) = staged.filter(|source| source.memory.is_some()) {
        let _ = tokio::fs::remove_file(&source.path).await;
    }
    s.loudness.wake.notify_one();
    s.cache_exports_wake.notify_one();
    s.emit("cache",json!({}));
    Ok(true)
}

async fn wait_to_yield(s: &AppState, job: &str) -> anyhow::Result<()> {
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        if s.traffic.playback_waiting() || s.resources.over_budget()
            || !crate::cache_policy::enabled(s).await || !crate::background::disposition(s,job).await? {
            return Ok(());
        }
    }
}

#[cfg(test)]
pub(crate) async fn save_original_fixture(
    s: &AppState, track: &str, format: &str, etag: &str, total: u64, input: PlaybackStream,
) -> anyhow::Result<bool> {
    let cancel = tokio_util::sync::CancellationToken::new();
    let fill = Fill::Playback { cancel: &cancel, progress: None, next: false, archive: false };
    let stop = fill.stop(s);
    tokio::pin!(stop);
    save_original(s, Original {
        id: crate::auth::hash(&format!("{track}:{etag}")),
        track: track.into(), format: format.into(), etag: etag.into(), total, provenance: json!({}),
    }, &fill, stop, input, None).await
}

fn invalidate_analysis(c:&rusqlite::Connection,cid:&str)->anyhow::Result<()> {
let changed="SELECT t.id FROM tracks t JOIN cache_entries e ON e.track_id=t.id WHERE e.id=?1 AND t.source!='local' AND json_extract(t.provider_data,'$.provenance.integrated_lufs.source')='ffmpeg_loudnorm_ebu_r128' AND COALESCE(json_extract(t.provider_data,'$.analysis.loudness.cache_id'),'')!=?1 AND COALESCE(json_extract(t.provider_data,'$.integrated_lufs_source'),'')!='manual' AND json_type(t.provider_data,'$.manual_corrections.integrated_lufs') IS NULL";
c.execute(&format!("DELETE FROM jobs WHERE kind='loudness' AND status IN ('completed','unable','failed') AND cursor IN ({changed})"),[cid])?;
c.execute(&format!("UPDATE tracks SET provider_data=json_remove(provider_data,'$.integrated_lufs','$.analysis.loudness','$.provenance.integrated_lufs') WHERE id IN ({changed})"),[cid])?;
c.execute("DELETE FROM jobs WHERE kind='loudness' AND status IN ('completed','unable','failed')
 AND cursor IN (SELECT t.id FROM tracks t JOIN cache_entries e ON e.track_id=t.id
 WHERE e.id=?1 AND t.source!='local' AND json_extract(t.provider_data,'$.integrated_lufs') IS NULL)",[cid])?;
Ok(())
}
pub(crate) use crate::cache_entries::ensure_capacity;

pub(crate) fn remove_export_directory(id:&str,audio:&str)->anyhow::Result<()> {
    if id.is_empty()||!id.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_'){anyhow::bail!("invalid portable cache id");}
    let path=std::path::Path::new(audio);
    let directory=path.parent().ok_or_else(||anyhow::anyhow!("portable cache parent missing"))?;
    let expected=directory.file_name().and_then(|s|s.to_str()).is_some_and(|name|name==id||name==format!("{id}.staging"));
    let root=directory.parent().ok_or_else(||anyhow::anyhow!("portable root missing"))?;
    if !directory.is_absolute()||!expected||!root.is_absolute(){anyhow::bail!("portable cache directory escaped expected layout");}
    match std::fs::symlink_metadata(directory) {
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(()),
        Err(e)=>return Err(e.into()),
        Ok(m) if m.file_type().is_symlink()=>anyhow::bail!("portable cache directory cannot be a symlink"),
        _=>{}
    }
    let resolved_root=std::fs::canonicalize(root)?;
    let resolved_directory=std::fs::canonicalize(directory)?;
    if resolved_directory.parent()!=Some(resolved_root.as_path())||resolved_directory==resolved_root{anyhow::bail!("portable cache resolved outside expected root");}
    std::fs::remove_dir_all(resolved_directory)?;
    Ok(())
}
pub async fn cache_export(State(s):State<AppState>,a:Auth,Path(id):Path<String>)->ApiResult<Json<Value>> {
    a.require("read")?;crate::cache_tags::queue_export(&s,&id,true).await?;
    Ok(Json(json!({"status":"pending"})))
}
#[derive(Deserialize)]
pub struct CacheLimit {
    limit_bytes: Option<u64>,
    directory: Option<String>,
    portable_directory: Option<String>,
    memory_limit_bytes: Option<u64>,
    archive_limit_bytes: Option<u64>,
    eviction: Option<String>,
}

async fn writable_cache_directory(s: &AppState, directory: &str) -> ApiResult<std::path::PathBuf> {
    let path = std::path::PathBuf::from(directory.trim());
    if !path.is_absolute() || path == s.config.data || path == s.config.plugin_dir {
        return Err(ApiError::bad("缓存目录必须为独立、绝对、可写的目录"));
    }
    tokio::fs::create_dir_all(&path).await.map_err(|_| ApiError::bad("无法创建缓存目录，请检查挂载与写入权限"))?;
    let path = tokio::fs::canonicalize(path).await.map_err(anyhow::Error::from)?;
    if path == s.config.data || path == s.config.plugin_dir {
        return Err(ApiError::bad("请选择独立缓存目录"));
    }
    let probe = path.join(format!(".rmusic-write-probe-{}", uuid::Uuid::new_v4()));
    tokio::fs::write(&probe, []).await.map_err(|_| ApiError::bad("缓存目录不可写"))?;
    tokio::fs::remove_file(probe).await.map_err(anyhow::Error::from)?;
    Ok(path)
}

pub async fn cache_config(
    State(s): State<AppState>,
    a: Auth,
    Json(v): Json<CacheLimit>,
) -> ApiResult<Json<Value>> {
    use crate::cache_budget::{self, Tier};
    a.require("admin")?;
    if v.eviction.is_some() { cache_budget::validate_eviction(v.eviction.as_deref())?; }
    if v.limit_bytes.is_some_and(|n| !(1..=cache_budget::MAX_LIMIT).contains(&n))
        || v.archive_limit_bytes.is_some_and(|n| n == 0 || n > cache_budget::MAX_LIMIT)
        || v.memory_limit_bytes.is_some_and(|n| n > 16 * 1024 * 1024 * 1024) {
        return Err(ApiError::bad("缓存预算无效，磁盘上限 1 PiB，音频缓存内存上限 16 GiB"));
    }
    let _lock = s.cache_lock.lock().await;
    let disk = match v.directory { Some(path) => Some(writable_cache_directory(&s, &path).await?), None => None };
    let archive = match v.portable_directory { Some(path) => Some(writable_cache_directory(&s, &path).await?), None => None };
    let current_disk = s.cache_dir().await;
    let current_archive = s.portable_dir().await;
    let archive_path = archive.as_ref().unwrap_or(&current_archive);
    if archive_path == disk.as_ref().unwrap_or(&current_disk) {
        return Err(ApiError::bad("活动缓存与长期入库须使用不同目录"));
    }
    if v.archive_limit_bytes.is_some() && !tokio::fs::metadata(archive_path).await.is_ok_and(|info| info.is_dir()) {
        return Err(ApiError::bad("请先挂载并选择长期入库目录"));
    }
    let split = cache_budget::split(&s).await?;
    if (v.archive_limit_bytes.is_some() && !split) || (split && archive.is_some() && archive_path!=&current_archive) {
        tokio::fs::OpenOptions::new().create(true).append(true).open(archive_path.join(cache_budget::ARCHIVE_MARKER)).await
            .map_err(|_| ApiError::bad("长期入库目录不可写"))?;
    }
    let directory = disk.clone();
    let memory_staging = s.memory_staging_bytes.load(std::sync::atomic::Ordering::Relaxed);
    s.db.run(move |c| {
        let tx = c.transaction()?;
        let previously_split = cache_budget::archive_limit(&tx)?.is_some();
        for (key, value) in [
            ("cache_directory", directory.map(|path| json!(path))),
            ("portable_directory", archive.map(|path| json!(path))),
            ("cache_limit_bytes", v.limit_bytes.map(|n| json!(n))),
            ("audio_memory_limit_bytes", v.memory_limit_bytes.map(|n| json!(n))),
            ("archive_limit_bytes", v.archive_limit_bytes.map(|n| json!(n))),
            ("cache_eviction_mode", v.eviction.map(|mode| json!(mode))),
        ] {
            if let Some(value) = value {
                tx.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                    params![key,value.to_string()])?;
            }
        }
        if v.limit_bytes.is_some() || !previously_split && v.archive_limit_bytes.is_some() {
            if let Err(error) = cache_budget::validate(&tx, cache_budget::limit(&tx)?) { return Ok(Err(error)); }
        }
        for (tier, cap, message) in [(Tier::Memory,v.memory_limit_bytes,"音频内存上限低于当前占用"),
                                    (Tier::Archive,v.archive_limit_bytes,"长期入库上限低于当前占用")] {
            if let Some(cap) = cap {
                let reserved = if tier == Tier::Memory { memory_staging } else { 0 };
                if cache_budget::tier_used(&tx, tier)?.saturating_add(reserved) > cap { return Ok(Err(ApiError::bad(message))); }
            }
        }
        if !previously_split && v.archive_limit_bytes.is_some() {
            tx.execute("INSERT OR IGNORE INTO cache_exports(cache_id,status,updated_at)
                SELECT id,'pending',unixepoch() FROM cache_entries WHERE complete=1 AND content_etag IS NULL
                AND (manual_retained=1 OR pinned=1)", [])?;
        }
        tx.commit()?;
        Ok(Ok(()))
    }).await??;
    if let Some(path) = disk { *s.cache_directory.write().await = path; }
    s.emit("cache", json!({}));
    s.cache_exports_wake.notify_one();
    drop(_lock);
    crate::cache_entries::status(State(s),a,Query(crate::cache_entries::CacheList{limit:None,offset:0,scope:Default::default()})).await
}
pub async fn cover(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<TicketQuery>,
    h: HeaderMap,
) -> ApiResult<Response> {
    authorize(&s, &h, &q, &format!("cover:{id}")).await?;
    if !crate::artwork_files::valid_id(&id){return Err(ApiError::missing());}
    let file=crate::artwork_recovery::cover(&s,&id).await?;
    if file.id!=id {
        let mut location=format!("{}/api/v1/covers/{}",s.config.base_path,file.id);
        if let Some(ticket)=q.ticket.as_deref(){
            let previous=s.tickets.lock().await.get(&crate::auth::hash(ticket)).cloned();
            if let Some(previous)=previous{let seconds=(previous.expires-chrono::Utc::now().timestamp()).clamp(1,60);let ticket=s.ticket_for(format!("cover:{}",file.id),seconds,previous.owner).await;location.push_str(&format!("?ticket={ticket}"));}
        }
        return Ok((StatusCode::TEMPORARY_REDIRECT,[(header::LOCATION,location),(header::CACHE_CONTROL,"private, no-store".into())]).into_response());
    }
    file.response(&h,true).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn staged_original_uses_reserved_memory_and_overflow_uses_ssd() {
        let root = tempfile::tempdir().unwrap();
        let db = crate::db::Db::open(&root.path().join("library.db")).unwrap();
        let mut state = AppState::new(db, crate::state::Config {
            data: root.path().into(), web: root.path().into(), base_path: String::new(),
            public_url: None, plugin_dir: root.path().join("plugins"), python: "python3".into(),
        }, String::new()).await.unwrap();
        let memory = root.path().join("memory");
        std::fs::create_dir(&memory).unwrap();
        state.memory_cache_directory = Some(memory.clone());
        state.db.run(|c| {
            c.execute("INSERT INTO settings(key,value) VALUES('archive_limit_bytes','4096'),('audio_memory_limit_bytes','16')",[])?;
            Ok(())
        }).await.unwrap();
        let stage = {
            let _lock = state.cache_lock.lock().await;
            let first = crate::cache_budget::memory_stage(&state, 16).await.unwrap().unwrap();
            assert!(crate::cache_budget::memory_stage(&state, 1).await.unwrap().is_none());
            first
        };
        let source = memory.join("plugin-original");
        std::fs::write(&source, b"music").unwrap();
        let cancel = tokio_util::sync::CancellationToken::new();
        let fill = Fill::Playback { cancel: &cancel, progress: None, next: false, archive: true };
        let original = Original::new("first".into(), "m4a".into(), 5, "etag", "original", &json!({}));
        let first_id = original.id.clone();
        let stop = fill.stop(&state);
        tokio::pin!(stop);
        assert!(save_original(&state, original, &fill, stop.as_mut(), futures_util::stream::pending().boxed(),
            Some(StagedOriginal { path: source.clone(), memory: Some(stage) })).await.unwrap());
        assert_eq!(std::fs::read(memory.join(&first_id)).unwrap(), b"music");
        assert!(!source.exists());
        assert!(state.memory_staging_bytes.load(std::sync::atomic::Ordering::Relaxed) == 0);
        let bytes = axum::body::Bytes::from_static(b"0123456789abcdefx");
        assert!(save_original_fixture(&state, "overflow", "m4a", "etag", bytes.len() as u64,
            futures_util::stream::iter([Ok(bytes.clone())]).boxed()).await.unwrap());
        assert_eq!(std::fs::read(state.cache_dir().await.join(crate::auth::hash("overflow:etag"))).unwrap(), bytes);
        let status = state.db.read(move |c| Ok(c.query_row(
            "SELECT volatile,status FROM cache_entries JOIN cache_exports ON id=cache_id WHERE id=?1",
            [first_id], |row| Ok((row.get::<_, bool>(0)?, row.get::<_, String>(1)?)))?)).await.unwrap();
        assert_eq!(status, (true, "pending".into()));
    }

    #[test]
    fn range_cases() {
        assert_eq!(range(Some("bytes=-3"), 10), Ok((7, 9, true)));
        assert_eq!(range(Some("bytes=3-"), 10), Ok((3, 9, true)));
        assert!(range(Some("bytes=10-"), 10).is_err());
        assert!(range(Some("bytes=0-1,3-4"), 10).is_err());
    }

    #[tokio::test]
    async fn orphan_expiry_releases_managed_memory_without_another_body_read() {
        let buffers = std::sync::Arc::new(PlaybackBuffers::default());
        let resources = std::sync::Arc::new(crate::resources::Resources::default());
        let id = uuid::Uuid::new_v4();
        let cancel = tokio_util::sync::CancellationToken::new();
        buffers.0.lock().unwrap().insert(id, PlaybackBuffer {
            track: "orphan".into(), zones: Vec::new(), cancel: cancel.clone(),
            input: futures_util::stream::pending().boxed(),
            _memory: Some(std::sync::Arc::new(resources.memory(64, 64).unwrap())),
            last_read: tokio::time::Instant::now() - ORPHAN_IDLE,
        });
        expire_orphan(std::sync::Arc::downgrade(&buffers), id, cancel.clone()).await;
        assert!(cancel.is_cancelled() && buffers.is_empty());
        assert!(resources.memory(64, 64).is_some());
    }
}
