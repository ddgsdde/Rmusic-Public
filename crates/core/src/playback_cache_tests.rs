use super::*;
use axum::{extract::Path, http::header, response::IntoResponse, routing::get};
use futures_util::{stream, StreamExt};
use rusqlite::{params, OptionalExtension};
use std::{path::PathBuf, time::Duration};
use tokio::sync::{mpsc, oneshot};

const ZONE: &str = "/api/v1/zones/zone-local";
const DEADLINE: Duration = Duration::from_secs(8);
const FIRST_CHUNK: usize = 4096;

struct Origin {
    requests: mpsc::Receiver<(String, Option<String>, oneshot::Sender<()>)>,
    server: tokio::task::JoinHandle<()>,
    log: PathBuf,
    audio: axum::body::Bytes,
}
impl Origin {
    async fn next(&mut self, id: &str) -> oneshot::Sender<()> {
        self.next_with_priority(id).await.1
    }

    async fn next_with_priority(&mut self, id: &str) -> (Option<String>, oneshot::Sender<()>) {
        let (track, priority, release) = tokio::time::timeout(DEADLINE, self.requests.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(track, id);
        (priority, release)
    }

    fn purposes(&self) -> Vec<String> {
        std::fs::read_to_string(&self.log)
            .unwrap()
            .lines()
            .map(|line| {
                let request: Value = serde_json::from_str(line).unwrap();
                request["params"]["purpose"].as_str().unwrap().to_owned()
            })
            .collect()
    }
}
impl Drop for Origin {
    fn drop(&mut self) {
        self.server.abort();
    }
}

async fn origin(f: &Fixture, ids: &[&str]) -> Origin {
    f.collection_tracks().await;
    let bytes = std::fs::read(f.s.config.data.join("catalog-fixtures/local-shared.wav")).unwrap();
    let audio = axum::body::Bytes::from(bytes);
    let (tx, requests) = mpsc::channel(8);
    let served = audio.clone();
    let transient = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let router = Router::new().route(
        "/asset/{id}",
        get(move |Path(id): Path<String>, headers: axum::http::HeaderMap| {
            let served = served.clone();
            let tx = tx.clone();
            let transient = transient.clone();
            async move {
                if id == "staged-headers" {
                    tokio::time::sleep(Duration::from_millis(150)).await;
                }
                let (release, wait) = oneshot::channel();
                let priority = headers.get("x-rmusic-original-priority").and_then(|value| value.to_str().ok()).map(str::to_owned);
                let _ = tx.send((id.clone(), priority, release)).await;
                if id == "transient-original" && transient.swap(false,std::sync::atomic::Ordering::Relaxed) {
                    let _ = wait.await;
                    return StatusCode::SERVICE_UNAVAILABLE.into_response();
                }
                let first = served.slice(..FIRST_CHUNK);
                let rest = served.slice(FIRST_CHUNK..);
                let input = stream::iter([Ok::<_, std::io::Error>(first)]).chain(stream::once(
                    async move {
                        wait.await.map_err(std::io::Error::other)?;
                        Ok(rest)
                    },
                ));
                let mut res = axum::response::Response::new(Body::from_stream(input));
                res.headers_mut()
                    .insert(header::CONTENT_LENGTH, served.len().into());
                if !id.ends_with("noetag") {
                    res.headers_mut()
                        .insert(header::ETAG, header::HeaderValue::from_static("\"qa-v1\""));
                }
                res
            }
        }),
    );
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/asset/", socket.local_addr().unwrap());
    let server = tokio::spawn(async move {
        axum::serve(socket, router).await.unwrap();
    });

    let dir = f.s.config.plugin_dir.join("qa-download");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("manifest.json"),
        json!({
            "id":"qa-download","capabilities":["separate_playback_stream_v1"],
            "quality_options":[{"id":"clean","label":"fixture"}]
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(dir.join("url"), url).unwrap();
    let log = dir.join("requests.jsonl");
    std::fs::write(
        dir.join("provider.py"),
        r#"
import json, sys
from pathlib import Path
root = Path(__file__).parent
url = (root / 'url').read_text()
for line in sys.stdin:
    request = json.loads(line)
    with (root / 'requests.jsonl').open('a') as log:
        print(json.dumps(request), file=log)
    params = request['params']
    track = params['track_id']
    if track == 'quality-missing':
        print(json.dumps({'id': request['id'], 'error': {'code': 'quality_unavailable',
                         'message': 'Requested quality is unavailable'}}), flush=True)
        continue
    allowed = track.startswith('cacheable-stream') or (params['purpose'] == 'original' and track != 'denied')
    actual = 'fixture-standard' if track == 'first' else params['quality']
    result = {'url': url + track, 'format': 'wav', 'quality': actual, 'original_priority': True,
              'cache_allowed': allowed, 'expires_in': 120}
    print(json.dumps({'id': request['id'], 'result': result}), flush=True)
"#,
    )
    .unwrap();
    let seed = library::get_track(&f.s, "qq-only".into()).await.unwrap();
    let tracks = ids
        .iter()
        .map(|id| {
            let mut track = seed.clone();
            track.id = (*id).into();
            track.title = (*id).into();
            track.source = "qa-download".into();
            track.recording_id = (*id).into();
            track
        })
        .collect::<Vec<_>>();
    f.s.db
        .run(move |c| {
            for track in tracks {
                library::upsert(c, &track, None, None, 0, 0, None, None)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    Origin {
        requests,
        server,
        log,
        audio,
    }
}

fn launch(
    f: &Fixture,
    method: &'static str,
    path: &str,
    body: Option<Value>,
) -> tokio::task::JoinHandle<(StatusCode, Value)> {
    let (app, token, path) = (f.app.clone(), f.token.clone(), path.to_owned());
    tokio::spawn(async move { call(&app, method, &path, Some(&token), body).await })
}

fn media_request(
    f: &Fixture,
    path: &str,
    range: Option<&str>,
) -> tokio::task::JoinHandle<axum::response::Response> {
    let mut request = Request::builder()
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {}", f.token));
    if let Some(range) = range {
        request = request.header(header::RANGE, range);
    }
    let request = request.body(Body::empty()).unwrap();
    let app = f.app.clone();
    tokio::spawn(async move { app.oneshot(request).await.unwrap() })
}

async fn download_first(f: &Fixture) {
    assert_eq!(
        f.call(
            "PATCH",
            "/api/v1/settings",
            Some(json!({
                "playback_start_mode":"download_first","playback_cache_mode":"manual"
            }))
        )
        .await
        .0,
        StatusCode::OK
    );
}

async fn cached(f: &Fixture, track: &str) -> Option<(String, bool, bool)> {
    let track = track.to_owned();
    f.s.db.read(move |c| Ok(c.query_row(
        "SELECT path,complete,manual_retained FROM cache_entries WHERE track_id=?1 ORDER BY complete DESC LIMIT 1",
        [track], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
    ).optional()?)).await.unwrap()
}

#[tokio::test]
async fn playback_ticket_waits_for_the_original_and_cancels_when_skipped() {
    let f = Fixture::new().await;
    let mut upstream = origin(&f, &["first", "remote-skipped"]).await;
    download_first(&f).await;
    let route = "/api/v1/library/tracks/first/ticket";
    let (status, ticket) = f.call("GET", route, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(ticket["api_path"].is_string());
    assert!(upstream.requests.try_recv().is_err());

    let skipped = launch(&f, "GET", "/api/v1/library/tracks/remote-skipped/ticket?prepare=true", None);
    let mut abandoned = upstream.next("remote-skipped").await;
    skipped.abort();
    let _ = skipped.await;
    tokio::time::timeout(DEADLINE, abandoned.closed()).await.unwrap();
    assert!(cached(&f, "remote-skipped").await.is_none());

    let request = launch(&f, "GET", &format!("{route}?prepare=true"), None);
    let release = upstream.next("first").await;
    assert!(!request.is_finished());
    release.send(()).unwrap();
    let (status, ticket) = tokio::time::timeout(DEADLINE, request).await.unwrap().unwrap();
    assert_eq!(status, StatusCode::OK, "{ticket}");
    assert!(ticket["api_path"].as_str().unwrap().starts_with("api/v1/media/first?ticket="));
    assert!(cached(&f, "first").await.unwrap().1);
}

#[tokio::test]
async fn original_playback_recovers_from_one_transient_response_before_headers() {
    let f = Fixture::new().await;
    let mut upstream = origin(&f, &["transient-original"]).await;
    download_first(&f).await;
    let mut request = launch(&f, "POST", &format!("{ZONE}/play"),
                             Some(json!({"track_id":"transient-original"})));
    upstream.next("transient-original").await.send(()).unwrap();
    let second = tokio::select! {
        completed = &mut request => panic!("did not retry the temporary source failure: {:?}",completed.unwrap()),
        next = upstream.next("transient-original") => next,
    };
    second.send(()).unwrap();
    let (status, zone) = tokio::time::timeout(DEADLINE, request).await.unwrap().unwrap();
    assert_eq!(status, StatusCode::OK, "{zone}");
    assert_eq!(zone["status"], "playing");
    assert!(cached(&f, "transient-original").await.unwrap().1);
    assert_eq!(upstream.purposes(), ["original"]);
}

#[tokio::test]
async fn zone_waits_for_full_original_and_compact_snapshot_reports_real_queue() {
    let f = Fixture::new().await;
    let mut upstream = origin(&f, &["first"]).await;
    download_first(&f).await;
    let mut events = f.s.events.subscribe();
    let (tx, mut commands) = mpsc::channel(8);
    f.s.bridges.write().await.insert("browser-local".into(), tx);
    let request = launch(
        &f,
        "POST",
        &format!("{ZONE}/play"),
        Some(json!({"track_id":"first"})),
    );
    let release = upstream.next("first").await;
    let progress = tokio::time::timeout(DEADLINE, async {
        loop {
            let event = events.recv().await.unwrap();
            let prep = &event["data"]["preparing"];
            if event["type"] == "zone_preparing" && prep["downloaded_bytes"] == FIRST_CHUNK {
                break prep.clone();
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(progress["total_bytes"], upstream.audio.len());
    let (_, zones) = f.call("GET", "/api/v1/zones?view=state", None).await;
    let z = &zones["items"][0];
    assert_eq!(z["preparing"], progress);
    assert_eq!(z["queue"], json!([]));
    assert_eq!(z["queue_length"], 1);
    assert_eq!(z["status"], "stopped");
    let mut target = models::Zone::new("target".into(), "Target".into(), "browser-target".into());
    f.s.save_zone_action(&mut target, None).await.unwrap();
    let (status, error) = f
        .call(
            "POST",
            &format!("{ZONE}/transfer"),
            Some(json!({
                "target_zone_id":"target","expected_playback_id":null
            })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "transfer_preparing");
    assert!(!cached(&f, "first").await.unwrap().1);
    assert!(!request.is_finished());
    assert_eq!(commands.try_recv().unwrap()["type"], "stop");
    assert!(commands.try_recv().is_err());
    release.send(()).unwrap();
    let (status, z) = tokio::time::timeout(DEADLINE, request)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(status, StatusCode::OK, "{z}");
    assert_eq!(z["status"], "playing");
    assert!(z["preparing"].is_null());
    assert_eq!(commands.try_recv().unwrap()["type"], "play");
    let (path, complete, manual) = cached(&f, "first").await.unwrap();
    assert!(complete && !manual);
    assert_eq!(std::fs::read(path).unwrap(), upstream.audio.as_ref());
    let (status, info) = f.call("GET", "/api/v1/library/tracks/first/audio-info", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(info["requested_quality"], "clean");
    assert_eq!(info["quality"], "fixture-standard");
    assert_eq!(upstream.purposes(), ["original"]);

    let (_, entry) = f
        .call("POST", "/api/v1/library/tracks/first/cache", None)
        .await;
    assert!(entry["cache_id"].is_string());
    assert!(cached(&f, "first").await.unwrap().2);
    f.s.plugin.stop("qa-download").await;
}

#[tokio::test]
async fn provider_prefetches_the_next_original_and_reuses_it_on_switch() {
    let f = Fixture::new().await;
    let mut upstream = origin(&f, &["current", "next", "later"]).await;
    let manifest = f.s.config.plugin_dir.join("qa-download/manifest.json");
    let mut descriptor: Value = serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
    descriptor["capabilities"].as_array_mut().unwrap().push(json!("original_cache"));
    descriptor["original_download_concurrency"] = json!({"max":3,"default":3});
    descriptor["playback_policies"] = json!(["download_first", "stream_all"]);
    std::fs::write(&manifest, descriptor.to_string()).unwrap();
    assert_eq!(f.call("PATCH", "/api/v1/providers/qa-download/playback-policy",
        Some(json!({"start":"download_first","retention":"always"}))).await.0, StatusCode::OK);
    assert_eq!(f.call("PATCH", "/api/v1/cache", Some(json!({
        "portable_directory":f.s.config.data.join("archive"),"archive_limit_bytes":104857600,
    }))).await.0, StatusCode::OK);
    const SETTINGS: &str = "/api/v1/providers/qa-download/download-concurrency";
    assert_eq!(f.call("GET", SETTINGS, None).await.1["concurrency"], 3);
    assert_eq!(f.call("PATCH", SETTINGS, Some(json!({"concurrency":4}))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(f.call("PATCH", SETTINGS, Some(json!({"concurrency":2}))).await.1["concurrency"], 2);
    assert_eq!(f.call("GET", SETTINGS, None).await.1["concurrency"], 2);
    let (tx, _commands) = mpsc::channel(16);
    f.s.bridges.write().await.insert("browser-local".into(), tx);
    assert_eq!(f.call("PUT", &format!("{ZONE}/queue"),
        Some(json!({"track_ids":["current","next","later"]}))).await.0, StatusCode::OK);
    let play = launch(&f, "POST", &format!("{ZONE}/play"), Some(json!({"queue_index":0})));
    let (kind, release) = upstream.next_with_priority("current").await;
    assert!(kind.is_none());
    assert!(upstream.requests.try_recv().is_err());
    release.send(()).unwrap();
    assert_eq!(play.await.unwrap().0, StatusCode::OK);
    let (kind, release) = upstream.next_with_priority("next").await;
    assert_eq!(kind.as_deref(), Some("next"));
    assert!(upstream.requests.try_recv().is_err());
    let advance = launch(&f, "POST", &format!("{ZONE}/next"), None);
    release.send(()).unwrap();
    let (status, zone) = tokio::time::timeout(DEADLINE, advance).await.unwrap().unwrap();
    assert_eq!(status, StatusCode::OK, "{zone}");
    assert_eq!(zone["track"]["id"], "next");
    assert!(cached(&f, "next").await.unwrap().1);
    let (_, release) = upstream.next_with_priority("later").await;
    release.send(()).unwrap();
    tokio::time::timeout(DEADLINE, async {
        while !cached(&f, "later").await.is_some_and(|(_, complete, _)| complete) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.unwrap();
    let archive_status = || f.s.db.read(|c| Ok(c.query_row(
        "SELECT x.status FROM cache_exports x JOIN cache_entries e ON e.id=x.cache_id WHERE e.track_id='later'",
        [], |r| r.get::<_, String>(0)).optional()?));
    assert_eq!(archive_status().await.unwrap(), None);
    let (status, zone) = f.call("POST", &format!("{ZONE}/next"), None).await;
    assert_eq!(status, StatusCode::OK, "{zone}");
    assert_eq!(zone["track"]["id"], "later");
    assert_eq!(archive_status().await.unwrap().as_deref(), Some("pending"));
    let rows = std::fs::read_to_string(&upstream.log).unwrap();
    assert_eq!(rows.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["params"]["track_id"] == "next" && line["params"]["download_concurrency"] == 2).count(), 1);
    assert_eq!(rows.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["params"]["track_id"] == "later").count(), 1);
    f.s.plugin.stop("qa-download").await;
}

#[tokio::test]
async fn direct_playback_archives_a_complete_cache_under_the_provider_policy() {
    let f = Fixture::new().await;
    let mut upstream = origin(&f, &["direct"]).await;
    download_first(&f).await;
    let path = "/api/v1/media/direct";
    let request = media_request(&f, path, None);
    upstream.next("direct").await.send(()).unwrap();
    assert_eq!(request.await.unwrap().status(), StatusCode::OK);
    let archive = f.s.config.data.join("archive");
    assert_eq!(f.call("PATCH", "/api/v1/cache", Some(json!({
        "portable_directory": archive, "archive_limit_bytes": 104857600,
    }))).await.0, StatusCode::OK);
    f.s.db.run(|c| {
        c.execute("INSERT INTO settings(key,value) VALUES('provider:qa-download:cache_retention','\"always\"')", [])?;
        Ok(())
    }).await.unwrap();
    let archive_status = || f.s.db.read(|c| Ok(c.query_row(
        "SELECT x.status FROM cache_exports x JOIN cache_entries e ON e.id=x.cache_id WHERE e.track_id='direct'",
        [], |row| row.get::<_,String>(0),
    ).optional()?));
    let head = Request::builder().method("HEAD").uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {}", f.token)).body(Body::empty()).unwrap();
    assert_eq!(f.app.clone().oneshot(head).await.unwrap().status(), StatusCode::OK);
    assert_eq!(archive_status().await.unwrap(), None);
    let hit = media_request(&f, path, Some("bytes=0-127")).await.unwrap();
    assert_eq!(hit.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(hit.headers()["x-rmusic-cache"], "complete");
    assert_eq!(archive_status().await.unwrap().as_deref(), Some("pending"));
    assert!(upstream.requests.try_recv().is_err());
    assert!(!cached(&f, "direct").await.unwrap().2);
}

#[tokio::test]
async fn missing_hdd_original_reenters_the_memory_tier() {
    let mut f = Fixture::new().await;
    let mut upstream = origin(&f, &["restore"]).await;
    download_first(&f).await;
    let first = media_request(&f, "/api/v1/media/restore", None);
    upstream.next("restore").await.send(()).unwrap();
    assert_eq!(first.await.unwrap().status(), StatusCode::OK);
    let (old_path, _, _) = cached(&f, "restore").await.unwrap();
    let archive = f.s.config.data.join("archive");
    assert_eq!(f.call("PATCH", "/api/v1/cache", Some(json!({
        "portable_directory": archive, "archive_limit_bytes": 104857600,
    }))).await.0, StatusCode::OK);
    let memory = f.s.config.data.join("memory-tier");
    std::fs::create_dir(&memory).unwrap();
    f.s.memory_cache_directory = Some(memory.clone());
    let missing = f.s.portable_dir().await.join("Albums/artist/album/restore.wav");
    let path = missing.to_string_lossy().into_owned();
    f.s.db.run(move |c| {
        c.execute("UPDATE cache_entries SET path=?1,content_etag='canonical' WHERE track_id='restore'",[path])?;
        Ok(())
    }).await.unwrap();
    std::fs::remove_file(old_path).unwrap();
    let state = f.s.clone();
    let track = library::get_track(&state, "restore".into()).await.unwrap();
    let quality = crate::catalog::quality(&state, &track.source).await;
    let fill = tokio::spawn(async move {
        media::prepare_download(&state,track,&quality,&tokio_util::sync::CancellationToken::new(),None).await
    });
    upstream.next("restore").await.send(()).unwrap();
    let _file = fill.await.unwrap().unwrap();
    let (path, complete, manual) = cached(&f,"restore").await.unwrap();
    assert_eq!(path.as_str().rsplit_once('/').unwrap().0, memory.to_str().unwrap());
    assert!(complete && !manual);
    assert!(!missing.exists());
    assert_eq!(f.s.db.read(|c| Ok(c.query_row(
        "SELECT x.status FROM cache_exports x JOIN cache_entries c ON c.id=x.cache_id WHERE c.track_id='restore'",
        [], |row| row.get::<_,String>(0),
    )?)).await.unwrap(),"pending");
}

#[tokio::test]
async fn equivalent_quality_settings_reuse_the_same_complete_file() {
    let f = Fixture::new().await;
    let mut upstream = origin(&f, &["first"]).await;
    let manifest = f.s.config.plugin_dir.join("qa-download/manifest.json");
    let mut descriptor: Value = serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
    descriptor["quality_options"] = json!([{"id":"legacy","label":"old automatic"}]);
    std::fs::write(&manifest, descriptor.to_string()).unwrap();
    download_first(&f).await;
    let path = "/api/v1/media/first";
    let first = media_request(&f, path, None);
    upstream.next("first").await.send(()).unwrap();
    let first = first.await.unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    let etag = first.headers()[header::ETAG].clone();
    assert_eq!(axum::body::to_bytes(first.into_body(), 2_000_000).await.unwrap(), upstream.audio);

    descriptor["quality_options"] = json!([
        {"id":"clean","label":"automatic"},
        {"id":"standard","label":"standard only","cache_actual_quality":"fixture-standard"},
        {"id":"high","label":"high only","cache_actual_quality":"fixture-high"}
    ]);
    descriptor["quality_aliases"] = json!({"legacy":"clean"});
    std::fs::write(&manifest, descriptor.to_string()).unwrap();
    for quality in ["legacy", "standard"] {
        let (status, _) = f.call("PATCH", "/api/v1/providers/qa-download/quality", Some(json!({"quality":quality}))).await;
        assert_eq!(status, StatusCode::OK);
        let result = tokio::time::timeout(DEADLINE, media_request(&f, path, None)).await.unwrap().unwrap();
        assert_eq!(result.status(), StatusCode::OK);
        assert_eq!(result.headers()["X-RMusic-Cache"], "complete");
        assert_eq!(result.headers()[header::ETAG], etag);
        assert_eq!(axum::body::to_bytes(result.into_body(), 2_000_000).await.unwrap(), upstream.audio);
        let (status, info) = f.call("GET", "/api/v1/library/tracks/first/audio-info", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(info["quality"], "fixture-standard");
        assert_eq!(info["requested_quality"], if quality == "legacy" { "clean" } else { quality });
    }
    let track = library::get_track(&f.s, "first".into()).await.unwrap();
    assert!(media::retain_complete(&f.s, &track, "high").await.unwrap().is_none());
    assert!(upstream.requests.try_recv().is_err());
    assert_eq!(upstream.purposes(), vec!["original"]);
    f.s.plugin.stop("qa-download").await;
}

#[tokio::test]
async fn zone_stop_replace_and_clear_cancel_the_pending_intent() {
    let f = Fixture::new().await;
    let mut upstream = origin(&f, &["slow", "replacement"]).await;
    download_first(&f).await;
    let play = format!("{ZONE}/play");
    let queue = format!("{ZONE}/queue");
    let old = launch(&f, "POST", &play, Some(json!({"track_id":"slow"})));
    let _old_body = upstream.next("slow").await;
    let newest = launch(&f, "POST", &play, Some(json!({"track_id":"replacement"})));
    let newest_body = upstream.next("replacement").await;
    let (status, error) = tokio::time::timeout(DEADLINE, old).await.unwrap().unwrap();
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "zone_preparation_superseded");
    let (status, stopped) = f.call("POST", &format!("{ZONE}/stop"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(stopped["preparing"].is_null());
    assert_eq!(stopped["status"], "stopped");
    assert_eq!(
        tokio::time::timeout(DEADLINE, newest)
            .await
            .unwrap()
            .unwrap()
            .0,
        StatusCode::CONFLICT
    );
    drop(newest_body);

    let pending = launch(&f, "POST", &play, Some(json!({"queue_index":0})));
    let _body = upstream.next("slow").await;
    let (_, clear) = f.call("DELETE", &queue, None).await;
    assert_eq!(clear["queue"], json!([]));
    assert!(clear["preparing"].is_null());
    assert_eq!(
        tokio::time::timeout(DEADLINE, pending)
            .await
            .unwrap()
            .unwrap()
            .0,
        StatusCode::CONFLICT
    );
    assert!(cached(&f, "slow").await.is_none_or(|(_, complete, _)| !complete));
    assert!(cached(&f, "replacement").await.is_none_or(|(_, complete, _)| !complete));
    f.s.plugin.stop("qa-download").await;
}

#[tokio::test]
async fn queue_jump_next_previous_ended_and_playing_replacement_wait() {
    let f = Fixture::new().await;
    let mut upstream = origin(&f, &["next", "eof-noetag", "jump", "replacement"]).await;
    download_first(&f).await;
    let play = format!("{ZONE}/play");
    let queue = format!("{ZONE}/queue");
    let (_, z) = f
        .call(
            "PUT",
            &queue,
            Some(json!({"track_ids":["local-shared","next","eof-noetag","jump"]})),
        )
        .await;
    assert_eq!(z["queue"].as_array().unwrap().len(), 4);
    assert_eq!(f.call("POST", &play, None).await.0, StatusCode::OK);
    let pending = launch(&f, "POST", &format!("{ZONE}/next"), None);
    let release = upstream.next("next").await;
    assert!(!pending.is_finished());
    let (status, z) = f.call("POST", &format!("{ZONE}/previous"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(z["track"]["id"], "local-shared");
    assert_eq!(
        tokio::time::timeout(DEADLINE, pending)
            .await
            .unwrap()
            .unwrap()
            .0,
        StatusCode::CONFLICT
    );
    drop(release);

    let pending = launch(&f, "POST", &play, Some(json!({"queue_index":1})));
    upstream.next("next").await.send(()).unwrap();
    let (status, z) = tokio::time::timeout(DEADLINE, pending)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(status, StatusCode::OK, "{z}");
    let ended = launch(
        &f,
        "POST",
        &format!("{ZONE}/ended"),
        Some(json!({
            "track_id":"next","playback_id":z["playback_id"],"position":30
        })),
    );
    let release = upstream.next("eof-noetag").await;
    assert!(!ended.is_finished());
    release.send(()).unwrap();
    let (status, z) = tokio::time::timeout(DEADLINE, ended)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(status, StatusCode::OK, "{z}");
    assert_eq!(z["track"]["id"], "eof-noetag");
    assert!(cached(&f, "eof-noetag").await.unwrap().1);
    let pending = launch(&f, "POST", &play, Some(json!({"queue_index":3})));
    let release = upstream.next("jump").await;
    assert!(!pending.is_finished());
    release.send(()).unwrap();
    assert_eq!(
        tokio::time::timeout(DEADLINE, pending)
            .await
            .unwrap()
            .unwrap()
            .0,
        StatusCode::OK
    );

    let put = launch(
        &f,
        "PUT",
        &format!("{queue}?view=state"),
        Some(json!({"track_ids":["replacement"],"queue_index":0})),
    );
    let release = upstream.next("replacement").await;
    assert!(!put.is_finished());
    release.send(()).unwrap();
    let (status, z) = tokio::time::timeout(DEADLINE, put).await.unwrap().unwrap();
    assert_eq!(status, StatusCode::OK, "{z}");
    assert_eq!(z["queue_length"], 1);
    assert_eq!(z["status"], "playing");
    assert_eq!(z["track"]["id"], "replacement");
    f.s.plugin.stop("qa-download").await;
}

#[tokio::test]
async fn direct_range_and_pcm_wait_for_complete_file() {
    let f = Fixture::new().await;
    let mut upstream = origin(&f, &["range", "pcm-noetag"]).await;
    download_first(&f).await;
    let range = media_request(&f, "/api/v1/media/range", Some("bytes=0-9"));
    let release = upstream.next("range").await;
    assert!(!range.is_finished());
    release.send(()).unwrap();
    let response = tokio::time::timeout(DEADLINE, range)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(response.headers()["x-rmusic-cache"], "complete");
    assert_eq!(
        &to_bytes(response.into_body(), 100).await.unwrap()[..],
        &upstream.audio[..10]
    );
    assert!(cached(&f, "range").await.unwrap().1);

    let pcm = media_request(&f, "/api/v1/pcm/pcm-noetag?rate=48000", None);
    let release = upstream.next("pcm-noetag").await;
    assert!(!pcm.is_finished());
    release.send(()).unwrap();
    let response = tokio::time::timeout(DEADLINE, pcm).await.unwrap().unwrap();
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "{:?}",
        response.headers()
    );
    assert!(!to_bytes(response.into_body(), 2 * 1024 * 1024)
        .await
        .unwrap()
        .is_empty());
    assert!(cached(&f, "pcm-noetag").await.unwrap().1);
    assert_eq!(upstream.purposes(), ["original", "original"]);
    f.s.plugin.stop("qa-download").await;
}

#[tokio::test]
async fn refused_or_over_budget_source_reports_errors_without_streaming() {
    let f = Fixture::new().await;
    let mut upstream = origin(&f, &["quality-missing", "denied", "over-budget", "broken-noetag"]).await;
    download_first(&f).await;
    assert_eq!(
        f.call("PATCH", "/api/v1/cache", Some(json!({"limit_bytes":16})))
            .await
            .0,
        StatusCode::OK
    );
    for (track, status, code) in [
        (
            "quality-missing",
            StatusCode::UNPROCESSABLE_ENTITY,
            "quality_unavailable",
        ),
        (
            "quality-missing",
            StatusCode::UNPROCESSABLE_ENTITY,
            "quality_unavailable",
        ),
        (
            "denied",
            StatusCode::UNPROCESSABLE_ENTITY,
            "source_not_cacheable",
        ),
        (
            "over-budget",
            StatusCode::INSUFFICIENT_STORAGE,
            "cache_capacity_exhausted",
        ),
    ] {
        let request = launch(
            &f,
            "POST",
            &format!("{ZONE}/play"),
            Some(json!({"track_id":track})),
        );
        let _body = if track == "denied" || track == "quality-missing" {
            None
        } else {
            Some(upstream.next(track).await)
        };
        let (actual, error) = tokio::time::timeout(DEADLINE, request)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(actual, status, "{error}");
        assert_eq!(error["error"]["code"], code);
        let (_, z) = f.call("GET", ZONE, None).await;
        assert_eq!(z["status"], "stopped");
        assert!(z["preparing"].is_null());
        assert!(cached(&f, track).await.is_none());
    }
    assert_eq!(
        f.call(
            "PATCH",
            "/api/v1/cache",
            Some(json!({"limit_bytes":200000}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let broken = launch(
        &f,
        "POST",
        &format!("{ZONE}/play"),
        Some(json!({"track_id":"broken-noetag"})),
    );
    drop(upstream.next("broken-noetag").await);
    let (status, error) = tokio::time::timeout(DEADLINE, broken)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{error}");
    assert_eq!(error["error"]["code"], "download_first_failed");
    assert_eq!(f.s.zones.read().await["zone-local"].status, "stopped");
    assert!(cached(&f, "broken-noetag")
        .await
        .is_none_or(|(_, complete, _)| !complete));
    assert_eq!(upstream.purposes(), ["original", "original", "original", "original"]);
    f.s.plugin.stop("qa-download").await;
}

#[tokio::test]
async fn staged_original_has_a_longer_header_deadline_than_playback() {
    let mut f = Fixture::new().await;
    let mut upstream = origin(&f, &["staged-headers"]).await;
    f.s.http = reqwest::Client::builder()
        .read_timeout(Duration::from_millis(50))
        .build().unwrap();
    f.s.original_http = reqwest::Client::builder()
        .read_timeout(Duration::from_secs(2))
        .build().unwrap();
    let track = library::get_track(&f.s, "staged-headers".into()).await.unwrap();
    let (_, mut response, _) = crate::source_stream::open_original(&f.s, &track, "clean", None).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    upstream.next(&track.id).await.send(()).unwrap();
    assert!(response.chunk().await.unwrap().is_some());
    let error = crate::source_stream::open(&f.s, &track, "clean", None).await.unwrap_err();
    assert_eq!(error.1, "upstream_failed");
    f.s.plugin.stop("qa-download").await;
}

#[tokio::test]
async fn stream_all_starts_playback_before_publishing_the_separate_original() {
    let f = Fixture::new().await;
    let mut upstream = origin(&f, &["playback-only", "denied"]).await;
    assert_eq!(f.call("PATCH", "/api/v1/settings",
        Some(json!({"playback_start_mode":"stream","playback_cache_mode":"all","song_fetch_concurrency":1}))).await.0,
        StatusCode::OK);
    crate::background::spawn(f.s.clone());

    let request = media_request(&f, "/api/v1/media/playback-only", None);
    let release_playback = upstream.next("playback-only").await;
    let response = tokio::time::timeout(DEADLINE, request).await.unwrap().unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body().into_data_stream();
    let first = tokio::time::timeout(DEADLINE, async {
        let mut prefix = Vec::new();
        while prefix.len() < FIRST_CHUNK {
            prefix.extend_from_slice(&body.next().await.unwrap().unwrap());
        }
        prefix
    }).await.unwrap();
    assert_eq!(first, upstream.audio.slice(..FIRST_CHUNK));
    let release_original = upstream.next("playback-only").await;
    let (_, running) = f.call("GET", "/api/v1/cache?include_partial=true", None).await;
    assert_eq!(running["entries"], json!([]));
    assert!(std::fs::read_dir(f.s.cache_dir().await).unwrap().all(|entry|
        entry.unwrap().path().extension().is_none_or(|ext| ext != "partial")));
    release_playback.send(()).unwrap();
    while let Some(frame) = body.next().await { frame.unwrap(); }
    release_original.send(()).unwrap();

    let (path, _, retained) = tokio::time::timeout(DEADLINE, async {
        loop {
            if let Some(entry) = cached(&f, "playback-only").await.filter(|entry| entry.1) { break entry; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.unwrap();
    assert!(!retained);
    assert_eq!(std::fs::read(path).unwrap(), upstream.audio);
    assert_eq!(std::fs::read_dir(f.s.cache_dir().await).unwrap().count(), 1);
    assert_eq!(upstream.purposes(), ["playback", "original"]);

    let hit = media_request(&f, "/api/v1/media/playback-only", None).await.unwrap();
    assert_eq!(hit.headers()["x-rmusic-cache"], "complete");
    assert_eq!(to_bytes(hit.into_body(), 200000).await.unwrap(), upstream.audio);
    let request = media_request(&f, "/api/v1/media/denied", None);
    let release = upstream.next("denied").await;
    let response = tokio::time::timeout(DEADLINE, request).await.unwrap().unwrap();
    release.send(()).unwrap();
    assert_eq!(to_bytes(response.into_body(), 200000).await.unwrap(), upstream.audio);
    tokio::time::timeout(DEADLINE, async {
        loop {
            let finished = f.s.db.read(|c| Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE kind='cache_fill'
                AND json_extract(payload,'$.track_id')='denied' AND status='completed')", [], |r| r.get::<_,bool>(0))?)).await.unwrap();
            if finished { break; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.unwrap();
    assert!(upstream.requests.try_recv().is_err(), "a rejected original must never be requested");
    assert!(cached(&f, "denied").await.is_none());
    assert_eq!(upstream.purposes(), ["playback", "original", "playback", "original"]);
    f.s.plugin.stop("qa-download").await;
}

#[tokio::test]
async fn stream_all_reuses_direct_source_and_discards_interrupted_staging() {
    let f = Fixture::new().await;
    let mut upstream = origin(&f, &["cacheable-stream", "cacheable-stream-interrupted"]).await;
    std::fs::write(upstream.log.with_file_name("manifest.json"),
        json!({"id":"qa-download","quality_options":[{"id":"clean","label":"fixture"}]}).to_string()).unwrap();
    assert_eq!(f.call("PATCH", "/api/v1/settings", Some(json!({
        "playback_start_mode":"stream", "playback_cache_mode":"all"
    }))).await.0, StatusCode::OK);

    let request = media_request(&f, "/api/v1/media/cacheable-stream", Some("bytes=0-"));
    upstream.next("cacheable-stream").await.send(()).unwrap();
    let response = request.await.unwrap();
    assert_eq!(to_bytes(response.into_body(), 200000).await.unwrap(), upstream.audio);
    let (path, _, retained) = tokio::time::timeout(DEADLINE, async {
        loop {
            if let Some(entry) = cached(&f, "cacheable-stream").await.filter(|entry| entry.1) { break entry; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.expect("the playback request must publish the cache without a background worker");
    assert!(!retained);
    assert_eq!(std::fs::read(path).unwrap(), upstream.audio);
    assert!(upstream.requests.try_recv().is_err());

    let request = media_request(&f, "/api/v1/media/cacheable-stream-interrupted", None);
    let held = upstream.next("cacheable-stream-interrupted").await;
    let mut body = request.await.unwrap().into_body().into_data_stream();
    assert!(!body.next().await.unwrap().unwrap().is_empty());
    tokio::time::timeout(DEADLINE, async {
        while !std::fs::read_dir(f.s.cache_dir().await).unwrap()
            .any(|entry| entry.unwrap().file_name().to_string_lossy().starts_with(".rmusic-incoming-")) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.expect("the partial response is actively staged before disconnection");
    drop(body);
    tokio::time::timeout(DEADLINE, async {
        loop {
            let staged = std::fs::read_dir(f.s.cache_dir().await).unwrap()
                .any(|entry| entry.unwrap().file_name().to_string_lossy().starts_with(".rmusic-incoming-"));
            if cached(&f, "cacheable-stream-interrupted").await.is_none() && !staged { break; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.unwrap();
    assert!(upstream.requests.try_recv().is_err());
    drop(held);
    f.s.plugin.stop("qa-download").await;
}

#[tokio::test]
async fn stream_manual_does_not_write_or_enqueue_and_explicit_fill_is_retained() {
    let f = Fixture::new().await;
    let mut upstream = origin(&f, &["cacheable-stream"]).await;
    let (_, settings) = f.call("GET", "/api/v1/settings", None).await;
    assert_eq!(settings["playback_start_mode"], "stream");
    assert_eq!(settings["playback_cache_mode"], "full");
    assert_eq!(settings["cache_eviction_mode"], "least_played");
    assert_eq!(
        f.call(
            "PATCH",
            "/api/v1/settings",
            Some(json!({"playback_cache_mode":"manual"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let read = media_request(&f, "/api/v1/media/cacheable-stream", None);
    let release = upstream.next("cacheable-stream").await;
    let response = tokio::time::timeout(DEADLINE, read).await.unwrap().unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    release.send(()).unwrap();
    assert_eq!(
        to_bytes(response.into_body(), 200000).await.unwrap(),
        upstream.audio
    );
    assert!(cached(&f, "cacheable-stream").await.is_none());
    let count =
        f.s.db
            .run(|c| {
                let tx = c.transaction()?;
                crate::cache_policy::heard(&tx, "cacheable-stream", 30., 0., 10.)?;
                let count = tx.query_row(
                    "SELECT COUNT(*) FROM jobs WHERE kind='cache_fill'",
                    [],
                    |r| r.get::<_, i64>(0),
                )?;
                tx.commit()?;
                Ok(count)
            })
            .await
            .unwrap();
    assert_eq!(count, 0);
    let (_, job) = f
        .call(
            "POST",
            "/api/v1/library/tracks/cacheable-stream/cache",
            None,
        )
        .await;
    let key = job["job_id"].as_str().unwrap().to_owned();
    let (payload, state) = (
        json!({"track_id":"cacheable-stream","origin":"manual","quality":"clean"}),
        f.s.clone(),
    );
    let wk = key.clone();
    f.s.db
        .run(move |c| {
            c.execute("UPDATE jobs SET status='running' WHERE id=?1", [wk])?;
            Ok(())
        })
        .await
        .unwrap();
    let fill =
        tokio::spawn(async move { media::fill_cache(&state, &key, &payload).await.unwrap() });
    upstream.next("cacheable-stream").await.send(()).unwrap();
    assert!(tokio::time::timeout(DEADLINE, fill).await.unwrap().unwrap());
    assert!(cached(&f, "cacheable-stream").await.unwrap().2);
    f.s.plugin.stop("qa-download").await;
}

#[tokio::test]
async fn output_group_can_stop_before_the_original_download_finishes() {
    let f = Fixture::new().await;
    let mut upstream = origin(&f, &["group-track"]).await;
    download_first(&f).await;
    for id in ["left", "right"] {
        let endpoint = format!("fixture-output-{id}");
        f.s.save_zone(models::Zone::new(id.into(), id.into(), endpoint.clone()))
            .await
            .unwrap();
        let (tx, mut rx) = mpsc::channel::<Value>(8);
        tokio::spawn(async move { while rx.recv().await.is_some() {} });
        f.s.bridges.write().await.insert(endpoint.clone(), tx);
        f.s.endpoints.write().await.insert(endpoint.clone(), json!({
            "id":endpoint,"bridge_protocol":{"major":1,"negotiated":true,"transport":"media_pull","group":true},"kind":"alsa","online":true,"capabilities":{"http_pull":true,"continuous_pcm":true,
                "platform":"linux","playback_instance":true,"scheduled_start_v1":true,
                "scheduled_queue_v1":true,"group_output_v2":true,"group_output_final_v2":true,
                "measured_listens_v2":true,"host_clock_v1":true,"device_clock_v1":true,"programme_clock_v1":true
            }
        }));
    }
    let (status,group) = f.call("POST","/api/v1/device-groups",Some(json!({
        "request_id":uuid::Uuid::new_v4().to_string(),"name":"Test group","zone_ids":["left","right"],"source_zone_id":"left"
    }))).await;
    assert_eq!(status, StatusCode::CREATED, "{group}");
    let id = group["zone_id"].as_str().unwrap();
    let play = launch(
        &f,
        "POST",
        &format!("/api/v1/zones/{id}/play"),
        Some(json!({"track_id":"group-track"})),
    );
    let _release = upstream.next("group-track").await;
    let (_, snapshot) = f.call("GET", "/api/v1/zones?view=state", None).await;
    let z = snapshot["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|z| z["id"] == id)
        .unwrap();
    assert_eq!(z["queue_length"], 1);
    assert_eq!(z["preparing"]["track_id"], "group-track");
    let (status, z) = tokio::time::timeout(
        DEADLINE,
        f.call("POST", &format!("/api/v1/zones/{id}/stop"), None),
    )
    .await
    .unwrap();
    assert_eq!(status, StatusCode::OK, "{z}");
    assert_eq!(z["status"], "stopped");
    assert!(z["preparing"].is_null());
    assert_eq!(
        tokio::time::timeout(DEADLINE, play)
            .await
            .unwrap()
            .unwrap()
            .0,
        StatusCode::CONFLICT
    );
    assert!(cached(&f, "group-track")
        .await
        .is_none_or(|(_, complete, _)| !complete));
    f.s.plugin.stop("qa-download").await;
}

async fn entry(f: &Fixture, id: &str, age: u32, complete: bool) -> PathBuf {
    let path = f.s.cache_dir().await.join(id);
    std::fs::write(&path, [0; 10]).unwrap();
    let (id, file) = (id.to_owned(), path.clone());
    f.s.db.run(move |c| {
        c.execute("INSERT INTO cache_entries(id,track_id,path,format,size,total_size,complete,last_access)
            VALUES(?1,?1,?2,'flac',10,10,?3,unixepoch()-?4*86400)",
            params![id,file.to_string_lossy(),complete,age])?;
        Ok(())
    }).await.unwrap();
    path
}

async fn alias(f: &Fixture, original: &str, local: &str, path: &std::path::Path) -> models::Track {
    let mut track = library::get_track(&f.s, "qq-only".into()).await.unwrap();
    track.id = local.into();
    track.source = "local".into();
    track.recording_id = original.into();
    track.provider_data["cached_from"] =
        json!({"cache_id":original,"track_id":original,"source":"fixture"});
    let row = track.clone();
    let path = path.to_string_lossy().into_owned();
    f.s.db
        .run(move |c| library::upsert(c, &row, Some(&path), None, 0, 10, None, None))
        .await
        .unwrap();
    track
}

async fn protected_entries(f: &Fixture) {
    f.collection_tracks().await;
    for name in [
        "pinned",
        "manual",
        "favorite",
        "playlist",
        "smart",
        "playing",
        "queued",
        "reading",
        "restoring",
    ] {
        let file = entry(f, name, 900, true).await;
        if ["favorite", "playlist", "playing", "queued"].contains(&name) {
            let track = alias(f, name, &format!("alias-{name}"), &file).await;
            match name {
                "favorite" => assert_eq!(
                    f.call(
                        "PUT",
                        "/api/v1/favorites/alias-favorite",
                        Some(json!({"liked":true}))
                    )
                    .await
                    .0,
                    StatusCode::OK
                ),
                "playlist" => assert_eq!(
                    f.call(
                        "POST",
                        "/api/v1/playlists",
                        Some(json!({"name":"Saved","track_ids":["alias-playlist"]}))
                    )
                    .await
                    .0,
                    StatusCode::OK
                ),
                "playing" => {
                    let mut zone = models::Zone::new(
                        "playing-zone".into(),
                        "Playing".into(),
                        "browser-local".into(),
                    );
                    zone.track = Some(track);
                    zone.status = "playing".into();
                    f.s.save_zone(zone).await.unwrap();
                }
                "queued" => {
                    let mut zone = models::Zone::new(
                        "group-zone-fixture".into(),
                        "Logical output group".into(),
                        "group-fixture".into(),
                    );
                    zone.queue.push(track);
                    f.s.save_zone(zone).await.unwrap();
                }
                _ => unreachable!(),
            }
        }
    }
    let smart = library::get_track(&f.s, "qq-live".into()).await.unwrap();
    let mut smart_track = smart;
    smart_track.id = "smart".into();
    smart_track.title = "Smart protection fixture".into();
    f.s.db
        .run(move |c| library::upsert(c, &smart_track, None, None, 0, 0, None, None))
        .await
        .unwrap();
    assert_eq!(
        f.call(
            "POST",
            "/api/v1/playlists",
            Some(json!({
                "name":"Smart","smart_query":{"source":"qqmusic","q":"Smart protection fixture"}
            }))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        f.call(
            "PUT",
            "/api/v1/cache/pinned/pin",
            Some(json!({"pinned":true}))
        )
        .await,
        (StatusCode::OK, json!({"id":"pinned","pinned":true}))
    );
    f.s.cache_active.lock().await.insert("reading".into(), 1);
    f.s.db.run(|c| {
        c.execute("UPDATE cache_entries SET manual_retained=1 WHERE id='manual'",[])?;
        c.execute("INSERT INTO file_bin(id,job_id,track_id,original_path,trash_path,storage,cache_id,status,created_at)
            VALUES('bin','restore-job','local-restoring','/fixture/source','/fixture/trash','cache','restoring','restoring',0)",[])?;
        Ok(())
    }).await.unwrap();
}

#[tokio::test]
async fn cache_capacity_evicts_in_order_and_preserves_all_protections() {
    let f = Fixture::new().await;
    protected_entries(&f).await;
    let first = entry(&f, "oldest-unplayed", 70, true).await;
    let second = entry(&f, "newer-unplayed", 60, true).await;
    let third = entry(&f, "frequently-played", 100, true).await;
    alias(&f, "oldest-unplayed", "alias-oldest", &first).await;
    let portable = f.s.cache_dir().await.join("portable/oldest-unplayed");
    std::fs::create_dir_all(&portable).unwrap();
    let exported = portable.join("audio.flac");
    std::fs::write(&exported, [0; 5]).unwrap();
    f.s.db
        .run(move |c| {
            c.execute(
                "INSERT INTO cache_exports(cache_id,path,size,status,updated_at)
            VALUES('oldest-unplayed',?1,5,'ready',0)",
                [exported.to_string_lossy()],
            )?;
            c.execute(
                "INSERT INTO track_stats(track_id,play_count,last_played_at)
            VALUES('frequently-played',4,1),('newer-unplayed',0,unixepoch()-60*86400)",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let (_, before) = f.call("GET", "/api/v1/cache", None).await;
    assert_eq!(before["used_bytes"], 125);
    for (id, reason) in [
        ("pinned", "pinned"),
        ("manual", "manual"),
        ("favorite", "favorite"),
        ("playlist", "playlist"),
        ("smart", "playlist"),
        ("playing", "playing"),
        ("queued", "queued"),
        ("reading", "active"),
        ("restoring", "active"),
    ] {
        let row = before["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap();
        assert_eq!(row["protected"], true);
        assert_eq!(row["protected_reasons"], json!([reason]), "{id}");
    }
    assert_eq!(
        f.call(
            "PATCH",
            "/api/v1/settings",
            Some(json!({"cache_limit_bytes":125,"cache_eviction_mode":"manual_only"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    for (route, body) in [
        ("/api/v1/settings", json!({"cache_limit_bytes":124})),
        ("/api/v1/cache", json!({"limit_bytes":124})),
    ] {
        let (status, error) = f.call("PATCH", route, Some(body)).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(error["error"]["code"], "cache_budget_below_usage");
    }
    for (route, body) in [("/api/v1/settings", json!({"cache_limit_bytes":0})),("/api/v1/cache", json!({"limit_bytes":0}))] {
        assert_eq!(f.call("PATCH",route,Some(body)).await.0,StatusCode::BAD_REQUEST);
    }
    let (_, cache) = f.call("GET", "/api/v1/cache", None).await;
    assert_eq!(cache["eviction"], "manual_only");
    {
        let _lock = f.s.cache_lock.lock().await;
        assert!(!media::ensure_capacity(&f.s, 1).await.unwrap());
    }
    assert!(first.exists() && portable.exists());
    assert_eq!(
        f.call(
            "PATCH",
            "/api/v1/settings",
            Some(json!({"cache_eviction_mode":"least_played"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    {
        let _lock = f.s.cache_lock.lock().await;
        assert!(media::ensure_capacity(&f.s, 15).await.unwrap());
        assert!(!first.exists() && !portable.exists());
        assert!(second.exists() && third.exists());
        assert!(media::ensure_capacity(&f.s, 16).await.unwrap());
        assert!(!second.exists() && third.exists());
        assert!(media::ensure_capacity(&f.s, 26).await.unwrap());
        assert!(!third.exists());
        assert!(!media::ensure_capacity(&f.s, 36).await.unwrap());
    }
    assert!(!f
        .s
        .db
        .read(|c| Ok(c.query_row(
            "SELECT available FROM tracks WHERE id='alias-oldest'",
            [],
            |r| r.get::<_, bool>(0)
        )?))
        .await
        .unwrap());
    let (_, after) = f.call("GET", "/api/v1/cache", None).await;
    assert_eq!(after["total"], 9);
    assert_eq!(after["used_bytes"], 90);
    assert_eq!(
        f.call(
            "PUT",
            "/api/v1/cache/pinned/pin",
            Some(json!({"pinned":false}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, after) = f.call("GET", "/api/v1/cache", None).await;
    assert_eq!(
        after["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == "pinned")
            .unwrap()["protected"],
        false
    );
}

#[tokio::test]
async fn age_first_evicts_old_unprotected_tracks_and_explains_capacity_failure() {
    let f = Fixture::new().await;
    let mut upstream = origin(&f, &["over-budget"]).await;
    protected_entries(&f).await;
    let old = entry(&f, "aged-frequent", 120, true).await;
    let recent = entry(&f, "recent-rare", 5, true).await;
    f.s.db.run(|c| {
        c.execute("INSERT INTO track_stats(track_id,play_count,last_played_at)
            VALUES('aged-frequent',99,unixepoch()-120*86400)", [])?;
        Ok(())
    }).await.unwrap();
    let (_, before) = f.call("GET", "/api/v1/cache", None).await;
    let budget = before["used_bytes"].as_u64().unwrap();
    assert_eq!(f.call("PATCH", "/api/v1/settings", Some(json!({
        "cache_limit_bytes":budget, "cache_eviction_mode":"age_then_least_played", "playback_start_mode":"download_first"
    }))).await.0, StatusCode::OK);
    {
        let _lock = f.s.cache_lock.lock().await;
        assert!(media::ensure_capacity(&f.s, 10).await.unwrap());
    }
    assert!(!old.exists() && recent.exists());
    let (_, snapshot) = f.call("GET", "/api/v1/cache", None).await;
    let entries = snapshot["entries"].as_array().unwrap();
    for id in ["manual", "pinned", "playing", "queued", "favorite", "playlist"] {
        assert!(entries.iter().any(|entry| entry["id"] == id && entry["protected"] == true), "{id}");
    }
    let protected_bytes: u64 = entries.iter().filter(|entry| entry["protected"] == true)
        .map(|entry| entry["size"].as_u64().unwrap()).sum();
    let request = launch(&f, "POST", &format!("{ZONE}/play"), Some(json!({"track_id":"over-budget"})));
    let _release = upstream.next("over-budget").await;
    let (status, error) = tokio::time::timeout(DEADLINE, request).await.unwrap().unwrap();
    assert_eq!(status, StatusCode::INSUFFICIENT_STORAGE);
    assert_eq!(error["error"]["code"], "cache_capacity_exhausted");
    let message = error["error"]["message"].as_str().unwrap();
    assert!(message.contains(&format!("受保护缓存占用 {protected_bytes} 字节")), "{message}");
    assert!(message.contains("可清理缓存 10 字节"), "{message}");
    assert!(recent.exists(), "do not delete candidates when even their combined space is insufficient");
    assert!(cached(&f, "over-budget").await.is_none());
    f.s.plugin.stop("qa-download").await;
}

#[tokio::test]
async fn preserved_queue_does_not_block_download_first_and_evicted_alias_can_replay() {
    let f = Fixture::new().await;
    let mut upstream = origin(&f, &["queue-past", "new-original"]).await;
    download_first(&f).await;
    let past = entry(&f, "queue-past", 90, true).await;
    let current = entry(&f, "queue-current", 1, true).await;
    let next = entry(&f, "queue-next", 1, true).await;
    let distant = entry(&f, "queue-distant", 30, true).await;
    let mut past_alias = alias(&f, "queue-past", "past-alias", &past).await;
    past_alias.provider_data["cached_from"]["source"] = json!("qa-download");
    let mut idle = models::Zone::new("idle-queue".into(), "Preserved queue".into(), "browser-local".into());
    idle.queue = vec![
        past_alias,
        alias(&f, "queue-current", "current-alias", &current).await,
        alias(&f, "queue-next", "next-alias", &next).await,
        alias(&f, "queue-distant", "distant-alias", &distant).await,
    ];
    idle.queue_index = 1;
    idle.track = Some(idle.queue[1].clone());
    idle.status = "paused".into();
    f.s.save_zone(idle.clone()).await.unwrap();
    let (_, state) = f.call("GET", "/api/v1/cache", None).await;
    let reasons = |id: &str| state["entries"].as_array().unwrap().iter()
        .find(|entry| entry["id"] == id).unwrap()["protected_reasons"].clone();
    assert_eq!(reasons("queue-past"), json!([]));
    assert_eq!(reasons("queue-current"), json!(["queued"]));
    assert_eq!(reasons("queue-next"), json!(["queued"]));
    assert_eq!(reasons("queue-distant"), json!([]));
    idle.status = "stopped".into();
    f.s.save_zone(idle).await.unwrap();
    let size = upstream.audio.len() as i64;
    for path in [&past, &distant] {
        std::fs::OpenOptions::new().write(true).open(path).unwrap().set_len(size as u64).unwrap();
    }
    f.s.db.run(move |db| {
        db.execute("UPDATE cache_entries SET size=?1,total_size=?1 WHERE id IN ('queue-past','queue-distant')", [size])?;
        Ok(())
    }).await.unwrap();
    assert_eq!(f.call("PATCH", "/api/v1/settings", Some(json!({ "cache_limit_bytes":2 * size + 20 }))).await.0, StatusCode::OK);

    let request = launch(&f, "POST", &format!("{ZONE}/play"), Some(json!({"track_id":"new-original"})));
    upstream.next("new-original").await.send(()).unwrap();
    let (status, zone) = tokio::time::timeout(DEADLINE, request).await.unwrap().unwrap();
    assert_eq!(status, StatusCode::OK, "{zone}");
    assert!(!past.exists() && current.exists() && next.exists() && distant.exists());
    assert!(cached(&f, "new-original").await.unwrap().1);

    let replay = launch(&f, "POST", "/api/v1/zones/idle-queue/play", Some(json!({"queue_index":0})));
    let release = upstream.next("queue-past").await;
    assert!(!replay.is_finished());
    release.send(()).unwrap();
    let (status, zone) = tokio::time::timeout(DEADLINE, replay).await.unwrap().unwrap();
    assert_eq!(status, StatusCode::OK, "{zone}");
    assert_eq!(zone["track"]["id"], "past-alias");
    assert!(cached(&f, "queue-past").await.unwrap().1);
    assert!(!distant.exists() && current.exists());
    f.s.plugin.stop("qa-download").await;
}

#[tokio::test]
async fn archive_pressure_uses_recent_listening_and_never_evicts_favorites() {
    let f = Fixture::new().await;
    protected_entries(&f).await;
    let cold = entry(&f, "archive-cold", 2, true).await;
    let hot = entry(&f, "archive-hot", 100, true).await;
    let archive = f.s.config.data.join("archive");
    assert_eq!(f.call("PATCH", "/api/v1/cache", Some(json!({
        "archive_limit_bytes":30,"portable_directory":archive,"memory_limit_bytes":1024
    }))).await.0, StatusCode::OK);
    f.s.db.run(|c| {
        c.execute("UPDATE cache_entries SET content_etag='cached' WHERE id IN ('archive-cold','archive-hot','favorite')", [])?;
        c.execute("INSERT INTO track_stats(track_id,play_count,last_played_at) VALUES('archive-cold',200,unixepoch()-100*86400)", [])?;
        c.execute("INSERT INTO play_sessions(id,zone_id,track_id,title,artist,duration,started_at,last_report_at,last_position,last_status,runtime_id,counted)
            VALUES('recent','zone-local','archive-hot','Hot','Example',120,unixepoch()*1000,unixepoch()*1000,90,'stopped','qa',1)", [])?;
        Ok(())
    }).await.unwrap();
    let _lock = f.s.cache_lock.lock().await;
    assert!(crate::cache_entries::tier_shortfall(&f.s, crate::cache_budget::Tier::Archive, 10).await.unwrap().is_some());
    assert!(cold.exists() && hot.exists());
    f.s.db.run(|c| {
        c.execute("INSERT INTO settings(key,value) VALUES('cache_eviction_mode','\"least_played\"')", [])?;
        Ok(())
    }).await.unwrap();
    assert!(crate::cache_entries::tier_shortfall(&f.s, crate::cache_budget::Tier::Archive, 10).await.unwrap().is_none());
    assert!(!cold.exists() && hot.exists());
    assert!(f.s.cache_dir().await.join("favorite").exists());
    let (stats, _) = f.call("GET", "/api/v1/cache", None).await;
    assert_eq!(stats, StatusCode::OK);
}

#[tokio::test]
async fn archive_relink_preview_and_apply_reuse_only_the_registered_hdd_audio() {
    let f = Fixture::new().await;
    f.collection_tracks().await;
    let root = f.s.config.data.join("archive");
    let status = f.call("PATCH", "/api/v1/cache", Some(json!({"archive_limit_bytes":104857600,"portable_directory":root}))).await.0;
    assert_eq!(status, StatusCode::OK);
    let root = f.s.portable_dir().await;
    let album = root.join("Albums/Artist/Record");
    std::fs::create_dir_all(&album).unwrap();
    for (id, size) in [("found", Some(10)), ("missing", None), ("changed", Some(2))] {
        let file = album.join(format!("{id}.flac"));
        if let Some(size) = size { std::fs::write(&file, vec![1;size]).unwrap(); }
        alias(&f, id, &format!("local-{id}"), &file).await;
        f.s.db.run(move |c| {
            c.execute("INSERT INTO cache_entries(id,track_id,path,format,complete,size,total_size,content_etag,last_access)
                VALUES(?1,'qq-only',?2,'flac',0,0,10,'content',0)", params![id,file.to_string_lossy()])?;
            c.execute("INSERT INTO cache_exports(cache_id,status,updated_at) VALUES(?1,'missing',0)",[id])?;
            c.execute("UPDATE tracks SET available=0 WHERE cached_from_cache_id=?1",[id])?;
            Ok(())
        }).await.unwrap();
    }
    let action = |action| f.call("POST", "/api/v1/maintenance/cache", Some(json!({"action":action})));
    let marker = root.join(crate::cache_budget::ARCHIVE_MARKER);
    std::fs::remove_file(&marker).unwrap();
    assert_eq!(action("archive_relink").await.1["online"], false);
    std::fs::write(marker, []).unwrap();
    let (_, preview) = action("archive_preview").await;
    assert_eq!(preview["found"], 1);
    assert_eq!(preview["restored"], 0);
    assert_eq!(preview["missing"], 1);
    assert_eq!(preview["conflicts"], 1);
    assert_eq!(action("archive_relink").await.1["restored"], 1);
    assert_eq!(action("archive_relink").await.1["restored"], 0);
    let track = library::get_track(&f.s, "local-found".into()).await.unwrap();
    assert!(track.available);
}

#[tokio::test]
async fn prune_previews_and_deletes_each_age_band_with_protected_totals() {
    let f = Fixture::new().await;
    protected_entries(&f).await;
    let mut files = vec![];
    for age in [40, 100, 200, 400, 800] {
        files.push(entry(&f, &format!("age-{age}"), age, true).await);
    }
    let fresh = entry(&f, "fresh", 1, true).await;
    let played = entry(&f, "recent-play", 800, true).await;
    let partial = entry(&f, "partial", 800, false).await;
    alias(&f, "recent-play", "alias-recent-play", &played).await;
    f.s.db.run(|c| { c.execute("INSERT INTO track_stats(track_id,last_played_at) VALUES('alias-recent-play',unixepoch()-86400),('fresh',1)",[])?; Ok(()) }).await.unwrap();
    let prune = "/api/v1/cache/prune";
    for invalid in [0, 36501] {
        assert_eq!(
            f.call("POST", prune, Some(json!({"older_than_days":invalid})))
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
    }
    let (_, scoped) = f
        .call(
            "POST",
            "/api/v1/auth/tokens",
            Some(json!({"name":"reader","scopes":["read"]})),
        )
        .await;
    assert_eq!(
        call(
            &f.app,
            "POST",
            prune,
            scoped["token"].as_str(),
            Some(json!({"older_than_days":30}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let days = [30, 90, 180, 365, 730];
    for (index, days) in days.iter().enumerate() {
        let n = 5 - index;
        let (status, preview) = f
            .call(
                "POST",
                prune,
                Some(json!({"older_than_days":days,"dry_run":true})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{preview}");
        assert_eq!(
            preview,
            json!({"dry_run":true,"older_than_days":days,"eligible_count":n,
            "reclaimable_bytes":n*10,"protected_count":9,"protected_bytes":90})
        );
        assert!(files.iter().all(|file| file.exists()));
    }
    let mut remaining = files.len();
    for (index, days) in days.into_iter().enumerate().rev() {
        let (status, deleted) = f
            .call("POST", prune, Some(json!({"older_than_days":days})))
            .await;
        assert_eq!(status, StatusCode::OK, "{deleted}");
        remaining -= 1;
        assert_eq!(
            deleted,
            json!({"dry_run":false,"older_than_days":days,"deleted_count":1,"freed_bytes":10,
            "protected_count":9,"used_bytes":120+remaining*10,"limit_bytes":2_u64*1024*1024*1024})
        );
        assert!(!files[index].exists());
    }
    assert!(fresh.exists() && played.exists() && partial.exists());
    let (_, after) = f
        .call("GET", "/api/v1/cache?include_partial=true", None)
        .await;
    assert_eq!(after["total"], 11);
    assert!(
        after["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == "recent-play")
            .unwrap()["last_played_at"]
            .as_i64()
            .unwrap()
            > 0
    );
}

#[test]
fn opening_an_existing_cache_adds_manual_retention_with_default_zero() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    {
        let db = db::Db::open(&path).unwrap();
        let c = db.0.lock().unwrap();
        c.execute("ALTER TABLE cache_entries DROP COLUMN manual_retained", [])
            .unwrap();
        c.pragma_update(None, "user_version", 7).unwrap();
        c.execute(
            "INSERT INTO cache_entries(id,track_id,format,last_access,path)
            VALUES('old','old','flac',1,'/fixture/old')",
            [],
        )
        .unwrap();
    }
    let db = db::Db::open(&path).unwrap();
    let c = db.0.lock().unwrap();
    assert!(!c
        .query_row(
            "SELECT manual_retained FROM cache_entries WHERE id='old'",
            [],
            |r| r.get::<_, bool>(0)
        )
        .unwrap());
}

#[tokio::test]
async fn listened_cache_uses_original_after_threshold_and_can_remove_the_copy() {
    let f = Fixture::new().await;
    let mut upstream = origin(&f, &["progressive-track"]).await;
    let manifest_path = f.s.config.plugin_dir.join("qa-download/manifest.json");
    let mut manifest: Value = serde_json::from_slice(&std::fs::read(&manifest_path).unwrap()).unwrap();
    manifest["capabilities"].as_array_mut().unwrap().push(json!("original_cache"));
    std::fs::write(manifest_path, manifest.to_string()).unwrap();

    let playback = media_request(&f, "/api/v1/media/progressive-track", None);
    let release = upstream.next("progressive-track").await;
    let response = tokio::time::timeout(DEADLINE, playback).await.unwrap().unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body().into_data_stream();
    assert_eq!(body.next().await.unwrap().unwrap().len(), FIRST_CHUNK);
    drop(body);
    drop(release);

    let (job, payload) = f.s.db.run(|c| {
        let tx = c.transaction()?;
        crate::cache_policy::heard(&tx, "progressive-track", 100., 0., 30.)?;
        let count: i64 = tx.query_row("SELECT COUNT(*) FROM jobs WHERE kind='cache_fill'", [], |row| row.get(0))?;
        assert_eq!(count, 0);
        crate::cache_policy::heard(&tx, "progressive-track", 100., 30., 0.5)?;
        crate::cache_policy::heard(&tx, "progressive-track", 100., 30.5, 1.)?;
        let row: (String, String) = tx.query_row("SELECT id,payload FROM jobs WHERE kind='cache_fill' AND cursor='progressive-track:listened'",
            [], |row| Ok((row.get(0)?,row.get(1)?)))?;
        assert_eq!(tx.execute("UPDATE jobs SET status='running' WHERE kind='cache_fill'", [])?, 1);
        tx.commit()?;
        Ok((row.0, serde_json::from_str::<Value>(&row.1)?))
    }).await.unwrap();
    assert!(cached(&f, "progressive-track").await.is_none());
    let state = f.s.clone();
    let fill = tokio::spawn(async move { media::fill_cache(&state, &job, &payload).await.unwrap() });
    upstream.next("progressive-track").await.send(()).unwrap();
    assert!(tokio::time::timeout(DEADLINE, fill).await.unwrap().unwrap());
    let (path, complete, retained) = cached(&f, "progressive-track").await.unwrap();
    assert!(complete && !retained);
    assert_eq!(std::fs::read(&path).unwrap(), upstream.audio);
    assert_eq!(upstream.purposes(), ["playback", "original"]);

    let (_, status) = f.call("GET", "/api/v1/library/tracks/progressive-track/cache", None).await;
    let cache_id = status["cache_id"].as_str().unwrap();
    let (status, _) = f.call("DELETE", &format!("/api/v1/cache/{cache_id}"), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!std::path::Path::new(&path).exists());
    assert!(library::get_track(&f.s, "progressive-track".into()).await.is_ok());
    let (_, status) = f.call("GET", "/api/v1/library/tracks/progressive-track/cache", None).await;
    assert!(status["cache_id"].is_null());
    f.s.plugin.stop("qa-download").await;
}

#[tokio::test]
async fn mixed_playback_policies_keep_streams_immediate_and_cancel_skipped_downloads() {
    let f = Fixture::new().await;
    let mut upstream = origin(&f, &["qq-first", "apple-slow", "apple-skipped", "qq-next", "apple-final"]).await;
    let apple = f.s.config.plugin_dir.join("qa-download");
    let qq = f.s.config.plugin_dir.join("qa-stream");
    std::fs::create_dir_all(&qq).unwrap();
    for file in ["provider.py", "url"] { std::fs::copy(apple.join(file), qq.join(file)).unwrap(); }
    let mut manifest: Value = serde_json::from_slice(&std::fs::read(apple.join("manifest.json")).unwrap()).unwrap();
    manifest["id"] = json!("qa-stream");
    std::fs::write(qq.join("manifest.json"), manifest.to_string()).unwrap();
    f.s.db.run(|c| {
        c.execute("UPDATE tracks SET source='qa-stream' WHERE id IN ('qq-first','qq-next')", [])?;
        for (provider, policy) in [("qa-download", "download_first"), ("qa-stream", "stream_manual")] {
            c.execute("INSERT INTO settings(key,value) VALUES(?1,?2)", params![crate::cache_policy::key(provider), json!(policy).to_string()])?;
        }
        Ok(())
    }).await.unwrap();
    let (tx, mut commands) = mpsc::channel(16);
    f.s.bridges.write().await.insert("browser-local".into(), tx);
    let sink = tokio::spawn(async move { while commands.recv().await.is_some() {} });
    let (_, queue) = f.call("PUT", &format!("{ZONE}/queue"), Some(json!({"track_ids":["qq-first","apple-slow","apple-skipped","qq-next","apple-final"]}))).await;
    assert_eq!(queue["queue"].as_array().unwrap().len(), 5);
    let (status, started) = f.call("POST", &format!("{ZONE}/play"), Some(json!({"queue_index":0}))).await;
    assert_eq!(status, StatusCode::OK, "{started}");
    assert!(started["preparing"].is_null());
    let stream = media_request(&f, "/api/v1/media/qq-first", None);
    let release_stream = upstream.next("qq-first").await;
    let first_response = tokio::time::timeout(DEADLINE, stream).await.unwrap().unwrap();
    assert_eq!(first_response.status(), StatusCode::OK);
    drop(first_response);
    drop(release_stream);

    let slow = launch(&f, "POST", &format!("{ZONE}/next"), None);
    let release_slow = upstream.next("apple-slow").await;
    let skipped = launch(&f, "POST", &format!("{ZONE}/next"), None);
    tokio::time::timeout(DEADLINE, async {
        loop {
            if f.s.zones.read().await["zone-local"].preparing.as_ref().is_some_and(|p| p.track_id == "apple-skipped") { break; }
            tokio::task::yield_now().await;
        }
    }).await.unwrap();
    let (status, streamed) = f.call("POST", &format!("{ZONE}/next"), None).await;
    assert_eq!(status, StatusCode::OK, "{streamed}");
    assert_eq!(streamed["track"]["id"], "qq-next");
    assert!(streamed["preparing"].is_null());
    for task in [slow, skipped] {
        let (status, body) = tokio::time::timeout(DEADLINE, task).await.unwrap().unwrap();
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"]["code"], "zone_preparation_superseded");
    }
    drop(release_slow);
    let final_switch = launch(&f, "POST", &format!("{ZONE}/next"), None);
    let release_final = upstream.next("apple-final").await;
    assert!(!final_switch.is_finished());
    release_final.send(()).unwrap();
    let (status, finished) = tokio::time::timeout(DEADLINE, final_switch).await.unwrap().unwrap();
    assert_eq!(status, StatusCode::OK, "{finished}");
    assert_eq!(finished["track"]["id"], "apple-final");
    assert!(cached(&f, "apple-final").await.unwrap().1);
    assert!(cached(&f, "qq-first").await.is_none());
    assert_eq!(upstream.purposes(), ["original", "original"]);
    let qq_log = std::fs::read_to_string(qq.join("requests.jsonl")).unwrap();
    assert!(qq_log.contains("playback") && !qq_log.contains("original"), "{qq_log}");
    sink.abort();
    f.s.plugin.stop("qa-stream").await;
    f.s.plugin.stop("qa-download").await;
}

#[tokio::test]
async fn embedded_bridge_cached_advance_releases_ended_track_on_format_error() {
    let f = Fixture::new().await;
    let mut upstream = origin(&f, &["next-embedded"]).await;
    download_first(&f).await;
    let request = media_request(&f, "/api/v1/media/next-embedded", None);
    upstream.next("next-embedded").await.send(()).unwrap();
    assert_eq!(request.await.unwrap().status(), StatusCode::OK);
    assert!(cached(&f, "next-embedded").await.unwrap().1);

    let first = library::get_track(&f.s, "local-shared".into()).await.unwrap();
    let mut second = library::get_track(&f.s, "next-embedded".into()).await.unwrap();
    second.sample_rate = 96000;
    second.bit_depth = 24;
    let mut old = crate::models::Zone::new("zone-local".into(), "Speaker".into(), "s3".into());
    old.queue = vec![first.clone(), second];
    old.track = Some(first);
    old.status = "playing".into();
    old.renew_playback();
    f.s.zones.write().await.insert(old.id.clone(), old.clone());
    let (tx, _rx) = mpsc::channel(4);
    f.s.bridges.write().await.insert("s3".into(), tx);
    f.s.bridge_owners.write().await.insert("s3".into(), "owner".into());
    // Simulate an old 44.1 kHz ceiling after a firmware change to 48 kHz only.
    f.s.endpoints.write().await.insert("s3".into(), json!({"id":"s3","kind":"embedded","online":true,
        "output_config":{"max_sample_rate":44100},
        "capabilities":{"embedded_pcm_v1":{"profiles":[{"rate_hz":48000,"bits":16,"channels":2}]}}}));
    let mut next = old.clone();
    assert_eq!(crate::zones::advance(&f.s, &mut next, false).await, "play");
    let mut events = f.s.events.subscribe();
    assert!(crate::zones::preparation::defer_output_switch(&f.s, &old, &next).await);
    tokio::time::timeout(DEADLINE, async {
        loop {
            let event = events.recv().await.unwrap();
            if event["type"] == "playback_error" {
                assert!(event["data"]["message"].as_str().unwrap().contains("PCM"), "{event}");
                break;
            }
        }
    }).await.unwrap();
    let zones = f.s.zones.read().await;
    let saved = &zones[&old.id];
    assert_eq!(saved.status, "paused");
    assert_eq!(saved.queue_index, 1);
    assert_eq!(saved.queue.len(), 2);
    assert!(saved.playback_id.is_none());
}
