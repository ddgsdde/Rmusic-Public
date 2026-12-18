use super::*;
use std::time::Duration;

fn install(f: &Fixture, id: &str, audio: &str) {
    let dir = f.s.config.plugin_dir.join(id);
    std::fs::create_dir_all(&dir).unwrap();
    let mut manifest: Value = serde_json::from_str(include_str!("../test-fixtures/mock_streaming_b/manifest.json")).unwrap();
    manifest["id"] = json!(id);
    crate::plugin_contract::validate_manifest(&manifest).unwrap();
    std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    std::fs::write(dir.join("provider.py"), include_str!("../test-fixtures/mock_streaming_b/provider.py")).unwrap();
    std::fs::write(dir.join("audio-url.txt"), audio).unwrap();
}

#[tokio::test]
async fn plugin_list_refreshes_authentication_without_waiting_for_health() {
    let f = Fixture::new().await;
    let account = f.s.config.plugin_dir.join("private");
    let public = f.s.config.plugin_dir.join("public");
    std::fs::create_dir_all(&account).unwrap();
    std::fs::create_dir_all(&public).unwrap();
    std::fs::write(public.join("manifest.json"), r#"{"id":"public","capabilities":["search"]}"#).unwrap();
    std::fs::write(account.join("manifest.json"), r#"{"id":"private","capabilities":["authenticated_catalog_v1","logout"]}"#).unwrap();
    std::fs::write(account.join("provider.py"), r#"import json, sys, time
from pathlib import Path
root = Path(__file__).parent
for line in sys.stdin:
    request = json.loads(line)
    if request["method"] == "health":
        with (root / "checks").open("a") as log:
            print("health", file=log)
        while not (root / "ready").exists():
            time.sleep(.01)
    else:
        (root / "logged-out").touch()
    logged_in = not (root / "logged-out").exists()
    result = dict(authenticated=logged_in, account_context="fixture-account" if logged_in else "anonymous")
    print(json.dumps(dict(id=request["id"], result=result)), flush=True)
"#).unwrap();
    let listing = || async {
        let (status, value) = tokio::time::timeout(Duration::from_secs(2), f.call("GET", "/api/v1/plugins", None)).await.unwrap();
        assert_eq!(status, StatusCode::OK, "{value}");
        let items = value["items"].as_array().unwrap();
        assert_eq!(items.iter().find(|item| item["id"] == "public").unwrap()["authenticated"], true);
        items.iter().find(|item| item["id"] == "private").unwrap().clone()
    };
    for _ in 0..3 { assert_eq!(listing().await["authenticated"], false); }
    std::fs::write(account.join("ready"), b"").unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while listing().await["authenticated"] != true {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.unwrap();
    assert_eq!(listing().await["account_context"], "fixture-account");
    assert_eq!(std::fs::read_to_string(account.join("checks")).unwrap().lines().count(), 1);
    assert_eq!(f.call("POST", "/api/v1/providers/private/logout", None).await.0, StatusCode::OK);
    assert_eq!(listing().await["authenticated"], false);
}

#[tokio::test]
async fn online_preview_contract_promotes_only_explicit_usage_and_joins_three_sources() {
    let f = Fixture::new().await;
    let (local_id, audio) = f.add_audio().await;
    let key = local_id.clone();
    let track = f.s.db.run(move |c| {
        let (mut track, path) = c.query_row("SELECT * FROM tracks WHERE id=?1", [&key], |r|
            Ok((crate::models::Track::from_row(r)?, r.get::<_,String>("path")?)))?;
        track.title = "Cerulean Signal".into();
        track.artist = "North Station".into();
        track.album_artist = track.artist.clone();
        track.album = "Night Flight".into();
        track.duration = 12.;
        track.disc_number = 1;
        track.track_number = 1;
        track.provider_data = json!({"identifiers":{"isrc":"us-qa1-26-12345","barcode":"036000291452"}});
        crate::library::upsert(c,&track,Some(&path),None,0,0,None,None)?;
        c.execute_batch("CREATE TABLE track_changes(action TEXT);
            CREATE TRIGGER track_insert AFTER INSERT ON tracks BEGIN INSERT INTO track_changes VALUES('insert'); END;
            CREATE TRIGGER track_update AFTER UPDATE ON tracks BEGIN INSERT INTO track_changes VALUES('update'); END;")?;
        Ok(track)
    }).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/audio", listener.local_addr().unwrap());
    let expected = audio.clone();
    let web = Router::new().route("/audio", axum::routing::get(move || {
        let audio = audio.clone();
        async move { ([(axum::http::header::ETAG, "\"studio-pcm-v1\"")], audio) }
    }));
    let server = tokio::spawn(async move { axum::serve(listener, web).await.unwrap(); });
    install(&f, "mock_streaming_b", &endpoint);
    install(&f, "qqmusic", &endpoint);
    let login = "/api/v1/providers/mock_streaming_b/login";
    assert_eq!(f.call("POST",login,Some(json!({"type":"access_key"}))).await.0, StatusCode::BAD_REQUEST);
    let (status, grant) = f.call("POST",login,Some(json!({"type":"access_key","credentials":{"key":"fixture-key"}}))).await;
    assert_eq!(status, StatusCode::OK, "{grant}");
    assert_eq!(grant["status"], "authenticated");

    let mut events = f.s.events.subscribe();
    for (path, field) in [
        ("/api/v1/providers/mock_streaming_b/search?q=Cerulean", "items"),
        ("/api/v1/providers/qqmusic/search?q=Cerulean", "items"),
        ("/api/v1/providers/mock_streaming_b/playlists", "items"),
        ("/api/v1/providers/mock_streaming_b/playlists/favorites/tracks?page=1", "items"),
        ("/api/v1/providers/mock_streaming_b/playlists/favorites/tracks?page=2", "items"),
        ("/api/v1/providers/mock_streaming_b/recommendations", "sections"),
        ("/api/v1/search?q=Cerulean", "items"),
    ] {
        let (status, response) = f.call("GET", path, None).await;
        assert_eq!(status, StatusCode::OK, "{path} {response}");
        assert!(response[field].as_array().is_some_and(|items| !items.is_empty()), "{path} {response}");
    }
    let (status, available) = f.call("POST","/api/v1/library/availability",Some(json!({
        "track_ids":[local_id,"mock_streaming_b:b-side-17","mock_streaming_b:online-only"]}))).await;
    assert_eq!(status, StatusCode::OK, "{available}");
    assert_eq!(available["items"]["mock_streaming_b:b-side-17"], "local");
    assert_eq!(available["items"]["mock_streaming_b:online-only"], "online");

    let (status, versions) = f.call("GET",&format!("/api/v1/library/tracks/{local_id}/versions"),None).await;
    assert_eq!(status, StatusCode::OK, "{versions}");
    assert_eq!(versions["total"], 3, "{versions}");
    let sources = versions["items"].as_array().unwrap().iter().map(|row| row["track"]["source"].as_str().unwrap())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(sources, ["local","mock_streaming_b","qqmusic"].into_iter().collect());

    let mutations = f.s.db.read(|c| Ok(c.query_row("SELECT COUNT(*) FROM track_changes",[],|r|r.get::<_,u32>(0))?)).await.unwrap();
    assert_eq!(mutations, 0);
    while let Ok(event) = events.try_recv() { assert_ne!(event["type"], "library", "{event}"); }

    let mut cloud = crate::catalog_preview::track(&f.s,"mock_streaming_b:b-side-17").await.unwrap().unwrap();
    cloud.title = "Alternate display name".into();
    assert_eq!(crate::catalog::prefer_queue(&f.s,vec![cloud]).await.unwrap()[0].id, local_id);
    for id in ["qqmusic:b-side-17","mock_streaming_b:b-side-17"] {
        let (status, response) = f.call("PUT",&format!("/api/v1/favorites/{id}"),Some(json!({"liked":true}))).await;
        assert_eq!(status,StatusCode::OK,"{response}");
    }
    for (kind, id) in [
        ("album", crate::auth::hash(&format!("local\0{}\0{}",track.album_artist,track.album))),
        ("artist", crate::auth::hash(&track.artist)),
    ] {
        let (status, detail) = f.call("GET",&format!("/api/v1/library/catalog/{kind}/{id}?remote=false"),None).await;
        assert_eq!(status,StatusCode::OK,"{kind} {detail}");
        let sources = detail["local"]["items"].as_array().unwrap().iter().map(|row| row["source"].as_str().unwrap())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(sources, ["local","mock_streaming_b","qqmusic"].into_iter().collect(), "{kind} {detail}");
    }

    let artist = crate::auth::hash(&track.artist);
    let links_path = format!("/api/v1/library/catalog/artist/{artist}/links");
    let (status, links) = f.call("GET",&links_path,None).await;
    assert_eq!(status, StatusCode::OK, "{links}");
    let peer = links["items"].as_array().unwrap().iter().find(|item| item["source"] == "mock_streaming_b").unwrap();
    assert_eq!(peer["basis"], "shared_recordings");
    let (status, changed) = f.call("PUT",&links_path,Some(json!({
        "other_id":peer["id"],"linked":false,"expected_revision":links["revision"],
    }))).await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    let (_, detail) = f.call("GET",&format!("/api/v1/library/catalog/artist/{artist}?remote=false"),None).await;
    assert!(detail["local"]["items"].as_array().unwrap().iter().all(|row| row["source"] != "mock_streaming_b"));

    let (status, audio_info) = f.call("GET","/api/v1/library/tracks/mock_streaming_b:online-only/audio-info",None).await;
    assert_eq!(status, StatusCode::OK, "{audio_info}");
    assert_eq!(audio_info["quality"], "studio_pcm");
    *f.s.catalog_previews.lock().await = Default::default();
    let (status, reloaded) = f.call("GET","/api/v1/library/tracks/mock_streaming_b:online-only",None).await;
    assert_eq!(status, StatusCode::OK, "{reloaded}");
    assert_eq!(reloaded["id"], "mock_streaming_b:online-only");
    let path = "/api/v1/library/tracks/mock_streaming_b:online-only/cache";
    let (status, cache) = f.call("POST",path,None).await;
    assert_eq!(status, StatusCode::OK, "{cache}");
    let job = cache["job_id"].as_str().unwrap().to_owned();
    crate::background::spawn(f.s.clone());
    tokio::time::timeout(Duration::from_secs(15),async {
        loop {
            let key = job.clone();
            let (status, error) = f.s.db.read(move|c|Ok(c.query_row("SELECT status,error FROM jobs WHERE id=?1",[key],
                |r|Ok((r.get::<_, String>(0)?,r.get::<_, Option<String>>(1)?)))?)).await.unwrap();
            if status == "completed" { break; }
            assert_ne!(status, "failed", "{error:?}");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }).await.unwrap();
    let cache_path: String = f.s.db.read(|c|Ok(c.query_row("SELECT path FROM cache_entries WHERE track_id='mock_streaming_b:online-only' AND complete=1",[],|r|r.get(0))?)).await.unwrap();
    assert_eq!(std::fs::read(cache_path).unwrap(), expected);
    let (_, owned) = f.call("GET","/api/v1/library/tracks?storage=cache",None).await;
    assert_eq!(owned["total"], 1, "{owned}");
    f.s.plugin.stop_all().await;
    server.abort();
}

#[tokio::test]
async fn track_snapshot_completes_while_writer_slot_is_busy() {
    let f = Fixture::new().await;
    let (id, _) = f.add_audio().await;
    let (held_tx, held_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let db = f.s.db.clone();
    let writer = tokio::spawn(async move {
        db.run(move |_| {
            held_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(5))?;
            Ok(())
        }).await.unwrap();
    });
    held_rx.await.unwrap();
    let read = tokio::time::timeout(Duration::from_secs(1), crate::library::get_track(&f.s,id.clone())).await;
    release_tx.send(()).unwrap();
    writer.await.unwrap();
    assert_eq!(read.unwrap().unwrap().id, id);
}

#[tokio::test]
async fn provider_contract_migration_is_idempotent_and_preserves_playback_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let db = crate::db::Db::open(&path).unwrap();
    db.run(|c| {
        c.pragma_update(None, "user_version", 0)?;
        c.execute("DELETE FROM settings WHERE key='provider_contract_v1'", [])?;
        c.execute("INSERT INTO tracks(id,title,artist,album,album_artist,format,created_at,source,recording_id,cover_url,provider_data)
            VALUES('historical:file','Legacy Title','Artist','Album','Artist','flac',0,'qqmusic','keep-playback-id','http://y.gtimg.cn/music/photo_new/cover.jpg',?1)",
            [json!({"album_mid":"old","release_id":"normalized","artist_mids":["artist-1"],
                "qqmusic_metadata":{"matched":true,"source":"qqmusic","mid":"Song123"},
                "qq_replay_gain":{"reference_lufs":-18,"gain_db":-2,"sample_peak":0.9},
                "identifiers":{"isrc":"us-qa1-26-12345"}}).to_string()])?;
        Ok(())
    }).await.unwrap();
    drop(db);
    for _ in 0..2 {
        let db = crate::db::Db::open(&path).unwrap();
        let (track, count): (crate::models::Track, u32) = db.read(|c| Ok((
            c.query_row("SELECT * FROM tracks WHERE id='historical:file'", [], crate::models::Track::from_row)?,
            c.query_row("SELECT COUNT(*) FROM music_entities WHERE namespace='isrc' AND external_id='USQA12612345'",[],|row|row.get(0))?,
        ))).await.unwrap();
        assert_eq!(track.recording_id, "keep-playback-id");
        assert_eq!(track.provider_data["release_id"], "normalized");
        assert_eq!(track.provider_data["artist_ids"], json!(["artist-1"]));
        assert_eq!(track.provider_data["provider_metadata"]["track"]["id"], "qqmusic:Song123");
        assert_eq!(track.provider_data["provider_replay_gain"]["excluded_quality"], "HIRES");
        assert_eq!(track.integrated_lufs, Some(-16.));
        for old in ["album_mid","artist_mids","qqmusic_metadata","qq_replay_gain"] {
            assert!(track.provider_data.get(old).is_none());
        }
        assert_eq!(count, 1);
    }
}

#[tokio::test]
async fn committed_job_wakes_an_idle_worker() {
    let f = Fixture::new().await;
    crate::background::spawn(f.s.clone());
    tokio::time::sleep(Duration::from_millis(200)).await;
    let id = crate::background::enqueue(&f.s, "identity_index", "isolated-wake", json!({}), 0).await.unwrap();
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let key = id.clone();
            let state = f.s.db.read(move |c|Ok(c.query_row("SELECT status FROM jobs WHERE id=?1",[key],
                |r|r.get::<_,String>(0))?)).await.unwrap();
            if state == "completed" { break; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.unwrap();
}
