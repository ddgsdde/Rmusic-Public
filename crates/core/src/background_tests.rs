use super::*;
use futures_util::{stream,StreamExt};
use axum::body::Bytes;

async fn wait_buffer_memory(f: &Fixture, bytes: u64) {
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while f.s.resources.status(&f.s).await["used_bytes"] != bytes {
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
}

#[tokio::test]
async fn streaming_frames_release_on_drop_end_stop_and_flush() {
    let f = Fixture::new().await;
    f.collection_tracks().await;
    let track = library::get_track(&f.s, "qq-only".into()).await.unwrap();
    let mut zone = models::Zone::new("buffer-zone".into(), "Test".into(), "test-output".into());
    zone.track = Some(track);
    zone.status = "playing".into();
    zone.renew_playback();
    f.s.save_zone(zone.clone()).await.unwrap();

    let input = || stream::iter([Ok(Bytes::from(vec![7; 65536])), Ok(Bytes::from(vec![8; 65536]))]).boxed();
    let mut a = media::managed_stream(&f.s, "qq-only", 131072, input(), None).await;
    let mut b = media::managed_stream(&f.s, "qq-only", 131072, input(), None).await;
    assert_eq!(a.next().await.unwrap().unwrap().len(), 65536);
    assert_eq!(b.next().await.unwrap().unwrap().len(), 65536);
    assert_eq!(f.s.resources.status(&f.s).await["used_bytes"], 262144);
    drop(a);
    wait_buffer_memory(&f, 131072).await;
    assert_eq!(b.next().await.unwrap().unwrap().len(), 65536);
    assert!(f.s.playback_buffers.is_empty(), "last frame releases the buffer before a further poll");
    wait_buffer_memory(&f, 0).await;

    let mut cut = media::managed_stream(&f.s, "qq-only", 131072, input(), None).await;
    cut.next().await.unwrap().unwrap();
    zone.renew_playback();
    f.s.save_zone(zone.clone()).await.unwrap();
    wait_buffer_memory(&f, 0).await;
    assert!(cut.next().await.is_none());

    let mut paused = media::managed_stream(&f.s, "qq-only", 131072, input(), None).await;
    zone.status = "paused".into();
    f.s.save_zone(zone.clone()).await.unwrap();
    assert!(paused.next().await.is_none());
    wait_buffer_memory(&f, 0).await;

    zone.status = "playing".into();
    f.s.save_zone(zone.clone()).await.unwrap();
    let mut stopped = media::managed_stream(&f.s, "qq-only", 131072, input(), None).await;
    zone.status = "stopped".into();
    f.s.save_zone(zone).await.unwrap();
    wait_buffer_memory(&f, 0).await;
    assert!(stopped.next().await.is_none());

    let mut flushed = media::managed_stream(&f.s, "qq-only", 131072, input(), None).await;
    assert_eq!(f.s.resources.status(&f.s).await["used_bytes"], 131072);
    media::flush_buffers(&f.s).await.unwrap();
    wait_buffer_memory(&f, 0).await;
    assert!(flushed.next().await.is_none());
    assert_eq!(std::fs::read_dir(f.s.cache_dir().await).unwrap().count(), 0);
}

#[tokio::test]
async fn completion_budget_reserves_playback_and_caps_each_stream() {
    let f = Fixture::new().await;
    f.s.resources.set_limit(32*1024*1024);
    let background = f.s.resources.background(&f.s, 24*1024*1024, false).await.unwrap();
    assert!(f.s.resources.background(&f.s, 1, false).await.is_err());
    let reservation = f.s.resources.memory(8*1024*1024-65536, 32*1024*1024).unwrap();
    let input = stream::iter([Ok(Bytes::from(vec![3; 1024*1024+3]))]).boxed();
    let mut read = media::managed_stream(&f.s, "large", 1024_u64.pow(3)*10, input, None).await;
    assert_eq!(f.s.resources.status(&f.s).await["used_bytes"], 32*1024*1024);
    let mut pull = media::managed_stream(&f.s, "pull", 131072, stream::pending().boxed(), None).await;
    assert_eq!(f.s.resources.status(&f.s).await["used_bytes"], 32*1024*1024);
    let mut bytes = 0;
    while let Some(chunk) = read.next().await {
        let chunk = chunk.unwrap();
        assert!(chunk.len() <= 65536);
        bytes += chunk.len();
    }
    assert_eq!(bytes, 1024*1024+3);
    drop(reservation);
    drop(background);
    media::flush_buffers(&f.s).await.unwrap();
    assert!(pull.next().await.is_none());
    assert!(f.s.playback_buffers.is_empty());
    wait_buffer_memory(&f, 0).await;
    assert_eq!(std::fs::read_dir(f.s.cache_dir().await).unwrap().count(), 0);
}

#[tokio::test]
async fn read_ahead_fills_bounded_slots_before_the_consumer_requests_audio() {
    use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};
    let f = Fixture::new().await;
    const FRAME: usize = 65536;
    const CAPACITY: usize = 4 * 1024 * 1024;
    let reads = Arc::new(AtomicUsize::new(0));
    let upstream_reads = reads.clone();
    let frame = Bytes::from(vec![0; FRAME]);
    let source = stream::repeat_with(move || {
        upstream_reads.fetch_add(1, Ordering::Relaxed);
        Ok(frame.clone())
    }).boxed();
    let mut body = media::managed_stream(&f.s, "direct", 10 * 1024 * 1024, source, None).await;
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while reads.load(Ordering::Relaxed) != CAPACITY / FRAME {
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
    assert_eq!(f.s.resources.status(&f.s).await["used_bytes"], CAPACITY);
    assert_eq!(body.next().await.unwrap().unwrap().len(), FRAME);
    drop(body);
    assert!(f.s.playback_buffers.is_empty());
    wait_buffer_memory(&f, 0).await;
}

#[tokio::test]
async fn startup_migrates_partial_setting_and_removes_only_staged_cache_files() {
    let f = Fixture::new().await;
    let (_, invalid) = f.call("PATCH", "/api/v1/settings", Some(json!({"playback_cache_mode":"partial"}))).await;
    assert!(invalid.to_string().contains("已取消 partial"));
    let root = f.s.cache_dir().await;
    let chunk = root.join(format!("{}.partial", "a".repeat(64)));
    let staging = root.join(format!(".rmusic-incoming-{}", uuid::Uuid::new_v4()));
    let incomplete = root.join("indexed-fragment");
    let protected = root.join("unrelated.partial");
    for path in [&chunk, &staging, &incomplete, &protected] { std::fs::write(path, b"fragment").unwrap(); }
    let path = incomplete.to_string_lossy().into_owned();
    f.s.db.run(move |c| {
        c.execute("INSERT INTO settings(key,value) VALUES('playback_cache_mode',?1)", [json!("partial").to_string()])?;
        c.execute("INSERT INTO cache_entries(id,track_id,format,size,total_size,complete,last_access,path)
            VALUES('indexed-fragment','old','flac',8,16,0,1,?1)", [path])?;
        Ok(())
    }).await.unwrap();
    let (_, cache) = f.call("GET", "/api/v1/cache?include_partial=true", None).await;
    assert_eq!(cache["entries"], json!([]));
    assert_eq!(cache["playback_cache_mode"], "full");
    let reopened = AppState::new(f.s.db.clone(), f.s.config.clone(), String::new()).await.unwrap();
    assert_eq!(reopened.setting("playback_cache_mode", Value::Null).await, "full");
    assert!(protected.exists());
    assert!(!chunk.exists() && !staging.exists() && !incomplete.exists());
    let (_, cache) = f.call("GET", "/api/v1/cache", None).await;
    assert_eq!(cache["used_bytes"], 0);
}

#[tokio::test]
async fn incomplete_original_is_not_published_and_reservation_is_released() {
    let f = Fixture::new().await;
    let input = stream::iter([Ok(Bytes::from_static(b"prefix"))]).boxed();
    assert!(media::save_original_fixture(&f.s, "cloud", "flac", "etag", 12, input).await.is_err());
    assert_eq!(std::fs::read_dir(f.s.cache_dir().await).unwrap().count(), 0);
    let (_, cache) = f.call("GET", "/api/v1/cache?include_partial=true", None).await;
    assert_eq!(cache["entries"], json!([]));
    assert_eq!(cache["used_bytes"], 0);
}

#[tokio::test]
async fn stream_all_enqueue_is_deduplicated_independently_of_manual_and_heard_jobs() {
    let f = Fixture::new().await;
    f.collection_tracks().await;
    assert_eq!(f.call("PATCH", "/api/v1/settings", Some(json!({"playback_cache_mode":"all"}))).await.0,
        StatusCode::OK);
    for _ in 0..2 { crate::cache_policy::schedule_stream_all(&f.s, "qq-only", "best").await.unwrap(); }
    f.s.db.run(|c| {
        c.execute("UPDATE jobs SET status='paused',payload=json_remove(payload,'$.origin') WHERE cursor='qq-only:best:stream_all'", [])?;
        Ok(())
    }).await.unwrap();
    crate::cache_policy::schedule_stream_all(&f.s, "qq-only", "best").await.unwrap();
    crate::cache_policy::schedule(&f.s, "qq-only", "best", "manual", None, 50).await.unwrap();
    let origins = f.s.db.run(|c| {
        let tx = c.transaction()?;
        crate::cache_policy::heard(&tx, "qq-only", 100., 0., 31.)?;
        let origins = tx.prepare("SELECT json_extract(payload,'$.origin') FROM jobs WHERE kind='cache_fill' AND status='pending' ORDER BY priority")?
            .query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        tx.commit()?;
        Ok(origins)
    }).await.unwrap();
    assert_eq!(origins, ["stream_all", "manual"]);
}

#[tokio::test]
async fn provider_cache_defaults_and_explicit_policies_remain_independent() {
    let f = Fixture::new().await;
    f.collection_tracks().await;
    assert_eq!(
        f.call("PATCH", "/api/v1/settings", Some(json!({"playback_cache_mode":"all"}))).await.0,
        StatusCode::OK
    );
    for (id, default) in [("qqmusic", Some("download_first")), ("second-source", None)] {
        let dir = f.s.config.plugin_dir.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("provider.py"), "").unwrap();
        std::fs::write(dir.join("manifest.json"), json!({
            "id":id, "version":"0.1.0", "api_version":"1", "core_api":"^0.1", "entrypoint":"provider.py",
            "capabilities":["resolve","original_cache"], "default_playback_policy":default,
            "playback_policies": if default.is_some() { json!(["download_first","stream_manual"]) }
                else { json!(["stream_all","stream_after_listening"]) },
        }).to_string()).unwrap();
    }
    crate::plugin_lifecycle::recover(&f.s).await.unwrap();
    let q = "/api/v1/providers/qqmusic/playback-policy";
    let b = "/api/v1/providers/second-source/playback-policy";
    assert_eq!(f.call("GET", q, None).await.1["policy"], "download_first");
    assert_eq!(f.call("GET", b, None).await.1["policy"], "stream_all");
    assert_eq!(f.call("PATCH", b, Some(json!({"policy":"download_first"}))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(f.call("PATCH", b, Some(json!({"policy":"stream_after_listening"}))).await.0, StatusCode::OK);
    assert!(crate::cache_policy::download_first(&f.s, "qqmusic").await);
    assert!(!crate::cache_policy::download_first(&f.s, "second-source").await);
    let mut sample = library::get_track(&f.s, "qq-only".into()).await.unwrap();
    sample.id = "second-only".into();
    sample.source = "second-source".into();
    let jobs = f.s.db.run(move |db| {
        let tx = db.transaction()?;
        library::upsert(&tx, &sample, None, None, 0, 0, None, None)?;
        for id in ["qq-only", "second-only"] {
            crate::cache_policy::heard(&tx, id, 100., 0., 31.)?;
        }
        let jobs = tx.prepare("SELECT cursor FROM jobs WHERE kind='cache_fill'")?
            .query_map([], |row| row.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        tx.commit()?;
        Ok(jobs)
    }).await.unwrap();
    assert_eq!(jobs, ["second-only:listened"]);
    assert_eq!(f.call("PATCH", q, Some(json!({"policy":"stream_manual"}))).await.0, StatusCode::OK);
    crate::plugin_lifecycle::recover(&f.s).await.unwrap();
    assert_eq!(f.call("GET", q, None).await.1["policy"], "stream_manual");
    assert_eq!(f.call("GET", b, None).await.1["policy"], "stream_after_listening");
    assert_eq!(f.call("GET", "/api/v1/settings", None).await.1["playback_cache_mode"], "all");
}

#[tokio::test]
async fn stream_all_returns_first_frame_and_enqueues_with_an_unfinished_response() {
    let f = Fixture::new().await;
    f.collection_tracks().await;
    let mut track = library::get_track(&f.s, "qq-only".into()).await.unwrap();
    track.source = "fixture-split".into();
    let plugin = f.s.config.plugin_dir.join(&track.source);
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::write(plugin.join("manifest.json"),
        r#"{"id":"fixture-split","capabilities":["separate_playback_stream_v1"]}"#).unwrap();
    std::fs::write(plugin.join("provider.py"), r#"import json, sys
for line in sys.stdin:
    request = json.loads(line)
    assert request["method"] == "resolve" and request["params"]["purpose"] == "original"
    print(json.dumps({"id": request["id"], "result": {"cache_allowed": False, "url": "http://127.0.0.1:1"}}), flush=True)
"#).unwrap();
    f.s.db.run(|c| {
        c.execute("UPDATE tracks SET source='fixture-split' WHERE id='qq-only'", [])?;
        Ok(())
    }).await.unwrap();
    assert_eq!(f.call("PATCH", "/api/v1/settings", Some(json!({"playback_cache_mode":"all"}))).await.0,
        StatusCode::OK);
    let input = stream::iter([Ok::<_, std::io::Error>(Bytes::from_static(b"first"))])
        .chain(stream::pending());
    let source = reqwest::Response::from(axum::http::Response::builder().header("ETag", "\"fixture\"")
        .body(reqwest::Body::wrap_stream(input)).unwrap());
    let response = media::remote_response(f.s.clone(), track, "best".into(), None, axum::http::Method::GET,
        (json!({"cache_allowed":false,"expected_size":12,"format":"flac"}), source)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body().into_data_stream();
    assert_eq!(body.next().await.unwrap().unwrap(), "first");
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            let queued = f.s.db.read(|c| Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE kind='cache_fill'
                AND json_extract(payload,'$.origin')='stream_all' AND json_extract(payload,'$.track_id')='qq-only')",
                [], |r| r.get::<_,bool>(0))?)).await.unwrap();
            if queued { break; }
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
    assert_eq!(f.s.resources.status(&f.s).await["used_bytes"], 12);
    drop(body);
    wait_buffer_memory(&f, 0).await;
    let (job, payload) = f.s.db.run(|c| {
        let (job, payload): (String, String) = c.query_row("SELECT id,payload FROM jobs WHERE kind='cache_fill'",
            [], |r| Ok((r.get(0)?,r.get(1)?)))?;
        c.execute("UPDATE jobs SET status='running' WHERE id=?1", [&job])?;
        Ok((job, serde_json::from_str::<Value>(&payload)?))
    }).await.unwrap();
    assert!(media::fill_cache(&f.s, &job, &payload).await.unwrap(), "declined originals require no download");
    assert_eq!(std::fs::read_dir(f.s.cache_dir().await).unwrap().count(), 0);
    f.s.plugin.stop("fixture-split").await;
}

#[tokio::test]
async fn cache_publication_streams_only_a_complete_file_and_recovers_own_staging(){
    let f=Fixture::new().await;let remote=super::playlist_sync::provider(&f).await;
    let data=Bytes::from(vec![9;16384]);let expected=data.clone();
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();let address=listener.local_addr().unwrap();
    let app=axum::Router::new().route("/audio",axum::routing::get(move||{let data=data.clone();async move{axum::http::Response::builder().header("ETag","\"cache-source\"").body(axum::body::Body::from(data)).unwrap()}}));
    let server=tokio::spawn(async move{axum::serve(listener,app).await.unwrap();});
    let mut value:Value=serde_json::from_slice(&std::fs::read(&remote).unwrap()).unwrap();value["source"]=json!({"url":format!("http://{address}/audio"),"format":"flac","cache_allowed":true,"expected_size":16384});std::fs::write(&remote,value.to_string()).unwrap();
    let track=crate::recommendations::select(&f.s,"example",None,vec![],1,false).await.unwrap().items.remove(0);
    let payload=json!({"track_id":track.id,"quality":"clean"});let job=crate::background::enqueue(&f.s,"cache_fill","test",payload.clone(),0).await.unwrap();let id=job.clone();f.s.db.run(move|c|{c.execute("UPDATE jobs SET status='running' WHERE id=?1",[id])?;Ok(())}).await.unwrap();
    assert!(media::fill_cache(&f.s,&job,&payload).await.unwrap());
    let (path,total)=f.s.db.run(|c|Ok(c.query_row("SELECT path,total_size FROM cache_entries WHERE complete=1",[],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?)))?)).await.unwrap();assert_eq!(total,16384);assert_eq!(std::fs::read(path).unwrap(),expected);
    let root=f.s.cache_dir().await;let interrupted=root.join(format!(".rmusic-incoming-{}",uuid::Uuid::new_v4()));std::fs::write(&interrupted,b"not complete").unwrap();let legacy=root.join("legacy-fragment");std::fs::write(&legacy,b"keep").unwrap();media::cleanup_incoming(&f.s).await.unwrap();assert!(!interrupted.exists());assert!(legacy.exists());
    f.s.plugin.stop("example").await;server.abort();
}
