//! Prepare tagged audio without transcoding, then publish it as the canonical complete cache.
use crate::{
    error::{ApiError, ApiResult},
    media,
    models::Track,
    state::AppState,
};
use anyhow::{bail, Context};
use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, HeaderMap, Method, StatusCode},
    response::Response,
};
use futures_util::StreamExt;
use lofty::{
    config::WriteOptions,
    file::{FileType, TaggedFileExt},
    picture::{MimeType, Picture, PictureType},
    probe::Probe,
    tag::{Accessor, ItemKey, Tag, TagExt, TagType},
};
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::{Path as FsPath, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, SystemTime},
};
use tokio::{
    io::{AsyncReadExt, AsyncSeekExt},
    process::Command,
    sync::Mutex,
};

static WORKER: Mutex<()> = Mutex::const_new(());

const MAX_COVER: u64 = 10 * 1024 * 1024;
const MAX_LYRICS: usize = 2 * 1024 * 1024;
const MAX_EMBED_FILE: u64 = 256 * 1024 * 1024;

#[derive(Debug)]
struct Deferred;
impl std::fmt::Display for Deferred {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("播放优先，便携副本稍后生成")
    }
}
impl std::error::Error for Deferred {}
struct Active {
    state: AppState,
    id: String,
}
impl Drop for Active {
    fn drop(&mut self) {
        let state = self.state.clone();
        let id = self.id.clone();
        tokio::spawn(async move {
            let mut active = state.cache_active.lock().await;
            if let Some(n) = active.get_mut(&id) {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    active.remove(&id);
                }
            }
        });
    }
}
struct CancelWatcher(tokio::task::JoinHandle<()>);
impl Drop for CancelWatcher {
    fn drop(&mut self) {
        self.0.abort();
    }
}
#[derive(Clone)]
struct Entry {
    id: String,
    track_id: String,
    source: PathBuf,
    size: u64,
    format: String,
}
struct Metadata {
    track: Track,
    lyrics: Option<String>,
    cover: Option<Vec<u8>>,
}
struct CopyResult {
    audio: PathBuf,
    size: u64,
    embedded: bool,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn path_component(raw: &str, fallback: &str) -> String {
    let mut clean = String::new();
    for ch in raw.chars() {
        let ch = if ch.is_control() || "<>:\"/\\|?*".contains(ch) {
            '_'
        } else {
            ch
        };
        if clean.len() + ch.len_utf8() > 160 {
            break;
        }
        clean.push(ch);
    }
    let stem = clean.trim_matches(['.', ' ']);
    if stem.is_empty() { fallback } else { stem }.to_owned()
}
fn filename(track: &Track, format: &str) -> String {
    let stem = path_component(&format!("{} - {}", track.artist, track.title), "R-Music");
    format!("{stem}.{format}")
}

fn album_audio(track: &Track, root: &FsPath, format: &str) -> PathBuf {
    let album_artist = if track.album_artist.trim().is_empty() { &track.artist } else { &track.album_artist };
    let artist = path_component(album_artist, "未知艺人");
    let album = path_component(&track.album, "未知专辑");
    let title = path_component(&track.title, "未知曲目");
    let name = match (track.disc_number, track.track_number) {
        (disc, number) if disc > 0 && number > 0 => format!("{disc:02}-{number:02} - {title}"),
        (_, number) if number > 0 => format!("{number:02} - {title}"),
        _ => title,
    };
    root.join("Albums").join(artist).join(album).join(format!("{name}.{format}"))
}
fn format_safe(format: &str) -> bool {
    matches!(
        format,
        "flac" | "mp3" | "m4a" | "aac" | "wav" | "aiff" | "ogg" | "opus" | "dsf" | "dff" | "alac"
    )
}
fn detected_format(source: &FsPath, declared: &str) -> String {
    let kind = Probe::open(source)
        .ok()
        .and_then(|probe| probe.guess_file_type().ok())
        .and_then(|probe| probe.file_type());
    match kind {
        Some(FileType::Flac) => "flac",
        Some(FileType::Mpeg) => "mp3",
        Some(FileType::Mp4) => "m4a",
        Some(FileType::Aac) => "aac",
        Some(FileType::Wav) => "wav",
        Some(FileType::Aiff) => "aiff",
        Some(FileType::Opus) => "opus",
        Some(FileType::Vorbis) => "ogg",
        _ => declared,
    }
    .to_owned()
}
fn stamp(path: &FsPath) -> anyhow::Result<(u64, SystemTime)> {
    let m = std::fs::metadata(path)?;
    Ok((m.len(), m.modified()?))
}
fn cancelled(cancel: &AtomicBool) -> anyhow::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(Deferred.into())
    } else {
        Ok(())
    }
}
fn copy_source(
    source: &FsPath,
    destination: &FsPath,
    cancel: &AtomicBool,
) -> anyhow::Result<String> {
    let mut input = std::fs::File::open(source)?;
    let mut output = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(destination)?;
    let mut bytes = [0u8; 64 * 1024];
    let mut hash = Sha256::new();
    loop {
        cancelled(cancel)?;
        let n = input.read(&mut bytes)?;
        if n == 0 {
            break;
        }
        output.write_all(&bytes[..n])?;
        hash.update(&bytes[..n]);
    }
    Ok(format!("{:x}", hash.finalize()))
}
fn cover_format(bytes: &[u8]) -> Option<(&'static str, MimeType)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(("png", MimeType::Png))
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(("jpg", MimeType::Jpeg))
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(("webp", MimeType::Unknown("image/webp".into())))
    } else {
        None
    }
}
fn tag(file:&mut lofty::file::TaggedFile, metadata:&Metadata)->anyhow::Result<Tag> {
    let tag_type = match file.file_type() {
        FileType::Flac => TagType::VorbisComments,
        FileType::Mpeg => TagType::Id3v2,
        FileType::Mp4 => TagType::Mp4Ilst,
        _ => bail!("此格式保留原字节并提供旁置元数据"),
    };
    if file.tag(tag_type).is_none() {
        file.insert_tag(Tag::new(tag_type));
    }
    let tag = file
        .tag_mut(tag_type)
        .context("missing writable audio tag")?;
    tag.set_title(metadata.track.title.clone());
    tag.set_artist(metadata.track.artist.clone());
    tag.set_album(metadata.track.album.clone());
    tag.insert_text(ItemKey::AlbumArtist, metadata.track.album_artist.clone());
    if metadata.track.track_number > 0 {
        tag.set_track(metadata.track.track_number)
    }
    if metadata.track.disc_number > 0 {
        tag.set_disk(metadata.track.disc_number)
    }
    if let Some(lyrics) = &metadata.lyrics {
        tag.insert_text(ItemKey::Lyrics, lyrics.clone());
    }
    if let Some(cover) = &metadata.cover {
        if let Some((_, mime)) = cover_format(cover) {
            tag.remove_picture_type(PictureType::CoverFront);
            tag.push_picture(Picture::new_unchecked(
                PictureType::CoverFront,
                Some(mime),
                None,
                cover.clone(),
            ));
        }
    }
    Ok(tag.clone())
}
fn write_tags(audio:&FsPath,metadata:&Metadata)->anyhow::Result<()> {
    let mut file=Probe::open(audio)?.guess_file_type()?.read()?;
    tag(&mut file,metadata)?.save_to_path(audio,WriteOptions::default())?;Ok(())
}
fn directory_size(directory: &FsPath) -> anyhow::Result<u64> {
    let mut size = 0u64;
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        let m = entry.metadata()?;
        if !m.is_file() {
            bail!("unexpected directory inside portable song")
        };
        size = size.saturating_add(m.len());
    }
    Ok(size)
}
fn remove_owned_directory(base: &FsPath, directory: &FsPath) -> anyhow::Result<()> {
    if !directory.exists() {
        return Ok(());
    }
    let base = base.canonicalize()?;
    let target = directory.canonicalize()?;
    if target.parent() != Some(base.as_path())
        || !target.starts_with(&base)
        || target.file_name() != directory.file_name()
    {
        bail!("portable cleanup target escaped its directory")
    }
    std::fs::remove_dir_all(target)?;
    Ok(())
}

fn move_sidecars(audio: &FsPath, destination: &FsPath) -> anyhow::Result<u64> {
    let parent=audio.parent().context("missing portable directory")?;
    std::fs::create_dir_all(destination)?;
    let mut size=0;
    for source in [parent.join("metadata.json"),audio.with_extension("lrc"),
        parent.join("cover.jpg"),parent.join("cover.png"),parent.join("cover.webp")] {
        let name=source.file_name().context("missing sidecar name")?;
        let path=destination.join(name);
        if source.try_exists()? {
            let pending=destination.join(format!(".{}.staging",name.to_string_lossy()));
            std::fs::copy(&source,&pending)?;
            std::fs::File::open(&pending)?.sync_all()?;
            std::fs::rename(pending,&path)?;
            std::fs::remove_file(source)?;
        }
        if path.is_file() { size+=std::fs::metadata(path)?.len(); }
    }
    Ok(size)
}

pub(crate) fn remove_sidecars(c:&rusqlite::Connection,id:&str)->anyhow::Result<()> {
    let path=c.query_row("SELECT sidecar_dir FROM cache_exports WHERE cache_id=?1",[id],
        |row|row.get::<_,Option<String>>(0)).optional()?.flatten();
    if let Some(path)=path {
        let directory=PathBuf::from(path);
        let root=directory.parent().context("missing sidecar root")?;
        anyhow::ensure!(valid_id(id)&&directory.is_absolute()&&directory.file_name().and_then(|name|name.to_str())==Some(id),
            "invalid sidecar directory");
        remove_owned_directory(root,&directory)?;
    }
    Ok(())
}
pub(crate) fn saved_export_root(path: &str, id: &str) -> anyhow::Result<PathBuf> {
    let path = PathBuf::from(path);
    let parent = path.parent().context("missing portable parent")?;
    let name = parent
        .file_name()
        .and_then(|v| v.to_str())
        .context("invalid portable directory")?;
    if name != id && name != format!("{id}.staging") {
        bail!("portable cleanup directory does not match cache ID")
    }
    let base = parent.parent().context("missing portable root")?;
    if !base.is_absolute() {
        bail!("invalid portable root")
    }
    Ok(base.to_owned())
}
pub(crate) fn in_album_directory(path: &FsPath, root: &FsPath) -> bool {
    path.strip_prefix(root.join("Albums")).is_ok_and(|relative| relative.components().count() == 3)
}

pub(crate) fn album_archive_root(path: &FsPath) -> Option<&FsPath> {
    let albums = path.ancestors().nth(3)?;
    if albums.file_name()?.to_str()? != "Albums" { return None; }
    albums.parent()
}
fn prepare_copy(
    entry: &Entry,
    root: &FsPath,
    metadata: &Metadata,
    budget: u64,
    cancel: &AtomicBool,
) -> anyhow::Result<(CopyResult, String, Option<String>)> {
    if !valid_id(&entry.id) || !format_safe(&entry.format) {
        bail!("invalid portable cache filename")
    }
    let before = stamp(&entry.source)?;
    if before.0 != entry.size || before.0 > budget {
        bail!("source size differs from complete cache")
    }
    std::fs::create_dir_all(root)?;
    let staging = root.join(format!("{}.staging", entry.id));
    remove_owned_directory(root, &staging)?;
    std::fs::create_dir(&staging)?;
    let actual_format = detected_format(&entry.source, &entry.format);
    let audio = staging.join(filename(&metadata.track, &actual_format));
    let (source_sha256,tag_error)=if before.0<=4*1024*1024 {
        let original=std::fs::read(&entry.source)?;let hash=format!("{:x}",Sha256::digest(&original));
        let mut memory=std::io::Cursor::new(original.clone());
        let result=(||->anyhow::Result<()>{let mut file=Probe::new(std::io::Cursor::new(&original)).guess_file_type()?.read()?;let tag=tag(&mut file,metadata)?;tag.save_to(&mut memory,WriteOptions::default())?;Ok(())})();
        let error=result.err().map(|_|"该格式使用旁置元数据".to_owned());
        let bytes=if error.is_none(){memory.into_inner()}else{original};
        if bytes.len() as u64>budget{bail!("tagged cache exceeds reserved capacity");}
        std::fs::write(&audio,bytes)?;(hash,error)
    }else{
        let hash=copy_source(&entry.source,&audio,cancel)?;
        let error = if before.0 > MAX_EMBED_FILE {
            Some("大文件使用旁置元数据以限制标签整理内存".into())
        } else if !matches!(actual_format.as_str(), "flac" | "mp3" | "m4a" | "mp4") {
            Some("此格式保留原字节并提供旁置元数据".into())
        } else if write_tags(&audio,metadata).is_err() {
            // A tag writer may have changed the copy before returning an error.
            copy_source(&entry.source,&audio,cancel)?;
            Some("该文件不能安全内嵌标签，使用旁置元数据".into())
        } else { None };
        (hash,error)
    };
    cancelled(cancel)?;
    if stamp(&entry.source)? != before {
        bail!("cache source changed during portable copy")
    }
    let size = directory_size(&staging)?;
    if size > budget {
        bail!("portable copy exceeds reserved cache capacity")
    }
    Ok((
        CopyResult {
            audio,
            size,
            embedded: tag_error.is_none(),
        },
        source_sha256,
        tag_error,
    ))
}

async fn playback_active(state: &AppState) -> bool {
    state.traffic.playback_waiting()||state.resources.over_budget()
}
async fn packet_hash(path: &FsPath, cancel: &AtomicBool) -> anyhow::Result<String> {
    let mut command =
        Command::new(std::env::var_os("RMUSIC_FFMPEG").unwrap_or_else(|| "ffmpeg".into()));
    command
        .args(["-nostdin", "-hide_banner", "-v", "error", "-i"])
        .arg(path)
        .args([
            "-map", "0:a:0", "-c:a", "copy", "-f", "hash", "-hash", "sha256", "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x08000000);
    let child = command.spawn()?;
    let output = child.wait_with_output();
    tokio::pin!(output);
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    loop {
        tokio::select! {output=&mut output=>{let output=output?;if !output.status.success()||output.stdout.len()>256{bail!("encoded audio checksum failed")};return Ok(String::from_utf8(output.stdout)?.trim().to_owned())},_=tick.tick()=>{cancelled(cancel)?;}}
    }
}
async fn metadata(state: &AppState, track: Track) -> Metadata {
    let id = track.id.clone();
    let mut lyrics = state
        .db
        .run(move |c| {
            Ok(
                c.query_row("SELECT lyrics FROM tracks WHERE id=?1", [id], |r| {
                    r.get::<_, Option<String>>(0)
                })?,
            )
        })
        .await
        .ok()
        .flatten();
    if lyrics.is_none() && track.source != "local" {
        if let Ok(Ok(result)) = tokio::time::timeout(
            Duration::from_secs(5),
            state.plugin.call(
                &track.source,
                "lyrics",
                json!({"track_id":track.id,"track":track,"provider_data":track.provider_data}),
            ),
        )
        .await
        {
            lyrics = result["text"].as_str().map(str::to_owned);
        }
    }
    lyrics = lyrics.filter(|text| !text.is_empty() && text.len() <= MAX_LYRICS);
    let mut cover = None;
    if let Some(url) = &track.cover_url {
        if let Some(id) = url.strip_prefix("/api/v1/artwork/") {
            if let Ok(image) = crate::artwork_recovery::source(state, id, false).await {
                let path = state.config.data.join("covers").join(&image.id);
                if tokio::fs::metadata(&path).await.is_ok_and(|meta| meta.len() <= MAX_COVER) {
                    cover = tokio::fs::read(path).await.ok();
                }
            }
        } else if let Some(id) = url
            .rsplit('/')
            .next()
            .filter(|id| id.len() == 64 && id.chars().all(|c| c.is_ascii_hexdigit()))
        {
            let path = state.config.data.join("covers").join(id);
            if tokio::fs::metadata(&path)
                .await
                .is_ok_and(|m| m.len() <= MAX_COVER)
            {
                cover = tokio::fs::read(path).await.ok();
            }
        } else if url.starts_with("https://") || url.starts_with("http://") {
            if let Ok(response) = state
                .http
                .get(url)
                .timeout(Duration::from_secs(5))
                .send()
                .await
            {
                if response.status().is_success()
                    && response.content_length().unwrap_or(0) <= MAX_COVER
                {
                    let mut bytes = Vec::new();
                    let mut stream = response.bytes_stream();
                    let mut valid = true;
                    while let Some(chunk) = stream.next().await {
                        match chunk {
                            Ok(chunk) => {
                                if bytes.len() + chunk.len() > MAX_COVER as usize {
                                    valid = false;
                                    break;
                                }
                                bytes.extend_from_slice(&chunk)
                            }
                            Err(_) => {
                                valid = false;
                                break;
                            }
                        }
                    }
                    if valid {
                        cover = Some(bytes);
                    }
                }
            }
        }
    }
    cover = cover.filter(|bytes| cover_format(bytes).is_some());
    Metadata {
        track,
        lyrics,
        cover,
    }
}

pub async fn queue_export(state: &AppState, id: &str, manual: bool) -> ApiResult<()> {
    if !valid_id(id) {
        return Err(ApiError::missing());
    }
    let _lock = state.cache_lock.lock().await;
    let id = id.to_owned();
    let queued=state.db.run(move|c|{
        if !c.query_row("SELECT EXISTS(SELECT 1 FROM cache_entries WHERE id=?1 AND complete=1)",[&id],|r|r.get::<_,bool>(0))?{return Ok(false)}
        if manual { c.execute("UPDATE cache_entries SET manual_retained=1 WHERE id=?1",[&id])?; }
        c.execute("INSERT INTO cache_exports(cache_id,status,size,updated_at)VALUES(?1,'pending',0,?2) ON CONFLICT(cache_id) DO UPDATE SET status=CASE WHEN status IN ('ready','writing') THEN status ELSE 'pending' END,error=NULL,updated_at=excluded.updated_at,
            finalize_single=CASE WHEN cache_exports.status='ready' AND cache_exports.error IS NOT NULL
                 AND EXISTS(SELECT 1 FROM cache_entries WHERE id=?1 AND single_file=1 AND content_etag IS NULL)
                 THEN 1 ELSE finalize_single END",params![id,chrono::Utc::now().timestamp()])?;Ok(true)
    }).await?;
    if !queued {
        return Err(ApiError::bad("仅完整缓存可生成便携副本"));
    }
    state.cache_exports_wake.notify_one();
    state.emit("cache", json!({}));
    Ok(())
}

async fn create_export(state: &AppState, entry: Entry) -> anyhow::Result<()> {
    let source = entry.source.to_str().context("cache source is not UTF-8")?;
    let Some(guard) = media::retain_path(state, source).await? else {
        return Err(Deferred.into());
    };
    let result = create_export_inner(state, entry.clone()).await;
    if let Err(error) = &result {
        if let Err(cleanup) =
            failed_export(state, &entry, error.downcast_ref::<Deferred>().is_some()).await
        {
            tracing::warn!(error=%cleanup,"portable export cleanup deferred; reserved quota retained")
        }
    }
    drop(guard);
    result
}

async fn create_export_inner(state: &AppState, entry: Entry) -> anyhow::Result<()> {
    if playback_active(state).await {
        return Err(Deferred.into());
    }
    let split = crate::cache_budget::split(state).await?;
    let root = state.portable_dir().await;
    if split {
        if !root.join(crate::cache_budget::ARCHIVE_MARKER).is_file()
            || !crate::cache_entries::check_capacity(state,crate::cache_budget::Tier::Archive,entry.size).await? {
            return Err(Deferred.into());
        }
    }
    let track = crate::library::get_track(state, entry.track_id.clone())
        .await
        .map_err(|error| anyhow::anyhow!(error.2))?;
    let metadata = metadata(state, track).await;
    let budget = entry
        .size
        .saturating_add(metadata.cover.as_ref().map_or(0, |b| b.len() as u64) * 2)
        .saturating_add(metadata.lyrics.as_ref().map_or(0, |t| t.len() as u64) * 2)
        .saturating_add(1024 * 1024);
    let staging = root.join(format!("{}.staging", entry.id));
    let final_dir = root.join(&entry.id);
    let (work, _memory_work) = {
        let _lock = state.cache_lock.lock().await;
        let id = entry.id.clone();
        let previous = state
            .db
            .run(move |c| {
                Ok(c.query_row(
                    "SELECT path,status FROM cache_exports WHERE cache_id=?1",
                    [id],
                    |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?)),
                )
                .optional()?)
            })
            .await?;
        if previous.as_ref().is_some_and(|row| row.1 == "ready") {
            return Ok(());
        }
        if previous.as_ref().is_some_and(|row| matches!(row.1.as_str(), "paused" | "cancelled")) {
            return Err(Deferred.into());
        }
        let previous_root = previous
            .as_ref()
            .and_then(|row| row.0.as_deref())
            .map(|path| saved_export_root(path, &entry.id))
            .transpose()?;
        let cleanup_root = root.clone();
        let cleanup_staging = staging.clone();
        let cleanup_final = final_dir.clone();
        let cleanup_id = entry.id.clone();
        tokio::task::spawn_blocking(move || {
            // Keep the old reservation until all files from an interrupted export are gone.
            if let Some(old) = previous_root.filter(|old| old != &cleanup_root) {
                remove_owned_directory(&old, &old.join(format!("{cleanup_id}.staging")))?;
                remove_owned_directory(&old, &old.join(&cleanup_id))?;
            }
            remove_owned_directory(&cleanup_root, &cleanup_staging)?;
            remove_owned_directory(&cleanup_root, &cleanup_final)
        })
        .await??;
        let id = entry.id.clone();
        state
            .db
            .run(move |c| {
                c.execute(
                    "UPDATE cache_exports SET size=0 WHERE cache_id=?1 AND status!='ready'",
                    [id],
                )?;
                Ok(())
            })
            .await?;
        if split && crate::cache_entries::tier_shortfall(state, crate::cache_budget::Tier::Archive, budget).await?.is_some() {
            return Err(Deferred.into());
        }
        let memory_work = if split { crate::cache_budget::memory_stage(state, budget).await? } else { None };
        let on_ssd = memory_work.is_none();
        let work = if !split { root.clone() } else if on_ssd {
            state.cache_dir().await.join(".archive-work")
        } else {
            state.memory_cache_directory.as_ref().unwrap().join(".archive-work")
        };
        if on_ssd && !media::ensure_capacity(state, budget).await? {
            return Err(Deferred.into());
        }
        let id = entry.id.clone();
        let path = staging
            .join(filename(&metadata.track, &entry.format))
            .to_string_lossy()
            .into_owned();
        let ssd_work = split.then(|| work.to_string_lossy().into_owned());
        state.db.run(move|c|{c.execute("INSERT INTO cache_exports(cache_id,path,size,status,updated_at,ssd_reserved,ssd_work)
            VALUES(?1,?2,?3,'writing',?4,?5,?6) ON CONFLICT(cache_id)DO UPDATE SET
            path=excluded.path,size=excluded.size,status='writing',error=NULL,updated_at=excluded.updated_at,
            ssd_reserved=excluded.ssd_reserved,ssd_work=excluded.ssd_work",
            params![id,path,budget as i64,chrono::Utc::now().timestamp(),if split && on_ssd {budget as i64}else{0},ssd_work])?;Ok(())}).await?;
        (work, memory_work)
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let check_cancel = cancel.clone();
    let check_state = state.clone();
    let check_id=entry.id.clone();
    let _watcher = CancelWatcher(tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_millis(250));
        loop {
            tick.tick().await;
            let key=check_id.clone();let stopped=check_state.db.run(move|c|Ok(c.query_row("SELECT status IN ('paused','cancelled') FROM cache_exports WHERE cache_id=?1",[key],|r|r.get::<_,bool>(0))?)).await.unwrap_or(true);
            if stopped||check_state.resources.over_budget() {
                check_cancel.store(true, Ordering::Relaxed);
                break;
            }
        }
    }));
    let before = stamp(&entry.source)?;
    let prepared = {
        let entry = entry.clone();
        let root = work.clone();
        let cancel = cancel.clone();
        let metadata = metadata;
        tokio::task::spawn_blocking(move || {
            let result = prepare_copy(&entry, &root, &metadata, budget, &cancel);
            (result, metadata)
        })
        .await?
    };
    let (mut copy, source_sha256, tag_error) = prepared.0?;
    let metadata = prepared.1;
    let packet_sha256 = if copy.embedded {
        let original = packet_hash(&entry.source, &cancel).await?;
        let tagged = packet_hash(&copy.audio, &cancel).await?;
        if original != tagged {
            bail!("tagging changed encoded audio; original cache retained")
        }
        Some(original)
    } else {
        None
    };
    cancelled(&cancel)?;
    if stamp(&entry.source)? != before {
        bail!("cache source changed during tag verification")
    }
    let result = {
        let audio = copy.audio.clone();
        let source = entry.source.clone();
        let source_before = before;
        let cancel = cancel.clone();
        let dir = work.join(format!("{}.staging", entry.id));
        let format = copy
            .audio
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or(&entry.format)
            .to_owned();
        tokio::task::spawn_blocking(move||->anyhow::Result<u64>{
            if let Some(lyrics)=&metadata.lyrics{std::fs::write(audio.with_extension("lrc"),lyrics)?;}
            if let Some(cover)=&metadata.cover{if let Some((ext,_))=cover_format(cover){std::fs::write(dir.join(format!("cover.{ext}")),cover)?;}}
            let audio_stamp = stamp(&audio)?;
            let audio_sha256 = if copy.embedded { hash_file(&audio,&cancel)? } else { source_sha256.clone() };
            if stamp(&audio)? != audio_stamp { bail!("portable audio changed before publication"); }
            let manifest=json!({"version":1,"audio_sha256":audio_sha256,"audio_size":audio_stamp.0,"audio_modified_ns":modified_ns(audio_stamp.1)?,
"title":metadata.track.title,"artist":metadata.track.artist,"album":metadata.track.album,"album_artist":metadata.track.album_artist,"track_number":metadata.track.track_number,"disc_number":metadata.track.disc_number,"recording_id":metadata.track.recording_id,"source":metadata.track.source,"format":format,"sample_rate":metadata.track.sample_rate,"bit_depth":metadata.track.bit_depth,"integrated_lufs":metadata.track.integrated_lufs,"embedded":copy.embedded,"tag_note":tag_error,"source_sha256":source_sha256,"encoded_audio_sha256":packet_sha256,"exported_at":chrono::Utc::now().timestamp()});
            let json=serde_json::to_vec_pretty(&manifest)?;if json.len()>1024*1024{bail!("portable metadata is too large")};std::fs::write(dir.join("metadata.json"),json)?;
            cancelled(&cancel)?;if stamp(&source)?!=source_before{bail!("cache source changed before export publication")}
            let size=directory_size(&dir)?;if size>budget{bail!("portable export exceeds reserved capacity")};
            for file in std::fs::read_dir(&dir)?{std::fs::OpenOptions::new().write(true).open(file?.path())?.sync_all()?;}
            Ok(size)
        }).await??
    };
    let mut sidecar_dir=None;
    if split {
        let from = work.join(format!("{}.staging", entry.id));
        let archive = staging.clone();
        let cancel = cancel.clone();
        let base = work.clone();
        let audio=copy.audio.clone();
        let name=audio.file_name().context("缺少入库文件名")?.to_owned();
        let assets=state.config.data.join("archive-sidecars").join(&entry.id);
        let destination=assets.clone();
        let archived_bytes=tokio::task::spawn_blocking(move || -> anyhow::Result<u64> {
            cancelled(&cancel)?;
            if !archive.parent().is_some_and(|root| root.join(crate::cache_budget::ARCHIVE_MARKER).is_file()) {
                return Err(Deferred.into());
            }
            std::fs::create_dir(&archive)?;
            let mut input=std::fs::File::open(&audio)?;
            let mut output=std::fs::OpenOptions::new().create_new(true).write(true).open(archive.join(name))?;
            let size=std::io::copy(&mut input,&mut output)?;
            output.set_times(std::fs::FileTimes::new().set_modified(input.metadata()?.modified()?))?;
            output.sync_all()?;
            cancelled(&cancel)?;
            move_sidecars(&audio,&destination)?;
            remove_owned_directory(&base, &from)?;
            Ok(size)
        }).await??;
        copy.audio = staging.join(copy.audio.file_name().context("缺少入库文件名")?);
        copy.size=archived_bytes;
        sidecar_dir=Some(assets.to_string_lossy().into_owned());
    } else {
        copy.size=result;
    }
    {
        let _lock = state.cache_lock.lock().await;
        if final_dir.exists() {
            bail!("portable destination already exists")
        }
        tokio::fs::rename(&staging, &final_dir).await?;
        let id = entry.id.clone();
        let path = final_dir
            .join(copy.audio.file_name().context("missing audio filename")?)
            .to_string_lossy()
            .into_owned();
        let size = copy.size;
        state.db.run(move|c|{c.execute("UPDATE cache_exports SET path=?1,size=?2,status='ready',error=NULL,updated_at=?3,ssd_reserved=0,ssd_work=NULL,sidecar_dir=?5,finalize_single=COALESCE((SELECT single_file FROM cache_entries WHERE id=?4),0) WHERE cache_id=?4",params![path,size as i64,chrono::Utc::now().timestamp(),id,sidecar_dir])?;Ok(())}).await?;
    }
    state.emit("cache", json!({}));
    Ok(())
}

fn hash_file(path: &FsPath, cancel: &AtomicBool) -> anyhow::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        cancelled(cancel)?;
        let count = file.read(&mut buffer)?;
        if count == 0 { break; }
        hash.update(&buffer[..count]);
    }
    Ok(format!("{:x}",hash.finalize()))
}

fn modified_ns(time: SystemTime) -> anyhow::Result<String> {
    Ok(time.duration_since(SystemTime::UNIX_EPOCH)?.as_nanos().to_string())
}

fn portable_hash(path: &FsPath, sidecar_dir: Option<&FsPath>) -> anyhow::Result<(String,(u64,SystemTime))> {
    let before = stamp(path)?;
    let manifest = sidecar_dir.or_else(||path.parent()).context("portable audio directory missing")?.join("metadata.json");
    let metadata = match std::fs::read(manifest) {
        Ok(bytes) => serde_json::from_slice::<serde_json::Value>(&bytes)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => serde_json::Value::Null,
        Err(error) => return Err(error.into()),
    };
    let hash = if let Some(digest) = metadata["audio_sha256"].as_str() {
        let modified = modified_ns(before.1)?;
        anyhow::ensure!(digest.len()==64 && digest.bytes().all(|value| value.is_ascii_hexdigit())
            && metadata["audio_size"]==before.0 && metadata["audio_modified_ns"]==modified,
            "portable audio changed since creation");
        digest.to_owned()
    } else {
        // An already exported file may predate the checksum in the manifest.
        hash_file(path,&AtomicBool::new(false))?
    };
    anyhow::ensure!(stamp(path)?==before,"portable audio changed during validation");
    Ok((hash,before))
}

pub(crate) async fn finalize_single(state:&AppState)->anyhow::Result<bool> {
    let active = {
        let reading = state.cache_active.lock().await;
        serde_json::to_string(&reading.keys().collect::<Vec<_>>())?
    };
    let archive = if crate::cache_budget::split(state).await? {
        let root = state.portable_dir().await;
        if !root.join(crate::cache_budget::ARCHIVE_MARKER).is_file() { return Ok(false); }
        Some(format!("{}/", root.display()))
    } else { None };
    let entry=state.db.read(move |c|Ok(c.query_row(
        "SELECT c.id,c.path,e.path,e.size,c.track_id,e.sidecar_dir FROM cache_entries c
        JOIN cache_exports e ON e.cache_id=c.id
        WHERE c.complete=1 AND c.single_file=1 AND e.status='ready' AND e.finalize_single=1
          AND c.id NOT IN (SELECT value FROM json_each(?1))
          AND (?2 IS NULL OR substr(e.path,1,length(?2))=?2)
        ORDER BY e.updated_at,c.id LIMIT 1",
        params![active,archive],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,i64>(3)?,r.get::<_,String>(4)?,r.get::<_,Option<String>>(5)?))).optional()?)).await?;
    let Some((id,source,target,total,track_id,sidecar_dir))=entry else{return Ok(false);};
    let result = publish_single(state,&id,&source,&target,total,track_id,sidecar_dir.map(PathBuf::from)).await;
    if let Err(error) = &result {
        let key = id.clone();
        let message = format!("便携缓存归并失败：{error}");
        state.db.run(move |c| {
            c.execute("UPDATE cache_exports SET finalize_single=0,error=?2 WHERE cache_id=?1 AND path=?3 AND finalize_single=1",
                params![key,message,target])?;
            Ok(())
        }).await?;
    }
    result
}

async fn publish_single(state:&AppState,id:&str,source:&str,target:&str,total:i64,track_id:String,sidecar_dir:Option<PathBuf>)->anyhow::Result<bool> {
    let source=PathBuf::from(source);let target=PathBuf::from(target);
    if !valid_id(id)||!source.is_absolute()||source.file_name().and_then(|n|n.to_str())!=Some(id) {bail!("canonical cache paths do not match the managed layout");}
    let export_root = saved_export_root(target.to_str().context("output path is not UTF-8")?, id)?;
    if state.cache_active.lock().await.contains_key(id) { return Ok(false); }
    // A finished HDD copy is still usable if its temporary original disappeared on restart.
    let source_stamp = match std::fs::metadata(&source) {
        Ok(info) if info.is_file() => Some((info.len(),info.modified()?)),
        Ok(_) => bail!("canonical cache source is not a file"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    let original=crate::library::get_track(state,track_id).await.map_err(|e|anyhow::anyhow!(e.2))?;
    let prepared = target.clone();
    let manifest_dir=sidecar_dir.clone();
    let (hash, after) = tokio::task::spawn_blocking(move || portable_hash(&prepared,manifest_dir.as_deref())).await??;
    let bytes = after.0;
    let etag = format!("\"cache-{hash}\"");
    let prepared=target.clone();let data=state.config.data.clone();
    // Preserve the cached track ID previously derived from the portable export path.
    let local_id=crate::auth::hash(&target.to_string_lossy());
    let (mut local,lyrics)=tokio::task::spawn_blocking(move||{
        let (track,lyrics)=crate::library::probe_track(&prepared,&local_id,prepared.extension().and_then(|v|v.to_str()).unwrap_or(""),&data)?;
        let lyrics=sidecar_dir.and_then(|directory|prepared.file_name().map(|name|directory.join(name).with_extension("lrc")))
            .and_then(|path|std::fs::read_to_string(path).ok()).or(lyrics);
        Ok::<_,anyhow::Error>((track,lyrics))
    }).await??;
    let _lock=state.cache_lock.lock().await;
    if state.cache_active.lock().await.contains_key(id) { return Ok(false); }
    let unchanged = match source_stamp {
        Some(expected) => stamp(&source)? == expected,
        None => source.metadata().is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound),
    };
    if stamp(&target)? != after || !unchanged || total < bytes as i64 {
        bail!("canonical cache files changed");
    }
    let id = id.to_owned();
    local.recording_id=original.recording_id.clone();local.provider_data=original.provider_data.clone();local.provider_data["cached_from"]=json!({"track_id":original.provider_data["cached_from"]["track_id"].as_str().unwrap_or(&original.id),"source":original.provider_data["cached_from"]["source"].as_str().unwrap_or(&original.source),"cache_id":id});
    let quality_id=id.clone();let quality=state.db.run(move|c|Ok(c.query_row("SELECT data FROM cache_quality WHERE cache_id=?1",[quality_id],|r|r.get::<_,String>(0)).optional()?)).await?;if let Some(quality)=quality{local.provider_data["cache_quality"]=serde_json::from_str(&quality)?;}
    let mtime=after.1.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
    let old_size=source_stamp.map_or(0,|stamp| stamp.0);
    let old=source.to_string_lossy().into_owned();let root=source.parent().context("cache parent missing")?.to_string_lossy().into_owned();
    let extension = target.extension().and_then(|value| value.to_str()).context("missing audio extension")?;
    let organized = album_audio(&original, &export_root, extension);
    let parent = organized.parent().context("missing album directory")?;
    tokio::fs::create_dir_all(parent).await?;
    // Publish without copying audio. Retire the former export link after the database commit.
    let organized = match tokio::fs::hard_link(&target, &organized).await {
        Ok(()) => organized,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            let stem = organized.file_stem().and_then(|value| value.to_str()).context("missing song name")?;
            let path = parent.join(format!("{stem} [{id}].{extension}"));
            match tokio::fs::hard_link(&target, &path).await {
                Ok(()) => path,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    bail!("album song path is already occupied");
                }
                Err(error) => return Err(error.into()),
            }
        }
        Err(error) => return Err(error.into()),
    };
    let path=organized.to_string_lossy().into_owned();
    let export_path = target.to_string_lossy().into_owned();
    let export_directory = target.parent().context("missing portable directory")?.to_string_lossy().into_owned();
    let published=local.clone();
    let result = state.db.run(move|c|{let tx=c.transaction()?;
        let current=tx.query_row("SELECT path FROM cache_entries WHERE id=?1",[&id],|r|r.get::<_,String>(0))?;if current!=old{bail!("canonical cache source changed");}
        tx.execute("INSERT INTO cache_retired(path,root,size,volatile)
            SELECT ?1,?2,?3,volatile FROM cache_entries WHERE id=?4",params![old,root,old_size as i64,id])?;
        tx.execute("INSERT INTO cache_retired(path,root,size) VALUES(?1,?2,0)",params![export_path,export_directory])?;
        tx.execute("UPDATE cache_entries SET path=?2,size=?3,total_size=?3,allocated_size=?3,ranges=?4,content_etag=?5,volatile=0 WHERE id=?1",params![id,path,bytes as i64,json!([[0,bytes]]).to_string(),etag])?;
        tx.execute("UPDATE cache_exports SET size=?2,finalize_single=0 WHERE cache_id=?1",params![id,total-bytes as i64])?;
        crate::library::upsert(&tx,&local,Some(&path),None,mtime,bytes,None,lyrics.as_deref())?;
        tx.commit()?;Ok(())
    }).await;
    if let Err(error) = result {
        let _ = tokio::fs::remove_file(organized).await;
        return Err(error);
    }
    drop(_lock);crate::cache_versions::consider(state,published).await?;cleanup_retired(state).await?;state.emit("cache",json!({}));state.emit("library",json!({}));Ok(true)
}
pub(crate) async fn cleanup_retired(state:&AppState)->anyhow::Result<()> {
    let _lock=state.cache_lock.lock().await;
    let entries=state.db.run(|c|{let mut q=c.prepare("SELECT path,root FROM cache_retired")?;let rows=q.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;Ok(rows)}).await?;
    for(path,root)in entries {let source=PathBuf::from(&path);let root=PathBuf::from(root);
        let raw = source.file_name().and_then(|n|n.to_str()).is_some_and(valid_id);
        let portable = root.file_name().and_then(|n|n.to_str()).is_some_and(valid_id)
            && source.extension().and_then(|ext|ext.to_str()).is_some_and(format_safe);
        if !source.is_absolute() || source.parent()!=Some(root.as_path()) || !(raw || portable) {bail!("retired cache path escaped its recorded root");}
        match tokio::fs::symlink_metadata(&source).await {
            Ok(stat)=>{if !stat.is_file()||stat.file_type().is_symlink(){bail!("retired cache must be a regular file");}let resolved=tokio::fs::canonicalize(&source).await?;let root=tokio::fs::canonicalize(&root).await?;if resolved.parent()!=Some(root.as_path()){bail!("retired cache resolved outside its root");}if let Err(error)=tokio::fs::remove_file(&resolved).await {tracing::debug!(%error,"retired cache still in use");continue;}}
            Err(error) if error.kind()==std::io::ErrorKind::NotFound=>{},Err(error)=>return Err(error.into()),
        }
        if portable { let _=tokio::fs::remove_dir(root).await; }
        state.db.run(move|c|{c.execute("DELETE FROM cache_retired WHERE path=?1",[path])?;Ok(())}).await?;
    }Ok(())
}

pub(crate) async fn recover_exports(state: &AppState) -> anyhow::Result<u64> {
    let _lock = state.cache_lock.lock().await;
    let active = state.cache_active.lock().await;
    let rows = state.db.read(|c| Ok(c.prepare("SELECT cache_id,path,ssd_work,size,ssd_reserved FROM cache_exports
        WHERE status='writing' OR (status!='ready' AND ssd_reserved>0)")?.query_map([], |r| {
        Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,Option<String>>(2)?,r.get::<_,i64>(3)?.max(0) as u64,r.get::<_,i64>(4)?.max(0) as u64))
    })?.collect::<rusqlite::Result<Vec<_>>>()?)).await?;
    let mut released = 0;
    for (id, path, work, archive_bytes, ssd_bytes) in rows {
        if active.contains_key(&id) || !valid_id(&id) { continue; }
        let ready = tokio::task::spawn_blocking({
            let id = id.clone();
            move || -> anyhow::Result<()> {
                if let Some(work) = work.map(PathBuf::from) {
                    if work.is_absolute() && work.file_name().is_some_and(|name| name == ".archive-work") {
                        remove_owned_directory(&work, &work.join(format!("{id}.staging")))?;
                    }
                }
                if let Some(path) = path {
                    let base = saved_export_root(&path, &id)?;
                    if ssd_bytes != 0 && !base.join(crate::cache_budget::ARCHIVE_MARKER).is_file() {
                        bail!("archive volume is unavailable");
                    }
                    remove_owned_directory(&base, &base.join(format!("{id}.staging")))?;
                    remove_owned_directory(&base, &base.join(&id))?;
                }
                Ok(())
            }
        }).await?;
        if let Err(error) = ready {
            tracing::warn!(%error,"interrupted archive cleanup retained its reservation");
            continue;
        }
        state.db.run(move |c| Ok(c.execute("UPDATE cache_exports SET size=0,ssd_reserved=0,ssd_work=NULL,
            status=CASE WHEN status='writing' THEN 'pending' ELSE status END WHERE cache_id=?1 AND status!='ready'", [id])?)).await?;
        released += archive_bytes + ssd_bytes;
    }
    Ok(released)
}

async fn relocate_archived_sidecars(state:&AppState) -> anyhow::Result<()> {
    if !crate::cache_budget::split(state).await? {return Ok(());}
    let archive=state.portable_dir().await;
    if !archive.join(crate::cache_budget::ARCHIVE_MARKER).is_file() {return Ok(());}
    let _lock=state.cache_lock.lock().await;
    let rows=state.db.read(|c|Ok(c.prepare(
        "SELECT cache_id,path FROM cache_exports WHERE status='ready' AND path IS NOT NULL AND sidecar_dir IS NULL")?
        .query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?)).await?;
    let assets=state.config.data.join("archive-sidecars");
    for (id,path) in rows {
        if !valid_id(&id)||!saved_export_root(&path,&id).is_ok_and(|root|root==archive) {continue;}
        let source=PathBuf::from(path);
        let destination=assets.join(&id);
        let directory=destination.to_string_lossy().into_owned();
        let moved=tokio::task::spawn_blocking(move||{
            let size=move_sidecars(&source,&destination)?;
            if let Some(parent)=source.parent() {let _=std::fs::remove_dir(parent);}
            Ok::<_,anyhow::Error>(size)
        }).await?;
        match moved {
            Ok(size)=>{state.db.run(move|c|Ok(c.execute("UPDATE cache_exports SET sidecar_dir=?2,size=MAX(0,size-?3)
                WHERE cache_id=?1 AND sidecar_dir IS NULL",params![id,directory,size as i64])?)).await?;}
            Err(error)=>tracing::warn!(%error,"archive sidecar relocation deferred"),
        }
    }
    Ok(())
}

pub fn spawn(state: AppState) {
    tokio::spawn(crate::traffic::BACKGROUND.scope(true,async move {
        const IDLE: Duration = Duration::from_secs(600);
        const RETRY: Duration = Duration::from_secs(30);
        if let Err(error)=relocate_archived_sidecars(&state).await {
            tracing::warn!(%error,"archive sidecar relocation deferred");
        }
        state.cache_exports_wake.notify_one();
        let mut delay = IDLE;
        loop {
            tokio::select! {
                _ = state.db.stopped() => break,
                _ = state.cache_exports_wake.notified() => {},
                _ = tokio::time::sleep(delay) => {},
            }
            delay = RETRY;
            if !crate::cache_policy::enabled(&state).await {
                delay = IDLE;
                continue;
            }
            if playback_active(&state).await { continue; }
            let Ok(_resource)=state.resources.background(&state,16*1024*1024,false).await else{continue;};
            let Ok(_worker) = WORKER.try_lock() else { continue; };
            if let Err(error)=cleanup_retired(&state).await {tracing::warn!(%error,"retired cache cleanup deferred");}
            if let Err(error)=crate::cache_versions::cleanup(&state).await{tracing::warn!(%error,"better cache replacement deferred");}
            match finalize_single(&state).await {Ok(true)=>{state.cache_exports_wake.notify_one();continue;},Err(error)=>tracing::warn!(%error,"single cache publication deferred"),_=>{}}
            let entries=state.db.read(|c| pending_exports(c)).await;
            let Ok(entries) = entries else { continue };
            if entries.is_empty() {
                delay = if state.db.read(|c| Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM cache_exports WHERE status='pending')",[],|r|r.get::<_,bool>(0))?)).await.unwrap_or(false) { RETRY } else { IDLE };
                continue;
            }
            for entry in entries {
                match create_export(&state, entry).await {
                    Ok(()) => { state.cache_exports_wake.notify_one(); break; }
                    Err(error) if error.downcast_ref::<Deferred>().is_some() => continue,
                    Err(error) => tracing::warn!(%error,"portable cache generation failed"),
                }
            }
        }
    }));
}

fn pending_exports(c: &rusqlite::Connection) -> anyhow::Result<Vec<Entry>> {
    let mut query=c.prepare("SELECT c.id,c.track_id,c.path,c.total_size,c.format FROM cache_entries c
        LEFT JOIN cache_exports e ON e.cache_id=c.id WHERE c.complete=1 AND
        ((c.single_file=1 AND e.cache_id IS NULL AND NOT EXISTS(SELECT 1 FROM settings WHERE key='archive_limit_bytes'))
        OR (e.status='pending' AND (e.error IS NULL OR e.updated_at<=unixepoch()-30)))
        ORDER BY e.updated_at,c.last_access DESC,c.id LIMIT 32")?;
    let entries=query.query_map([],|r|Ok(Entry{id:r.get(0)?,track_id:r.get(1)?,source:r.get::<_,String>(2)?.into(),size:r.get::<_,i64>(3)?as u64,format:r.get(4)?}))?
        .collect::<Result<Vec<_>,_>>()?;
    Ok(entries)
}

async fn failed_export(state: &AppState, entry: &Entry, deferred: bool) -> anyhow::Result<()> {
    let _lock = state.cache_lock.lock().await;
    let id = entry.id.clone();
    let saved = state
        .db
        .run(move |c| {
            Ok(c.query_row(
                "SELECT path,size,status,ssd_work,ssd_reserved FROM cache_exports WHERE cache_id=?1",
                [id],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, i64>(1)? as u64,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                },
            )
            .optional()?)
        })
        .await?;
    if saved.as_ref().is_some_and(|row| row.2 == "ready") {
        return Ok(());
    }
    let root = if let Some(path) = saved.as_ref().and_then(|row| row.0.as_ref()) {
        saved_export_root(path, &entry.id)?
    } else {
        state.cache_dir().await.join("portable")
    };
    let staging = root.join(format!("{}.staging", entry.id));
    let final_dir = root.join(&entry.id);
    let work = saved.as_ref().and_then(|row| row.3.as_ref()).map(PathBuf::from);
    let cleaned = tokio::task::spawn_blocking(move || {
        if let Some(work) = work {
            if !root.join(crate::cache_budget::ARCHIVE_MARKER).is_file() {
                bail!("archive volume is unavailable");
            }
            if work.file_name().is_some_and(|name| name == ".archive-work") && work.is_absolute() {
                remove_owned_directory(&work, &work.join(staging.file_name().context("missing staging name")?))?;
            }
        }
        remove_owned_directory(&root, &staging)?;
        remove_owned_directory(&root, &final_dir)
    })
    .await?
    .is_ok();
    let reserved = if cleaned {
        0
    } else {
        saved.as_ref().map_or(entry.size, |row| row.1)
    };
    let status = if deferred { "pending" } else { "failed" };
    let message = if deferred {
        "等待播放空闲、归档盘可用或腾出空间"
    } else {
        "便携副本生成失败，原始缓存保留"
    };
    let id = entry.id.clone();
    state.db.run(move|c|{if !c.query_row("SELECT EXISTS(SELECT 1 FROM cache_entries WHERE id=?1)",[&id],|r|r.get::<_,bool>(0))?{return Ok(())}c.execute("INSERT INTO cache_exports(cache_id,size,status,error,updated_at)VALUES(?1,?2,?3,?4,?5) ON CONFLICT(cache_id)DO UPDATE SET size=excluded.size,status=CASE WHEN status IN ('paused','cancelled') THEN status ELSE excluded.status END,error=excluded.error,updated_at=excluded.updated_at,ssd_reserved=CASE WHEN ?6 THEN 0 ELSE ssd_reserved END,ssd_work=CASE WHEN ?6 THEN NULL ELSE ssd_work END",params![id,reserved as i64,status,message,chrono::Utc::now().timestamp(),cleaned])?;Ok(())}).await?;
    Ok(())
}

#[derive(Deserialize, Default)]
pub struct ExportQuery {
    pub ticket: Option<String>,
    pub asset: Option<String>,
}
pub async fn file(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<ExportQuery>,
    headers: HeaderMap,
    method: Method,
) -> ApiResult<Response> {
    if !valid_id(&id) {
        return Err(ApiError::missing());
    }
    media::authorize(
        &state,
        &headers,
        &media::TicketQuery {
            ticket: query.ticket,
        },
        &format!("cache:{id}"),
    )
    .await?;
    let lock = state.cache_lock.lock().await;
    let cid = id.clone();
    let paths=state.db.run(move|c|Ok(c.query_row("SELECT e.path,CASE WHEN c.content_etag IS NULL THEN e.path ELSE c.path END,e.sidecar_dir FROM cache_exports e JOIN cache_entries c ON c.id=e.cache_id WHERE e.cache_id=?1 AND e.status='ready' AND c.complete=1",[cid],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<String>>(2)?))).optional()?)).await?;
    let Some((path, canonical_audio, sidecar_dir)) = paths else {
        drop(lock);
        queue_export(&state, &id, false).await?;
        return Err(ApiError(
            StatusCode::CONFLICT,
            "export_pending".into(),
            "便携副本尚未生成，空闲时会自动处理".into(),
        ));
    };
    let audio = PathBuf::from(path);
    let parent = audio.parent().ok_or_else(ApiError::missing)?;
    let asset = query.asset.as_deref().unwrap_or("audio");
    let assets = sidecar_dir.as_deref().map(FsPath::new).unwrap_or(parent);
    let path = match asset {
        "audio" => PathBuf::from(canonical_audio),
        "metadata" => assets.join("metadata.json"),
        "lyrics" => assets.join(audio.file_name().ok_or_else(ApiError::missing)?).with_extension("lrc"),
        "cover" => ["jpg", "png", "webp"]
            .into_iter()
            .map(|ext| assets.join(format!("cover.{ext}")))
            .find(|p| p.is_file())
            .ok_or_else(ApiError::missing)?,
        _ => return Err(ApiError::bad("无效便携文件类型")),
    };
    let canonical = path.canonicalize().map_err(|_| ApiError::missing())?;
    let export_root = saved_export_root(&audio.to_string_lossy(), &id).map_err(|_| ApiError::missing())?;
    let organized_audio = asset == "audio" && in_album_directory(&canonical,&export_root.canonicalize().map_err(|_| ApiError::missing())?);
    let directory=if asset=="audio" {parent} else {assets};
    if !organized_audio && canonical.parent() != Some(directory.canonicalize().map_err(|_| ApiError::missing())?.as_path()) {
        return Err(ApiError::missing());
    }
    let mut input = tokio::fs::File::open(&canonical)
        .await
        .map_err(|_| ApiError::missing())?;
    let stat = input.metadata().await.map_err(anyhow::Error::from)?;
    let total = stat.len();
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let (start, end, partial) = media::range(range, total).map_err(|_| {
        ApiError(
            StatusCode::RANGE_NOT_SATISFIABLE,
            "invalid_range".into(),
            "文件Range超出范围".into(),
        )
    })?;
    input
        .seek(std::io::SeekFrom::Start(start))
        .await
        .map_err(anyhow::Error::from)?;
    *state
        .cache_active
        .lock()
        .await
        .entry(id.clone())
        .or_default() += 1;
    let guard = Active {
        state: state.clone(),
        id: id.clone(),
    };
    drop(lock);
    let stream =
        tokio_util::io::ReaderStream::with_capacity(input.take(end - start + 1), 64 * 1024);
    let stream = futures_util::stream::unfold((stream, guard), |(mut stream, guard)| async move {
        stream.next().await.map(|chunk| (chunk, (stream, guard)))
    });
    let name = canonical
        .file_name()
        .and_then(|v| v.to_str())
        .unwrap_or("music");
    let encoded = url::form_urlencoded::byte_serialize(name.as_bytes()).collect::<String>().replace('+', "%20");
    let mime = mime_guess::from_path(&canonical)
        .first_or_octet_stream()
        .to_string();
    let mut response = Response::builder()
        .status(if partial {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        })
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_LENGTH, (end - start + 1).to_string())
        .header(header::ACCEPT_RANGES, "bytes")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename*=UTF-8''{encoded}"),
        )
        .header(header::CACHE_CONTROL, "private, no-cache")
        .header("X-RMusic-Portable", "true");
    if partial {
        response = response.header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{end}/{total}"),
        );
    }
    response
        .body(if method == Method::HEAD {
            Body::empty()
        } else {
            Body::from_stream(stream)
        })
        .map_err(anyhow::Error::from)
        .map_err(ApiError::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn track(format: &str) -> Track {
        Track {
            id: "song".into(),
            title: "晚风 / Live".into(),
            artist: "测试艺术家".into(),
            album: "测试专辑".into(),
            album_artist: "测试艺术家".into(),
            duration: 0.1,
            track_number: 2,
            disc_number: 1,
            source: "local".into(),
            format: format.into(),
            sample_rate: 48000,
            bit_depth: 24,
            channels: 2,
            bitrate: 0,
            cover_url: None,
            recording_id: "recording".into(),
            available: true,
            created_at: 0,
            integrated_lufs: None,
            provider_data: json!({}),
        }
    }
    fn pcm(path: &FsPath) -> Vec<u8> {
        let result = std::process::Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-i"])
            .arg(path)
            .args(["-map", "0:a:0", "-f", "s32le", "pipe:1"])
            .output()
            .unwrap();
        assert!(result.status.success());
        result.stdout
    }
    #[test]
    fn flac_mp3_m4a_tags_preserve_every_decoded_sample_and_original_bytes() {
        for (format, codec) in [("flac", "flac"), ("mp3", "libmp3lame"), ("m4a", "aac")] {
            let directory = tempfile::tempdir().unwrap();
            let source = directory.path().join(format!("input.{format}"));
            assert!(std::process::Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "aevalsrc=0.1*sin(2*PI*997*t):s=48000:d=0.1",
                    "-c:a",
                    codec
                ])
                .arg(&source)
                .status()
                .unwrap()
                .success());
            let before = std::fs::read(&source).unwrap();
            let before_pcm = pcm(&source);
            let entry = Entry {
                id: "cache-id".into(),
                track_id: "song".into(),
                size: before.len() as u64,
                source: source.clone(),
                format: format.into(),
            };
            let cover=data_encoding::BASE64.decode(b"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aZwAAAABJRU5ErkJggg==").unwrap();
            let metadata = Metadata {
                track: track(format),
                lyrics: Some("[00:00.00]晚风".into()),
                cover: Some(cover.clone()),
            };
            let (copy, _, note) = prepare_copy(
                &entry,
                &directory.path().join("portable"),
                &metadata,
                1024 * 1024,
                &AtomicBool::new(false),
            )
            .unwrap();
            assert!(copy.embedded, "{format}: {note:?}");
            assert_eq!(before, std::fs::read(source).unwrap());
            assert_eq!(before_pcm, pcm(&copy.audio));
            let tagged = Probe::open(&copy.audio).unwrap().read().unwrap();
            let tag = tagged.primary_tag().unwrap();
            assert_eq!(tag.title().as_deref(), Some("晚风 / Live"));
            assert_eq!(tag.get_string(&ItemKey::Lyrics), Some("[00:00.00]晚风"));
            assert_eq!(tag.pictures()[0].data(), cover);
        }
    }
    #[test]
    fn portable_filename_and_cleanup_stay_inside_cache_root() {
        let mut t = track("flac");
        t.title = "../../CON:bad?\\name".into();
        let name = filename(&t, "flac");
        assert!(
            !name.contains('/')
                && !name.contains('\\')
                && !name.contains(':')
                && !name.contains('?')
        );
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        assert!(remove_owned_directory(root.path(), outside.path()).is_err());
        assert!(outside.path().exists());
    }

    async fn fixture() -> (tempfile::TempDir, AppState, Entry) {
        let directory = tempfile::tempdir().unwrap();
        let cache = directory.path().join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let source = cache.join("cache-id");
        assert!(std::process::Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "aevalsrc=0.1*sin(2*PI*997*t):s=48000:d=0.1",
                "-c:a",
                "flac",
                "-f",
                "flac"
            ])
            .arg(&source)
            .status()
            .unwrap()
            .success());
        let size = std::fs::metadata(&source).unwrap().len();
        let path = source.to_string_lossy().into_owned();
        let db = crate::db::Db::open(&directory.path().join("library.db")).unwrap();
        db.run(move|c|{c.execute("INSERT INTO tracks(id,path,title,artist,album,album_artist,source,format,recording_id,created_at,lyrics)VALUES('song',?1,'晚风','测试艺术家','测试专辑','测试艺术家','local','flac','recording',0,'[00:00.00]晚风')",[&path])?;
            c.execute("INSERT INTO cache_entries(id,track_id,format,size,total_size,complete,last_access,path,etag,ranges)VALUES('cache-id','song','flac',?1,?1,1,0,?2,'source-etag',?3)",params![size as i64,path,format!("[[0,{size}]]")])?;Ok(())}).await.unwrap();
        let state = AppState::new(
            db,
            crate::state::Config {
                data: directory.path().into(),
                web: directory.path().into(),
                base_path: String::new(),
                public_url: None,
                plugin_dir: directory.path().join("plugins"),
                python: if cfg!(windows){"python".into()}else{"python3".into()},
            },
            String::new(),
        )
        .await
        .unwrap();
        *state.cache_directory.write().await = cache;
        let entry = Entry {
            id: "cache-id".into(),
            track_id: "song".into(),
            source,
            size,
            format: "flac".into(),
        };
        (directory, state, entry)
    }
    #[tokio::test]
    async fn interrupted_archive_releases_both_reservations_and_preserves_original() {
        let (directory,state,entry)=fixture().await;
        let work=state.cache_dir().await.join(".archive-work");
        let archive=directory.path().join("archive-volume");
        let ssd=work.join("cache-id.staging");
        let partial=archive.join("cache-id.staging");
        for path in [&ssd,&partial] {
            std::fs::create_dir_all(path).unwrap();
            std::fs::write(path.join("audio.flac"),b"interrupted").unwrap();
        }
        let archive_path=partial.join("audio.flac").to_string_lossy().into_owned();
        let work_path=work.to_string_lossy().into_owned();
        state.db.run(move |c| {
            c.execute("INSERT INTO cache_exports(cache_id,path,status,size,ssd_reserved,ssd_work,updated_at)
                VALUES('cache-id',?1,'writing',16,16,?2,0)",params![archive_path,work_path])?;
            Ok(())
        }).await.unwrap();
        assert_eq!(recover_exports(&state).await.unwrap(),0);
        assert!(entry.source.exists() && partial.exists());
        std::fs::write(archive.join(crate::cache_budget::ARCHIVE_MARKER),[]).unwrap();
        assert_eq!(recover_exports(&state).await.unwrap(),32);
        assert!(entry.source.exists() && !ssd.exists() && !partial.exists());
        let row = state.db.read(|c| Ok(c.query_row("SELECT status,size,ssd_reserved FROM cache_exports",[],|row|
            Ok((row.get::<_,String>(0)?,row.get::<_,i64>(1)?,row.get::<_,i64>(2)?)))?)).await.unwrap();
        assert_eq!(row,("pending".into(),0,0));
    }

    #[tokio::test]
    async fn prepared_hdd_audio_survives_ram_loss_and_another_active_reader() {
        use axum::{http::Request, routing::get, Router};
        use http_body_util::BodyExt;
        use tower::ServiceExt;

        let (directory,mut state,entry)=fixture().await;
        let archive=directory.path().join("archive-volume");
        let memory=directory.path().join("memory-work");
        std::fs::create_dir(&memory).unwrap();
        state.memory_cache_directory=Some(memory.clone());
        std::fs::create_dir(&archive).unwrap();
        std::fs::write(archive.join(crate::cache_budget::ARCHIVE_MARKER),[]).unwrap();
        let source = memory.join("cache-id");
        std::fs::rename(&entry.source, &source).unwrap();
        let destination=json!(archive).to_string();
        let path=source.to_string_lossy().into_owned();
        let active_path=archive.join("active/active.flac").to_string_lossy().into_owned();
        state.db.run(move |c| {
            c.execute("UPDATE tracks SET source='archive-fixture',path=NULL WHERE id='song'",[])?;
            c.execute("UPDATE cache_entries SET path=?1,single_file=1,volatile=1 WHERE id='cache-id'",[&path])?;
            c.execute("INSERT INTO cache_entries(id,track_id,format,path,total_size,complete,single_file,last_access)
                VALUES('active','song','flac','/fixture/active',1,1,1,0)",[])?;
            c.execute("INSERT INTO cache_exports(cache_id,path,size,status,finalize_single,updated_at)
                VALUES('active',?1,1,'ready',1,0)",[active_path])?;
            c.execute("INSERT INTO settings(key,value) VALUES('archive_limit_bytes','1073741824'),('portable_directory',?1)",[destination])?;
            Ok(())
        }).await.unwrap();
        create_export(&state,Entry { source: source.clone(), ..entry }).await.unwrap();
        tokio::time::timeout(Duration::from_secs(2), async {
            while !state.cache_active.lock().await.is_empty() { tokio::task::yield_now().await; }
        }).await.unwrap();
        std::fs::remove_file(source).unwrap();
        media::cleanup_incoming(&state).await.unwrap();
        let ticket=state.ticket("media:song".into(),60).await;
        let app=Router::new().route("/media/{id}",get(media::media)).with_state(state.clone());
        let response=app.oneshot(Request::builder().uri(format!("/media/song?ticket={ticket}"))
            .header(header::RANGE,"bytes=0-31").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(),StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.into_body().collect().await.unwrap().to_bytes().len(),32);
        tokio::time::timeout(Duration::from_secs(2), async {
            while !state.cache_active.lock().await.is_empty() { tokio::task::yield_now().await; }
        }).await.unwrap();
        state.cache_active.lock().await.insert("active".into(),1);
        assert!(finalize_single(&state).await.unwrap());
        assert!(archive.join("Albums/测试艺术家/测试专辑/晚风.flac").is_file());
        let state_after=state.db.read(|c| Ok(c.query_row(
            "SELECT volatile,content_etag IS NOT NULL FROM cache_entries WHERE id='cache-id'",
            [], |row| Ok((row.get::<_,bool>(0)?,row.get::<_,bool>(1)?)),
        )?)).await.unwrap();
        assert_eq!(state_after,(false,true));
    }

    #[tokio::test]
    async fn separated_archive_releases_ssd_without_reencoding() {
        let (directory,mut state,entry)=fixture().await;
        let source=entry.source.clone();
        let archive=directory.path().join("archive-volume");
        let memory=directory.path().join("memory-work");
        std::fs::create_dir(&memory).unwrap();
        state.memory_cache_directory=Some(memory.clone());
        std::fs::create_dir(&archive).unwrap();
        std::fs::write(archive.join(".rmusic-archive"),[]).unwrap();
        let destination=json!(archive).to_string();
        state.db.run(move |c| {
            c.execute("UPDATE cache_entries SET single_file=1 WHERE id='cache-id'",[])?;
            c.execute("INSERT INTO settings(key,value) VALUES('archive_limit_bytes','1073741824'),('portable_directory',?1)",[destination])?;
            Ok(())
        }).await.unwrap();
        let before=pcm(&source);
        let reader=media::retain_path(&state,source.to_str().unwrap()).await.unwrap().unwrap();
        create_export(&state,entry).await.unwrap();
        assert!(!state.cache_dir().await.join(".archive-work").exists());
        assert!(memory.join(".archive-work").is_dir());
        let staged=archive.join("cache-id");
        let files=std::fs::read_dir(&staged).unwrap().collect::<Result<Vec<_>,_>>().unwrap();
        assert_eq!(files.len(),1);
        assert_eq!(pcm(&files[0].path()),before);
        assert!(!finalize_single(&state).await.unwrap());
        assert!(source.exists());
        drop(reader);
        tokio::time::timeout(Duration::from_secs(2),async {
            while !state.cache_active.lock().await.is_empty() { tokio::task::yield_now().await; }
        }).await.unwrap();
        assert!(finalize_single(&state).await.unwrap());
        assert!(!source.exists());
        let target=archive.join("Albums/测试艺术家/测试专辑/晚风.flac");
        assert_eq!(pcm(&target),before);
        let (ssd,archive)=state.db.read(|c| Ok((
            crate::cache_budget::tier_used(c,crate::cache_budget::Tier::Ssd)?,
            crate::cache_budget::tier_used(c,crate::cache_budget::Tier::Archive)?
        ))).await.unwrap();
        assert_eq!(ssd,0);
        assert_eq!(archive,std::fs::metadata(&target).unwrap().len());
        let sidecars=state.config.data.join("archive-sidecars/cache-id");
        let manifest=sidecars.join("metadata.json");
        assert!(manifest.is_file());
        let legacy_dir=target.ancestors().nth(3).unwrap().parent().unwrap().join("cache-id");
        assert!(!legacy_dir.exists());
        std::fs::create_dir(&legacy_dir).unwrap();
        let size=std::fs::metadata(&manifest).unwrap().len() as i64;
        std::fs::rename(&manifest,legacy_dir.join("metadata.json")).unwrap();
        state.db.run(move|c|Ok(c.execute("UPDATE cache_exports SET sidecar_dir=NULL,size=?1 WHERE cache_id='cache-id'",[size])?)).await.unwrap();
        relocate_archived_sidecars(&state).await.unwrap();
        assert!(manifest.is_file());
        assert!(!legacy_dir.exists());
        assert_eq!(state.db.read(|c|Ok(crate::cache_budget::tier_used(c,crate::cache_budget::Tier::Archive)?)).await.unwrap(),archive);

        let track = state.db.read(|c| Ok(c.query_row(
            "SELECT id FROM tracks WHERE cached_from_cache_id='cache-id'", [], |row| row.get::<_, String>(0))?)).await.unwrap();
        let archive = target.ancestors().nth(4).unwrap();
        let detached = directory.path().join("detached");
        std::fs::rename(archive, &detached).unwrap();
        std::fs::create_dir(archive).unwrap();
        let offline = crate::library::get_track(&state, track.clone()).await.unwrap_err();
        assert_eq!(offline.1, "archive_offline");
        std::fs::remove_dir(archive).unwrap();
        std::fs::rename(&detached, archive).unwrap();
        assert!(crate::library::get_track(&state, track.clone()).await.is_ok());
        std::fs::remove_file(&target).unwrap();
        let missing = crate::library::get_track(&state, track.clone()).await.unwrap_err();
        assert_eq!(missing.1, "media_missing");
        let (available, status) = state.db.read(move |c| Ok(c.query_row(
            "SELECT t.available,e.status FROM tracks t JOIN cache_exports e ON e.cache_id=t.cached_from_cache_id WHERE t.id=?1",
            [track], |row| Ok((row.get::<_, bool>(0)?, row.get::<_, String>(1)?)))?)).await.unwrap();
        assert_eq!((available, status), (false, "missing".into()));
    }

    #[tokio::test]
    async fn single_cache_publication_keeps_audio_and_updates_http_identity() {
        use axum::{http::Request,routing::get,Router};use tower::ServiceExt;use http_body_util::BodyExt;
        let (directory,state,mut entry)=fixture().await;
        let id=crate::auth::hash("song:source-etag");let source=entry.source.parent().unwrap().join(&id);std::fs::rename(&entry.source,&source).unwrap();entry.id=id.clone();entry.source=source.clone();
        let cid=id.clone();let path=source.to_string_lossy().into_owned();
        state.db.run(move|c|{c.execute("UPDATE cache_entries SET id=?1,path=?2,single_file=1 WHERE id='cache-id'",params![cid,path])?;c.execute("UPDATE tracks SET path=?1 WHERE id='song'",[path])?;Ok(())}).await.unwrap();
        let output=directory.path().join("my-music");std::fs::create_dir_all(&output).unwrap();let saved=json!(output).to_string();state.db.run(move|c|{c.execute("INSERT INTO settings(key,value) VALUES('portable_directory',?1)",[saved])?;Ok(())}).await.unwrap();
        let before_pcm=pcm(&source);create_export(&state,entry).await.unwrap();
        tokio::time::timeout(Duration::from_secs(2),async{while state.cache_active.lock().await.contains_key(&id){tokio::task::yield_now().await;}}).await.unwrap();
        state.cache_active.lock().await.insert(id.clone(),1);assert!(!finalize_single(&state).await.unwrap());assert!(source.exists());state.cache_active.lock().await.remove(&id);
        assert!(finalize_single(&state).await.unwrap());assert!(!source.exists());
        let cid=id.clone();let (target,etag,used,retired)=state.db.run(move|c|{let (path,etag)=c.query_row("SELECT path,content_etag FROM cache_entries WHERE id=?1",[cid],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?;
            c.execute("UPDATE tracks SET source='cached-test-provider',path=NULL WHERE id='song'",[])?;
            let used=c.query_row("SELECT (SELECT SUM(size) FROM cache_entries)+(SELECT SUM(size) FROM cache_exports)",[],|r|r.get::<_,i64>(0))?;let retired=c.query_row("SELECT COUNT(*) FROM cache_retired",[],|r|r.get::<_,i64>(0))?;Ok((PathBuf::from(path),etag,used,retired))}).await.unwrap();
        assert_eq!(target,output.join("Albums/测试艺术家/测试专辑/晚风.flac"));let owned=target.to_string_lossy().into_owned();let local=state.db.run(move|c|Ok(c.query_row("SELECT source,json_extract(provider_data,'$.cached_from.track_id') FROM tracks WHERE path=?1",[owned],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?)).await.unwrap();assert_eq!(local,("local".into(),"song".into()));
        let tagged=std::fs::read(&target).unwrap();
        let sidecars = output.join(&id);
        let manifest:serde_json::Value=serde_json::from_slice(&std::fs::read(sidecars.join("metadata.json")).unwrap()).unwrap();
        assert_eq!(manifest["audio_sha256"],format!("{:x}",Sha256::digest(&tagged)));
        assert_eq!(etag,format!("\"cache-{:x}\"",Sha256::digest(&tagged)));
        assert_eq!(before_pcm,pcm(&target));assert_eq!(used as u64,directory_size(&sidecars).unwrap()+tagged.len() as u64);assert_eq!(retired,0);
        let ticket = state.ticket(format!("cache:{id}"),60).await;
        let export = Router::new().route("/cache/{id}",get(file)).with_state(state.clone());
        let response = export.oneshot(Request::builder().uri(format!("/cache/{id}?ticket={ticket}")).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(),StatusCode::OK);
        assert_eq!(response.into_body().collect().await.unwrap().to_bytes().as_ref(),tagged);
        let ticket=state.ticket("media:song".into(),60).await;let app=Router::new().route("/media/{id}",get(media::media)).with_state(state.clone());
        for (range_tag,status) in [("source-etag",StatusCode::OK),(etag.as_str(),StatusCode::PARTIAL_CONTENT)] {let response=app.clone().oneshot(Request::builder().uri(format!("/media/song?ticket={ticket}")).header(header::RANGE,"bytes=2-5").header(header::IF_RANGE,range_tag).body(Body::empty()).unwrap()).await.unwrap();assert_eq!(response.status(),status);assert_eq!(response.headers()[header::ETAG],etag);let bytes=response.into_body().collect().await.unwrap().to_bytes();if status==StatusCode::OK{assert_eq!(bytes.as_ref(),tagged);}else{assert_eq!(bytes.as_ref(),&tagged[2..6]);}}
        let response=app.oneshot(Request::builder().uri(format!("/media/song?ticket={ticket}")).header(header::IF_NONE_MATCH,etag).body(Body::empty()).unwrap()).await.unwrap();assert_eq!(response.status(),StatusCode::NOT_MODIFIED);
    }
    #[tokio::test]
    async fn background_queue_publishes_tagged_file_range_and_sidecars_after_directory_switch() {
        use http_body_util::BodyExt;
        use tower::ServiceExt;
        let (directory, state, entry) = fixture().await;
        let original = std::fs::read(&entry.source).unwrap();
        queue_export(&state, &entry.id, false).await.unwrap();
        spawn(state.clone());
        let exported = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let status = state
                    .db
                    .run(|c| {
                        Ok(c.query_row(
                            "SELECT status,path,size FROM cache_exports WHERE cache_id='cache-id'",
                            [],
                            |r| {
                                Ok((
                                    r.get::<_, String>(0)?,
                                    r.get::<_, Option<String>>(1)?,
                                    r.get::<_, i64>(2)?,
                                ))
                            },
                        )
                        .optional()?)
                    })
                    .await
                    .unwrap();
                if let Some((status, Some(path), size)) = status {
                    assert_ne!(status, "failed");
                    if status == "ready" {
                        break (PathBuf::from(path), size as u64);
                    }
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(std::fs::read(&entry.source).unwrap(), original);
        assert_eq!(
            exported.1,
            directory_size(exported.0.parent().unwrap()).unwrap()
        );
        assert_eq!(pcm(&entry.source), pcm(&exported.0));
        let new_cache = directory.path().join("new-cache");
        std::fs::create_dir(&new_cache).unwrap();
        *state.cache_directory.write().await = new_cache;
        let ticket = state.ticket("cache:cache-id".into(), 60).await;
        let router = axum::Router::new()
            .route("/cache/{id}/file", axum::routing::get(file))
            .with_state(state.clone());
        let response = router
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .uri(format!("/cache/cache-id/file?ticket={ticket}"))
                    .header(header::RANGE, "bytes=0-15")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()[header::CONTENT_LENGTH], "16");
        assert_eq!(
            response
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .len(),
            16
        );
        let response = router
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .uri(format!(
                        "/cache/cache-id/file?ticket={ticket}&asset=metadata"
                    ))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let manifest: serde_json::Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(manifest["embedded"], true);
        assert!(manifest["encoded_audio_sha256"]
            .as_str()
            .unwrap()
            .starts_with("SHA256="));
        let response = router
            .oneshot(
                axum::http::Request::builder()
                    .uri(format!("/cache/cache-id/file?ticket={ticket}&asset=lyrics"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.into_body().collect().await.unwrap().to_bytes(),
            "[00:00.00]晚风"
        );
    }
    #[tokio::test]
    async fn insufficient_quota_keeps_original_and_releases_export_reservation() {
        let (_directory, state, entry) = fixture().await;
        let size = entry.size;
        state
            .db
            .run(move |c| {
                c.execute(
                    "INSERT INTO settings(key,value)VALUES('cache_limit_bytes',?1)",
                    [size.to_string()],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        queue_export(&state, &entry.id, false).await.unwrap();
        assert!(create_export(&state, entry.clone()).await.is_err());
        failed_export(&state, &entry, false).await.unwrap();
        assert!(entry.source.exists());
        let (status, size) = state
            .db
            .run(|c| {
                Ok(c.query_row(
                    "SELECT status,size FROM cache_exports WHERE cache_id='cache-id'",
                    [],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
                )?)
            })
            .await
            .unwrap();
        assert_eq!(status, "failed");
        assert_eq!(size, 0);
    }
    #[tokio::test]
    async fn failed_copy_cleans_its_old_root_after_online_directory_switch() {
        let (directory, state, entry) = fixture().await;
        let old_root = state.cache_dir().await.join("portable");
        let staging = old_root.join("cache-id.staging");
        std::fs::create_dir_all(&staging).unwrap();
        std::fs::write(staging.join("partial.flac"), b"partial").unwrap();
        let path = staging.join("partial.flac").to_string_lossy().into_owned();
        state.db.run(move|c|{c.execute("INSERT INTO cache_exports(cache_id,path,size,status,updated_at)VALUES('cache-id',?1,100,'writing',0)",[path])?;Ok(())}).await.unwrap();
        let new_root = directory.path().join("new-cache");
        std::fs::create_dir(&new_root).unwrap();
        std::fs::write(new_root.join("keep"), b"keep").unwrap();
        *state.cache_directory.write().await = new_root.clone();
        failed_export(&state, &entry, true).await.unwrap();
        assert!(!staging.exists());
        assert!(new_root.join("keep").exists());
        let (status, size) = state
            .db
            .run(|c| {
                Ok(c.query_row(
                    "SELECT status,size FROM cache_exports WHERE cache_id='cache-id'",
                    [],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
                )?)
            })
            .await
            .unwrap();
        assert_eq!(status, "pending");
        assert_eq!(size, 0);
    }
    #[tokio::test]
    async fn interrupted_export_recovers_old_staging_before_publishing_in_new_directory() {
        let (directory, state, entry) = fixture().await;
        let old_root = state.cache_dir().await.join("portable");
        let staging = old_root.join("cache-id.staging");
        let unfinished = old_root.join("cache-id");
        std::fs::create_dir_all(&staging).unwrap();
        std::fs::create_dir(&unfinished).unwrap();
        std::fs::write(staging.join("partial.flac"), b"partial").unwrap();
        std::fs::write(unfinished.join("unpublished.flac"), b"unpublished").unwrap();
        let path = staging.join("partial.flac").to_string_lossy().into_owned();
        state.db.run(move|c|{c.execute("INSERT INTO cache_exports(cache_id,path,size,status,updated_at)VALUES('cache-id',?1,100,'pending',0)",[path])?;Ok(())}).await.unwrap();
        let new_root = directory.path().join("new-cache");
        std::fs::create_dir(&new_root).unwrap();
        *state.cache_directory.write().await = new_root.clone();
        create_export(&state, entry.clone()).await.unwrap();
        assert!(!staging.exists());
        assert!(!unfinished.exists());
        let (path, status, size) = state
            .db
            .run(|c| {
                Ok(c.query_row(
                    "SELECT path,status,size FROM cache_exports WHERE cache_id='cache-id'",
                    [],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, i64>(2)?,
                        ))
                    },
                )?)
            })
            .await
            .unwrap();
        assert_eq!(status, "ready");
        let path = PathBuf::from(path);
        assert!(path.starts_with(new_root.join("portable")));
        assert_eq!(size as u64, directory_size(path.parent().unwrap()).unwrap());
        assert!(entry.source.exists());
    }
    #[tokio::test]
    async fn persistent_publication_failure_is_not_retried_every_tick() {
        let (_directory,state,entry)=fixture().await;
        state.db.run(|c| {
            c.execute("UPDATE cache_entries SET single_file=1 WHERE id='cache-id'",[])?;
            Ok(())
        }).await.unwrap();
        create_export(&state,entry.clone()).await.unwrap();
        tokio::time::timeout(Duration::from_secs(2),async{
            while state.cache_active.lock().await.contains_key(&entry.id){tokio::task::yield_now().await;}
        }).await.unwrap();
        std::fs::remove_file(&entry.source).unwrap();
        assert!(finalize_single(&state).await.is_err());
        assert!(!finalize_single(&state).await.unwrap());
        let (path, ready, failed)=state.db.read(|c| Ok(c.query_row(
            "SELECT path,status='ready',error IS NOT NULL FROM cache_exports WHERE cache_id='cache-id'",
            [],|r|Ok((r.get::<_,String>(0)?,r.get::<_,bool>(1)?,r.get::<_,bool>(2)?)),
        )?)).await.unwrap();
        assert!(ready && failed && std::path::Path::new(&path).is_file());
    }

    #[tokio::test]
    async fn playback_priority_defers_a_new_export() {
        let (_directory, state, entry) = fixture().await;
        state.traffic.song_limit.store(1,Ordering::Release);let held=state.traffic.song("background",true).await;
        let traffic=state.traffic.clone();let pending=tokio::spawn(async move{traffic.song("foreground",false).await});tokio::task::yield_now().await;assert!(state.traffic.playback_waiting());
        assert!(create_export(&state, entry.clone())
            .await
            .unwrap_err()
            .downcast_ref::<Deferred>()
            .is_some());
        assert!(entry.source.exists());pending.abort();let _=pending.await;drop(held);
    }
}

pub async fn write_track_tags(
    State(state): State<AppState>,
    auth: crate::auth::Auth,
    Path(id): Path<String>,
) -> ApiResult<axum::Json<serde_json::Value>> {
    auth.require("admin")?;
    let track = state.db.read(move |c| {
        Ok(c.query_row("SELECT * FROM tracks WHERE id=?1 AND source='local' AND available=1 AND path IS NOT NULL",
            [id], Track::from_row).optional()?)
    }).await?.ok_or_else(|| ApiError::bad("请选择已入库且在线的本地曲目"))?;
    if !matches!(track.format.to_ascii_lowercase().as_str(), "flac" | "mp3" | "m4a" | "mp4" | "alac") {
        return Err(ApiError::bad("目前支持写回 FLAC、MP3 和 M4A"));
    }
    let job = crate::background::enqueue(&state,"tag_write",&track.id,json!({"track_id":track.id,"user_id":auth.id}),5).await?;
    Ok(axum::Json(json!({"job_id":job})))
}

struct TagScratch(PathBuf);
impl Drop for TagScratch {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

fn remove_tag_file(path: &FsPath) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

pub(crate) async fn run_tag_write(
    s: &AppState, job: &str, payload: &serde_json::Value,
) -> anyhow::Result<bool> {
    let Ok(_writer) = WORKER.try_lock() else { return Ok(false) };
    let id = payload["track_id"].as_str().context("缺少曲目标识")?.to_owned();
    let key = id.clone();
    let (mut track, path, cache) = s.db.read(move |c| {
        Ok(c.query_row("SELECT t.*, (SELECT id FROM cache_entries WHERE path=t.path AND complete=1) AS archive_id
            FROM tracks t WHERE t.id=?1 AND t.source='local' AND t.available=1 AND t.path IS NOT NULL",
            [key], |r| Ok((Track::from_row(r)?, r.get::<_,String>("path")?, r.get::<_,Option<String>>("archive_id")?)))
            .context("曲目已离线或移除")?)
    }).await?;
    let source = PathBuf::from(&path);
    if !crate::cache_budget::archive_path_online(s, &source).await { return Ok(false); }
    let directory = source.parent().context("原文件目录不可用")?;
    let partial = directory.join(format!(".rmusic-tags-{job}.partial"));
    let previous = directory.join(format!(".rmusic-tags-{job}.previous"));
    if payload["published"] == true {
        update_tag_manifest(s,cache.as_deref(),job,&payload["manifest"])?;
        remove_tag_file(&previous)?;
        remove_tag_file(&partial)?;
        return Ok(true);
    }
    if previous.is_file() {
        std::fs::rename(&previous, &source)?;
        remove_tag_file(&previous)?;
    }
    remove_tag_file(&partial)?;
    let in_use = s.zones.read().await.values().any(|zone| zone.status == "playing"
        && zone.track.as_ref().is_some_and(|playing| playing.id == id
            || cache.as_ref().is_some_and(|cache| playing.provider_data["cached_from"]["cache_id"] == cache.as_str())));
    if in_use { return Ok(false); }

    let info = std::fs::symlink_metadata(&source).context("原文件不可读")?;
    anyhow::ensure!(info.is_file() && !info.permissions().readonly(), "原文件是只读文件或无效文件");
    std::fs::OpenOptions::new().write(true).open(&source).context("原文件无法写入")?;
    let before = stamp(&source)?;
    anyhow::ensure!(before.0 <= MAX_EMBED_FILE, "超过标签写回支持的单曲大小（256 MiB）");
    let profile = crate::catalog_cache::profile(s, "track", &id).await
        .map_err(|error| anyhow::anyhow!(error.2))?;
    if let Some(cover) = profile["profile"]["image_url"].as_str() { track.cover_url = Some(cover.to_owned()); }
    let mut metadata = metadata(s, track).await;
    if let Some(user) = payload["user_id"].as_str() {
        let choice = crate::lyric_cache::selection(s,user.to_owned(),id.clone()).await
            .map_err(|error| anyhow::anyhow!(error.2))?;
        if choice.source.is_some() || metadata.lyrics.is_none() {
            let lookup = crate::lyric_cache::get(s.clone(),metadata.track.clone(),None,choice,crate::lyric_cache::Lookup::Normal);
            if let Ok(Ok(doc)) = tokio::time::timeout(Duration::from_secs(12),lookup).await {
                if let Some(text) = doc["text"].as_str().filter(|text| !text.trim().is_empty()) {
                    metadata.lyrics = Some(text.to_owned());
                }
            }
        }
    }
    let tag_fields = json!({"title":metadata.track.title,"artist":metadata.track.artist,"album":metadata.track.album,
        "album_artist":metadata.track.album_artist,"disc_number":metadata.track.disc_number,
        "track_number":metadata.track.track_number,"embedded":true,"tag_note":null});
    let allowance = before.0 + before.0 + MAX_COVER + MAX_LYRICS as u64 + 1024 * 1024;
    let (root, _memory, _ssd) = {
        let _cache_lock = s.cache_lock.lock().await;
        let memory = crate::cache_budget::memory_stage(s, allowance).await?;
        if memory.is_some() {
            (s.memory_cache_directory.as_ref().unwrap().clone(), memory, None)
        } else {
            anyhow::ensure!(crate::cache_entries::check_capacity(s,crate::cache_budget::Tier::Ssd,allowance).await?,
                "SSD 暂存空间不足");
            s.tag_staging_bytes.fetch_add(allowance, Ordering::Relaxed);
            (s.cache_dir().await, None, Some(TagReservation(s.tag_staging_bytes.clone(), allowance)))
        }
    };
    let scratch = TagScratch(root.join(format!(".rmusic-tag-work-{job}")));
    std::fs::create_dir_all(&scratch.0)?;
    let original = scratch.0.join("original");
    let edited = scratch.0.join("edited");
    let phase = crate::background::progress(s,job,"在暂存区写入歌曲标签",0,before.0).await?;
    if !phase { return Ok(false); }
    let (from, raw, output) = (source.clone(), original.clone(), edited.clone());
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        std::fs::copy(from, &raw)?;
        let kind = Probe::open(&raw)?.guess_file_type()?.file_type();
        anyhow::ensure!(matches!(kind, Some(FileType::Flac | FileType::Mpeg | FileType::Mp4)),
            "原文件的容器不支持标签写回");
        std::fs::copy(raw, &output)?;
        write_tags(&output, &metadata).context("标签写入失败，原文件已保留")
    }).await??;
    let cancel = AtomicBool::new(false);
    let (before_audio, after_audio) = tokio::try_join!(packet_hash(&original,&cancel),packet_hash(&edited,&cancel))?;
    anyhow::ensure!(before_audio == after_audio, "标签写入改变了音频数据，已保留原文件");
    let bytes = std::fs::metadata(&edited)?.len();
    anyhow::ensure!(bytes + before.0 <= allowance, "标签文件超出暂存空间");
    let digest = if cache.is_some() {
        let file = edited.clone();
        Some(tokio::task::spawn_blocking(move || hash_file(&file, &AtomicBool::new(false))).await??)
    } else { None };
    let etag = digest.as_ref().map(|hash| format!("\"cache-{hash}\""));
    if !crate::background::progress(s,job,"提交已整备的音频文件",bytes,bytes).await? { return Ok(false); }
    let (from, to) = (edited, partial.clone());
    let permissions = info.permissions();
    let copied = tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let mut input = std::fs::File::open(from)?;
        let mut output = std::fs::OpenOptions::new().write(true).create_new(true).open(&to)?;
        std::io::copy(&mut input, &mut output)?;
        output.set_permissions(permissions)?;
        output.sync_all()?;
        Ok(())
    }).await?;
    if let Err(error) = copied { remove_tag_file(&partial)?; return Err(error); }

    let _cache_lock = s.cache_lock.lock().await;
    let active = s.cache_active.lock().await;
    if cache.as_ref().is_some_and(|id| active.contains_key(id)) {
        remove_tag_file(&partial)?;
        return Ok(false);
    }
    drop(active);
    let (old, pending, backup) = (source.clone(), partial.clone(), previous.clone());
    let job_key = job.to_owned();
    let cache_key = cache.clone();
    let outcome = s.db.run(move |c| {
        let tx = c.transaction()?;
        let running = tx.query_row("SELECT status='running' FROM jobs WHERE id=?1",[&job_key],|r|r.get::<_,bool>(0))?;
        if !running { return Ok(None); }
        let fields = tx.query_row("SELECT json_object('title',title,'artist',artist,'album',album,'album_artist',album_artist,
            'disc_number',disc_number,'track_number',track_number,'embedded',json('true'),'tag_note',NULL)
            FROM tracks WHERE id=?1 AND path=?2 AND available=1",params![id,path],|r|r.get::<_,String>(0)).optional()?;
        anyhow::ensure!(fields.is_some_and(|fields|serde_json::from_str::<serde_json::Value>(&fields).ok().as_ref()==Some(&tag_fields)),
            "曲目或已确认资料发生变化，请重新提交写回");
        anyhow::ensure!(stamp(&old)? == before, "原文件已改变，请重新提交写回");
        let modified = stamp(&pending)?.1.duration_since(SystemTime::UNIX_EPOCH)?.as_nanos() as i64;
        tx.execute("UPDATE tracks SET size=?2,mtime=?3 WHERE id=?1",params![id,bytes as i64,modified])?;
        if let Some(cache) = cache {
            anyhow::ensure!(tx.execute("UPDATE cache_entries SET size=?2,total_size=?2,allocated_size=?2,ranges=?3,
                content_etag=?4 WHERE id=?1 AND path=?5",params![cache,bytes as i64,json!([[0,bytes]]).to_string(),etag,path])?==1,
                "归档路径已改变");
        }
        let mut manifest = tag_fields;
        manifest["audio_sha256"] = json!(digest);
        manifest["audio_size"] = json!(bytes);
        manifest["audio_modified_ns"] = json!(modified);
        tx.execute("UPDATE jobs SET payload=json_set(payload,'$.published',json('true'),'$.manifest',json(?2)) WHERE id=?1",
            params![job_key,manifest.to_string()])?;
        std::fs::hard_link(&old,&backup).context("无法保护原文件")?;
        if let Err(error) = std::fs::rename(&pending,&old) {
            remove_tag_file(&backup)?;
            return Err(error.into());
        }
        if let Err(error) = tx.commit() {
            std::fs::rename(&backup,&old).context("数据库提交失败，原文件保存在同目录的 previous 文件")?;
            return Err(error.into());
        }
        Ok(Some(manifest))
    }).await;
    remove_tag_file(&partial)?;
    drop(_cache_lock);
    if let Some(manifest) = outcome? {
        update_tag_manifest(s,cache_key.as_deref(),job,&manifest)?;
        remove_tag_file(&previous)?;
        return Ok(true);
    }
    Ok(false)
}

fn update_tag_manifest(
    s: &AppState, cache: Option<&str>, job: &str, fields: &serde_json::Value,
) -> anyhow::Result<()> {
    let Some(cache) = cache.filter(|cache|valid_id(cache)) else { return Ok(()) };
    let path = s.config.data.join("archive-sidecars").join(cache).join("metadata.json");
    let original = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let mut manifest: serde_json::Value = serde_json::from_slice(&original)?;
    manifest.as_object_mut().context("归档资料格式无效")?
        .extend(fields.as_object().context("缺少写回记录")?.clone());
    let temporary = path.with_file_name(format!(".rmusic-tags-{job}.json"));
    let mut output = std::fs::File::create(&temporary)?;
    output.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
    output.sync_all()?;
    std::fs::rename(&temporary,&path)?;
    Ok(())
}

struct TagReservation(Arc<std::sync::atomic::AtomicU64>, u64);
impl Drop for TagReservation {
    fn drop(&mut self) { self.0.fetch_sub(self.1, Ordering::Relaxed); }
}
