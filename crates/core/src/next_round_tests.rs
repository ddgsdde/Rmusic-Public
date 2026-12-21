use super::*;

#[tokio::test]
async fn artist_detail_uses_the_saved_library_portrait_and_biography_without_catalog() {
    let f=Fixture::new().await;
    f.collection_tracks().await;
    let (_,artists)=f.call("GET","/api/v1/library/artists?limit=50",None).await;
    let artist=artists["items"][0]["id"].as_str().unwrap().to_owned();
    let id=artist.clone();
    f.s.db.run(move|c| {
        c.execute("INSERT INTO artist_metadata(artist_id,data) VALUES(?1,?2) ON CONFLICT(artist_id) DO UPDATE SET data=excluded.data",
            rusqlite::params![id,json!({"_resolved":{"image_url":"/api/v1/artwork/persisted","description":"已有简介"}}).to_string()])?;
        Ok(())
    }).await.unwrap();
    let route=format!("/api/v1/library/catalog/artist/{artist}?artist_view=true&remote=false");
    let (status,page)=f.call("GET",&route,None).await;
    assert_eq!(status,StatusCode::OK,"{page}");
    assert_eq!(page["profile"]["image_url"],"/api/v1/artwork/persisted");
    assert_eq!(page["profile"]["description"],"已有简介");
    f.call("PATCH",&format!("/api/v1/library/catalog/artist/{artist}/profile"),Some(json!({"expected_revision":0,"fields":{"image_url":""}}))).await;
    let (_,page)=f.call("GET",&route,None).await;
    assert_eq!(page["profile"]["image_url"],"");
}

#[tokio::test]
async fn verified_legacy_credits_share_an_artist_page_and_restore_the_home_album_artist() {
    let f=Fixture::new().await;
    f.collection_tracks().await;
    let legacy=crate::auth::hash("Valerie Broussard");
    let canonical=crate::auth::hash(concat!("artist\0example\0","1433752750"));
    let before=legacy.clone();
    let mut song=f.s.db.run(move|c| {
        let mut song=c.query_row("SELECT * FROM tracks WHERE id='qq-only'",[],models::Track::from_row)?;
        song.id="example:sideways".into();
        song.source="example".into();
        song.title="Sideways".into();
        song.artist="ILLENIUM, Valerie Broussard & Nurko".into();
        song.album="Fallen Embers".into();
        song.album_artist.clear();
        let credits=json!([{"id":"main","name":"ILLENIUM"},{"id":"1433752750","name":"Valerie Broussard"},{"id":"guest","name":"Nurko"}]);
        song.provider_data=json!({"release_id":"fallen","artist_credits":[],"artist_ids":[]});
        crate::library::upsert(c,&song,None,None,0,0,None,None)?;
        let metadata=json!({"matched":true,"source":"example","artists":credits,
            "track":{"id":song.id,"artist":song.artist,"album":song.album,"album_artist":"ILLENIUM","provider_data":{"release_id":"fallen"}}});
        c.execute("UPDATE tracks SET album_artist='ILLENIUM',provider_data=json_set(provider_data,'$.provider_metadata',json(?1)) WHERE id=?2",
            rusqlite::params![metadata.to_string(),song.id])?;
        c.execute("INSERT INTO cache_entries(id,track_id,format,size,total_size,complete,last_access,path)
            VALUES('sideways-cache','example:sideways','alac',4,4,1,0,'/sideways.m4a')",[])?;
        c.execute("INSERT INTO catalog_profiles(kind,entity_id,manual) VALUES('artist',?1,'{\"description\":\"手工保存的简介\"}')",[&before])?;
        let old:String=c.query_row("SELECT artist_id FROM track_artists WHERE track_id='example:sideways' AND position=1",[],|r|r.get(0))?;
        assert_eq!(old,before);
        Ok(song)
    }).await.unwrap();
    let (_,linked)=f.call("POST","/api/v1/library/links",Some(json!({"track_id":"example:sideways","artist":"Valerie Broussard","album":"Fallen Embers","resolve_credits":true}))).await;
    assert_eq!(linked["artists"][1]["id"],canonical);
    let expected=canonical.clone();
    f.s.db.run(move|c| {
        let new:String=c.query_row("SELECT artist_id FROM track_artists WHERE track_id='example:sideways' AND position=1",[],|r|r.get(0))?;
        assert_eq!(new,expected);
        song.artist="ILLENIUM / Valerie Broussard / Nurko".into();
        crate::library::upsert(c,&song,None,None,0,0,None,None)?;
        let refreshed:String=c.query_row("SELECT artist_id FROM track_artists WHERE track_id='example:sideways' AND position=1",[],|r|r.get(0))?;
        assert_eq!(refreshed,expected,"a subsequent sparse catalog page must retain verified performer IDs");
        Ok(())
    }).await.unwrap();
    for artist in [&legacy,&canonical] {
        let (status,detail)=f.call("GET",&format!("/api/v1/library/catalog/artist/{artist}?artist_view=true&remote=false"),None).await;
        assert_eq!(status,StatusCode::OK,"{detail}");
        assert_eq!(detail["id"],canonical);
        assert_eq!(detail["local"]["items"][0]["id"],"example:sideways");
        let (_,profile)=f.call("GET",&format!("/api/v1/library/catalog/artist/{artist}/profile"),None).await;
        assert_eq!(profile["profile"]["description"],"手工保存的简介");
    }
    let (_,home)=f.call("GET","/api/v1/library/home?storage=owned&sections=albums",None).await;
    let album=home["albums"].as_array().unwrap().iter().find(|item|item["title"]=="Fallen Embers").unwrap();
    assert_eq!(album["artist"],"ILLENIUM");
    let (_,artists)=f.call("POST","/api/v1/library/links",Some(json!({"track_id":"example:sideways","artist":"Valerie Broussard","album":"Fallen Embers"}))).await;
    assert_eq!(artists["artists"][1]["id"],canonical);
    assert_eq!(artists["artists"].as_array().unwrap().len(),3);
}

#[tokio::test]
async fn online_album_preview_shows_owned_tracks_from_verified_release_without_importing() {
    let f=Fixture::new().await;
    f.collection_tracks().await;
    let preview=f.s.db.run(|c| {
        let mut local=c.query_row("SELECT * FROM tracks WHERE id='local-shared'",[],models::Track::from_row)?;
        local.provider_data=json!({"identifiers":{"barcode":"00012345678905"}});
        crate::music_identity::index(c,&local,None)?;
        let mut preview=local;
        preview.id="example:online".into();preview.source="example".into();
        preview.provider_data["release_id"]=json!("album");
        Ok(preview)
    }).await.unwrap();
    let dir=f.s.config.plugin_dir.join("example");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("manifest.json"),json!({"id":"example","capabilities":["metadata","related_catalog_v1"]}).to_string()).unwrap();
    std::fs::write(dir.join("album.json"),json!({"matched":true,"source":"example","kind":"album","page":1,
        "collection":{"id":"album","name":"夜航"},"artists":[],"anchor":preview,"items":[preview],"total":1}).to_string()).unwrap();
    std::fs::write(dir.join("provider.py"),r#"import json,sys,pathlib
album=json.loads(pathlib.Path(__file__).with_name('album.json').read_text())
for line in sys.stdin:
    r=json.loads(line)
    print(json.dumps({'id':r['id'],'result':album}),flush=True)
"#).unwrap();
    let mut sparse=preview.clone();
    sparse.id="example:earlier-preview".into();sparse.track_number=0;sparse.title="另一首同专辑曲目".into();
    sparse.provider_data["identifiers"]=json!({});
    let mut without_barcode=preview.clone();
    without_barcode.id="example:matches-by-track".into();without_barcode.provider_data=json!({"release_id":"untagged-edition"});
    crate::catalog_preview::remember(&f.s,"example",0,&[sparse,without_barcode,preview]).await.unwrap();
    let path="/api/v1/library/catalog/album/release:example:album?owned_only=true&remote=false";
    let(status,detail)=f.call("GET",path,None).await;
    assert_eq!(status,StatusCode::OK,"{detail}");
    assert_eq!(detail["local"]["total"],1);
    assert_eq!(detail["local"]["items"][0]["id"],"local-shared");
    assert_eq!(detail["local"]["items"][0]["provider_data"]["catalog_location"],"local");
    let (_,legacy)=f.call("GET","/api/v1/library/catalog/album/release:example:untagged-edition?owned_only=true&remote=false",None).await;
    assert_eq!(legacy["local"]["items"][0]["id"],"local-shared","{legacy}");
    for sort in ["default","title"] {
        let (_,combined)=f.call("GET",&format!("{}&platform_sort={sort}",path.replace("remote=false","remote=true")),None).await;
        assert_eq!(combined["local"]["items"][0]["id"],"local-shared");
        assert_eq!(combined["platforms"][0]["items"][0]["id"],"example:online","{combined}");
    }
    f.s.db.run(|c| {
        let saved=c.query_row("SELECT COUNT(*) FROM tracks WHERE id='example:online'",[],|r|r.get::<_,i64>(0))?;
        assert_eq!(saved,0);
        c.execute("UPDATE tracks SET available=0 WHERE id='local-shared'",[])?;
        Ok(())
    }).await.unwrap();
    let (_,detail)=f.call("GET",path,None).await;
    assert_eq!(detail["local"]["total"],0);
}

#[tokio::test]
async fn selected_public_lyrics_use_anonymous_worker_and_fall_back_to_the_original() {
    let f=Fixture::new().await;
    let (track,_)=f.add_audio().await;
    let track_id=track.clone();
    f.s.db.run(move|c|{
        c.execute("UPDATE tracks SET provider_data=json_set(provider_data,'$.identifiers.isrc','USSM12100474') WHERE id=?1",[track_id])?;
        Ok(())
    }).await.unwrap();
    let dir=f.s.config.plugin_dir.join("public-caption");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("manifest.json"),json!({"id":"public-caption","capabilities":["lyric_lookup_v1"]}).to_string()).unwrap();
    std::fs::write(dir.join("provider.py"),r#"import json,os,sys
for line in sys.stdin:
 r=json.loads(line)
 assert os.getenv('RMUSIC_PROVIDER_ANONYMOUS')=='1'
 assert r['method']=='lyric_lookup'
 assert r['params']['track']['title']=='夜航'
 assert r['params']['track']['provider_data']['identifiers']['isrc']=='USSM12100474'
 print(json.dumps({'id':r['id'],'result':{'format':'lrc','text':'[00:00]Selected public lyrics'}}),flush=True)
"#).unwrap();
    f.s.db.run(|c|{c.execute("INSERT INTO plugins(id,enabled,version) VALUES('public-caption',0,'1')",[])?;Ok(())}).await.unwrap();
    let path=format!("/api/v1/library/tracks/{track}/lyrics");
    let(_,original)=f.call("GET",&path,None).await;
    assert_eq!(original["source"],"local");
    let(_,selected)=f.call("GET",&format!("{path}?source=public-caption"),None).await;
    assert_eq!(selected["source"],"public-caption","{selected}");
    assert_eq!(selected["preferred_source"],"public-caption");
    let settings="/api/v1/settings";
    let (status,_)=f.call("PATCH",settings,Some(json!({"default_lyric_source":"missing"}))).await;
    assert_eq!(status,StatusCode::BAD_REQUEST);
    let (status,saved)=f.call("PATCH",settings,Some(json!({"default_lyric_source":"public-caption"}))).await;
    assert_eq!(status,StatusCode::OK,"{saved}");
    let (_,settings_value)=f.call("GET",settings,None).await;
    assert_eq!(settings_value["default_lyric_source"],"public-caption");
    let (status,inherited)=f.call("GET",&path,None).await;
    assert_eq!(status,StatusCode::OK,"{inherited}");
    assert_eq!(inherited,selected);
    let (status,source_override)=f.call("GET",&format!("{path}?source=%40original"),None).await;
    assert_eq!(status,StatusCode::OK,"{source_override}");
    assert_eq!(source_override,original);
    let(_,fallback)=f.call("GET",&format!("{path}?source=missing"),None).await;
    assert_eq!(fallback["preferred_source"],"missing");
    assert_eq!(fallback["text"],original["text"]);
    let (status,_)=f.call("PATCH",settings,Some(json!({"default_lyric_source":null}))).await;
    assert_eq!(status,StatusCode::OK);
    let (_,reset)=f.call("GET",&path,None).await;
    assert_eq!(reset,original);

    f.s.db.run(move |c| {
        c.execute("UPDATE plugins SET enabled=1 WHERE id='public-caption'",[])?;
        c.execute("UPDATE tracks SET lyrics=NULL,provider_data=json_set(provider_data,'$.cached_from.source','missing-origin') WHERE id=?1",[track])?;
        Ok(())
    }).await.unwrap();
    let (status, found) = f.call("GET", &format!("{path}?source=missing"), None).await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(found["source"], "public-caption");
    assert_eq!(found["preferred_source"], "missing");
    assert_eq!(found["fallback_reason"], "unavailable");
    let (_, only_original) = f.call("GET", &format!("{path}?source=%40original"), None).await;
    assert_ne!(only_original["source"], "public-caption");
}

#[tokio::test]
async fn metadata_backfill_only_requeues_owned_albums_and_works_with_periodic_scraping_off() {
    let f=Fixture::new().await;
    f.collection_tracks().await;
    let (status,job)=f.call("POST","/api/v1/library/metadata/backfill",None).await;
    assert_eq!(status,StatusCode::OK,"{job}");
    assert_eq!(job["albums_queued"],2);
    let job_id=job["job_id"].as_str().unwrap().to_owned();
    f.s.db.read(move|c| {
        let queued=c.query_row("SELECT COUNT(*) FROM tracks t JOIN metadata_queue m ON m.album_id=t.album_id
            WHERE t.source<>'local' AND json_extract(m.metadata,'$.backfill')=1",[],|r|r.get::<_,i64>(0))?;
        assert_eq!(queued,0);
        let manual=c.query_row("SELECT payload->>'manual' FROM jobs WHERE id=?1",[job_id],|r|r.get::<_,bool>(0))?;
        assert!(manual);
        Ok(())
    }).await.unwrap();
}

#[tokio::test]
async fn artwork_check_and_refresh_ignore_the_retired_fixed_budget() {
    let f = Fixture::new().await;
    let bytes=data_encoding::BASE64.decode(b"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aXioAAAAASUVORK5CYII=").unwrap();
    let cover = crate::artwork_files::save(&f.s, &bytes).await.unwrap();
    let file = f.s.config.data.join("covers").join(&cover);
    let key =
        f.s.db
            .run(move |c| {
                let url = crate::media_assets::register(c, "https://example.test/picture.png")?;
                let id = url.rsplit('/').next().unwrap().to_owned();
                c.execute(
                    "UPDATE artwork_sources SET cover_id=?1 WHERE id=?2",
                    rusqlite::params![cover, id],
                )?;
                Ok(id)
            })
            .await
            .unwrap();
    f.s.db.run(|c| {
        c.execute("INSERT INTO settings(key,value) VALUES('artwork_limit_bytes','1')", [])?;
        Ok(())
    }).await.unwrap();
    crate::artwork_files::save(&f.s, b"\xff\xd8\xff\xe0\xff\xd9").await.unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    let (_, status) = f.call("GET", "/api/v1/artwork-cache?limit=1", None).await;
    assert_eq!(status["file_count"], 2);
    assert!(status.get("limit_bytes").is_none());
    assert_eq!(status["storage_low"], false);
    assert_eq!(status["items"][0]["id"], key);
    std::fs::write(&file, b"damaged-fixture").unwrap();
    let (_, job) = f
        .call("POST", "/api/v1/artwork-cache/check", Some(json!({})))
        .await;
    let id = job["id"].as_str().unwrap().to_owned();
    let j = id.clone();
    f.s.db
        .run(move |c| {
            c.execute("UPDATE jobs SET status='running' WHERE id=?1", [j])?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(
        crate::artwork_maintenance::run(&f.s, &id, "artwork_check", &json!({}))
            .await
            .unwrap()
    );
    let (_, status) = f
        .call("GET", "/api/v1/artwork-cache?failed=true", None)
        .await;
    assert_eq!(status["total"], 1);
    assert_eq!(status["items"][0]["state"], "corrupt");
    assert_eq!(
        std::fs::read(file).unwrap(),
        b"damaged-fixture",
        "inspection must not fetch or delete"
    );
    let restarted = AppState::new(f.s.db.clone(), f.s.config.clone(), String::new())
        .await
        .unwrap();
    assert!(crate::artwork_files::save(&restarted, &bytes).await.is_ok());
}
#[tokio::test]
async fn identity_preview_restore_and_quality_do_not_rewrite_files_or_playlists() {
    let f = Fixture::new().await;
    f.collection_tracks().await;
    let path = "/api/v1/library/tracks/local-shared/identity";
    let assertion = json!({"kind":"recording","namespace":"manual","external_id":"confirmed","title":"录音","role":"recording"});
    let edit = json!({"expected_revision":0,"assertions":[assertion]});
    let (status, preview) = f
        .call("POST", &(path.to_owned() + "/preview"), Some(edit.clone()))
        .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["preview_only"], true);
    assert_eq!(preview["resolution"]["recording"]["resolved"], true);
    let (_, old) = f.call("GET", path, None).await;
    assert_eq!(old["revision"], 0);
    assert_eq!(f.call("PUT", path, Some(edit)).await.0, StatusCode::OK);
    assert_eq!(
        f.call(
            "PUT",
            path,
            Some(json!({"expected_revision":1,"assertions":[]}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let (status, value) = f
        .call(
            "POST",
            &(path.to_owned() + "/restore"),
            Some(json!({"expected_revision":2,"revision":1})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(value["revision"], 3);
    assert!(value["entities"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v["basis"] == "manual"));
    assert_eq!(
        f.call(
            "POST",
            &(path.to_owned() + "/restore"),
            Some(json!({"expected_revision":2,"revision":1}))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let (_, versions) = f
        .call("GET", "/api/v1/library/tracks/local-shared/versions", None)
        .await;
    assert_eq!(
        versions["items"][0]["quality_evidence"]["output_requires_live_report"],
        true
    );
}
#[tokio::test]
async fn catalog_scrape_defaults_off_and_unchanged_profiles_keep_their_update_time() {
    let f = Fixture::new().await;
    f.collection_tracks().await;
    let (_, settings) = f.call("GET", "/api/v1/settings", None).await;
    assert_eq!(settings["catalog_scrape_enabled"], false);
    assert_eq!(settings["catalog_scrape_concurrency"], 1);
    crate::catalog_scrape::schedule(&f.s).await.unwrap();
    assert_eq!(
        f.s.db
            .read(|c| Ok(c.query_row(
                "SELECT COUNT(*) FROM jobs WHERE kind='catalog_scrape'",
                [],
                |r| r.get::<_, i64>(0)
            )?))
            .await
            .unwrap(),
        0
    );
    crate::catalog_cache::save(
        &f.s,
        "artist",
        "sample",
        json!({"name":"Sample","description":"Original"}),
    )
    .await
    .unwrap();
    f.s.db
        .run(|c| {
            c.execute(
                "UPDATE catalog_profiles SET updated_at=123 WHERE entity_id='sample'",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    crate::catalog_cache::save(
        &f.s,
        "artist",
        "sample",
        json!({"name":"Sample","description":"Original"}),
    )
    .await
    .unwrap();
    assert_eq!(
        crate::catalog_cache::profile(&f.s, "artist", "sample")
            .await
            .unwrap()["updated_at"],
        123
    );
    assert_eq!(
        f.call(
            "PATCH",
            "/api/v1/settings",
            Some(json!({"catalog_scrape_enabled":true,"catalog_scrape_concurrency":2}))
        )
        .await
        .0,
        StatusCode::OK
    );
    f.s.zones.write().await.get_mut("zone-local").unwrap().status = "playing".into();
    crate::catalog_scrape::schedule(&f.s).await.unwrap();
    let scheduled = f.s.db.read(|c| Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM jobs WHERE kind='catalog_scrape')",
        [],
        |row| row.get::<_, bool>(0),
    )?)).await.unwrap();
    assert!(scheduled);
    crate::catalog_scrape::schedule(&f.s).await.unwrap();
    let count =
        f.s.db
            .read(|c| {
                Ok(c.query_row(
                    "SELECT COUNT(*) FROM jobs WHERE kind='catalog_scrape'",
                    [],
                    |r| r.get::<_, i64>(0),
                )?)
            })
            .await
            .unwrap();
    assert_eq!(count, 1);
    crate::background::spawn(f.s.clone());
    tokio::time::timeout(std::time::Duration::from_secs(8), async {
        loop {
            let processed = f.s.db.read(|c| Ok(c.query_row(
                "SELECT processed FROM jobs WHERE kind='catalog_scrape'", [], |row| row.get::<_, i64>(0),
            )?)).await.unwrap();
            if processed > 0 { break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }).await.expect("artist and album metadata make progress while the zone plays");
    assert_eq!(f.s.zones.read().await["zone-local"].status,"playing");
}

#[tokio::test]
async fn catalog_scrape_does_not_recursively_crawl_browsed_platform_entries() {
    let f = Fixture::new().await;
    f.collection_tracks().await;
    let before = crate::catalog_scrape::due(&f.s, 1000).await.unwrap();
    f.s.db.run(|c|{let mut track=c.query_row("SELECT * FROM tracks WHERE id='qq-only'",[],models::Track::from_row)?;track.id="qqmusic:HiddenDirectory".into();track.title="Hidden".into();track.artist="Uncollected Artist".into();track.album_artist=track.artist.clone();track.album="Uncollected Album".into();track.provider_data=json!({"catalog_browse_only":true,"artist_credits":[{"id":"hidden-artist","name":"Uncollected Artist"}],"release_id":"hidden-album"});crate::library::upsert(c,&track,None,None,0,0,None,None)?;Ok(())}).await.unwrap();
    let after = crate::catalog_scrape::due(&f.s, 1000).await.unwrap();
    assert_eq!(
        before, after,
        "background scraping must stay within the collected library"
    );
    f.s.db.run(|c| {
        c.execute("UPDATE tracks SET catalog_browse_only=0 WHERE id='qqmusic:HiddenDirectory'",[])?;
        Ok(())
    }).await.unwrap();
    let collected = crate::catalog_scrape::due(&f.s, 1000).await.unwrap();
    let artist = crate::auth::hash(concat!("artist\0qqmusic\0","hidden-artist"));
    assert!(collected.contains(&("artist".into(),artist)));
    assert!(!collected.contains(&("album".into(),"release:qqmusic:hidden-album".into())));
}

#[tokio::test]
async fn persistent_catalog_pages_are_checked_by_age_without_touching_timestamps() {
    let f = Fixture::new().await;
    let key = "catalog:example:album:Confirmed".to_string();
    crate::catalog_cache::save_page(&f.s, key.clone(), 1, &json!({"items":[]}), false)
        .await
        .unwrap();
    assert!(crate::catalog_cache::page_fresh(&f.s, key.clone(), 1)
        .await
        .unwrap());
    f.s.db
        .run(|c| {
            c.execute("UPDATE catalog_pages SET updated_at=123", [])?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(!crate::catalog_cache::page_fresh(&f.s, key.clone(), 1)
        .await
        .unwrap());
    assert!(
        crate::catalog_cache::load_page(&f.s, key.clone(), 1)
            .await
            .unwrap()
            .is_some(),
        "stale data remains durable for offline fallback"
    );
    assert_eq!(
        f.s.db
            .read(|c| Ok(
                c.query_row("SELECT updated_at FROM catalog_pages", [], |r| r
                    .get::<_, i64>(0))?
            ))
            .await
            .unwrap(),
        123
    );
}

#[tokio::test]
async fn catalog_artist_profile_reuses_saved_alias_data_and_keeps_account_epochs_separate() {
    let f = Fixture::new().await;
    let old_key = "artist-profile:qqmusic:known:qqmusic:original:3".to_owned();
    crate::catalog_cache::save_page(&f.s, old_key, 1, &json!({"description":"已保存的简介"}), false).await.unwrap();
    let linked = ["other".to_owned(), "known".to_owned()];
    let (profile, fresh) = crate::artist_profiles::cached_profile(&f.s, "qqmusic", &linked, ":3").await.unwrap().unwrap();
    assert!(fresh);
    assert_eq!(profile["description"], "已保存的简介");
    assert!(crate::artist_profiles::cached_profile(&f.s, "qqmusic", &linked, ":4").await.unwrap().is_none());
    f.s.db.run(|c| {
        c.execute("UPDATE catalog_pages SET updated_at=123", [])?;
        Ok(())
    }).await.unwrap();
    let (profile, fresh) = crate::artist_profiles::cached_profile(&f.s, "qqmusic", &linked, ":3").await.unwrap().unwrap();
    assert!(!fresh);
    assert_eq!(profile["description"], "已保存的简介");
}

#[tokio::test]
async fn automatic_lyrics_prefer_real_timing_but_keep_manual_plain_text() {
    let f = Fixture::new().await;
    let (track, _) = f.add_audio().await;
    for (id, result) in [
        ("plain-caption", json!({"format":"plain","text":"no clock","timing_source":"line"})),
        ("timed-caption", json!({"format":"lrc","text":"[00:01]One\n[00:03]Two"})),
    ] {
        let dir = f.s.config.plugin_dir.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("manifest.json"), json!({"id":id,"capabilities":["lyric_lookup_v1"]}).to_string()).unwrap();
        std::fs::write(dir.join("provider.py"), format!(r#"import json,sys
for line in sys.stdin:
 print(json.dumps({{'id':json.loads(line)['id'],'result':{result}}}),flush=True)
"#)).unwrap();
        f.s.db.run(move |c| {
            c.execute("INSERT INTO plugins(id,enabled,version) VALUES(?1,1,'1')",[id])?;
            Ok(())
        }).await.unwrap();
    }
    let path = format!("/api/v1/library/tracks/{track}/lyrics");
    assert_eq!(f.call("PATCH","/api/v1/settings",Some(json!({"default_lyric_source":"plain-caption"}))).await.0,StatusCode::OK);
    let (_, original) = f.call("GET",&path,None).await;
    assert_eq!(original["source"],"local","{original}");
    let (_, manual) = f.call("GET",&format!("{path}?source=plain-caption"),None).await;
    assert_eq!(manual["text"],"no clock");
    assert!(manual.get("timing_source").is_none());
    f.s.db.run(move |c| {
        c.execute("UPDATE tracks SET lyrics='also plain' WHERE id=?1",[track])?;
        Ok(())
    }).await.unwrap();
    let (_, alternate) = f.call("GET",&path,None).await;
    assert_eq!(alternate["source"],"timed-caption","{alternate}");
    assert_eq!(alternate["preferred_source"],"plain-caption");
    assert_eq!(alternate["text"],"[00:01]One\n[00:03]Two");
}

#[tokio::test]
async fn slow_default_lyrics_do_not_block_synced_local_text_and_finish_in_cache() {
    let f = Fixture::new().await;
    let (track, _) = f.add_audio().await;
    let dir = f.s.config.plugin_dir.join("slow-captions");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("manifest.json"), json!({
        "id":"slow-captions","capabilities":["lyric_lookup_v1","isolated_lyrics_v1"]
    }).to_string()).unwrap();
    std::fs::write(dir.join("provider.py"),r#"import json,os,sys,time
for line in sys.stdin:
 assert os.getenv("RMUSIC_PROVIDER_ANONYMOUS")=="1"
 time.sleep(2)
 print(json.dumps({"id":json.loads(line)["id"],"result":{"format":"lrc","text":"[00:01]From cache"}}),flush=True)
"#).unwrap();
    f.s.db.run(|c| {
        c.execute("INSERT INTO plugins(id,enabled,version) VALUES('slow-captions',1,'1')",[])?;
        Ok(())
    }).await.unwrap();
    let path = format!("/api/v1/library/tracks/{track}/lyrics");
    assert_eq!(f.call("PATCH","/api/v1/settings",Some(json!({"default_lyric_source":"slow-captions"}))).await.0,StatusCode::OK);
    let read = || tokio::time::timeout(std::time::Duration::from_secs(1), f.call("GET",&path,None));
    let mut events = f.s.events.subscribe();
    let (_, immediate) = read().await.expect("must not wait for the slow provider");
    assert_eq!(immediate["source"],"local");
    let cached_path = format!("{path}?cached_only=true");
    let (_, first) = f.call("GET",&cached_path,None).await;
    assert_eq!(first["source"],"local");
    let data = tokio::time::timeout(std::time::Duration::from_secs(5),async {
        loop {
            let event = events.recv().await.unwrap();
            if event["type"] == "lyric_available" { break event["data"].clone(); }
        }
    }).await.expect("late result must notify the player");
    assert_eq!(data,json!({"track_id":track}));
    let (_, upgrade) = f.call("GET",&cached_path,None).await;
    assert_eq!(upgrade["source"],"slow-captions","{upgrade}");
    let (_, pinned) = f.call("GET",&format!("{cached_path}&source=%40original"),None).await;
    assert_eq!(pinned["source"],"local");
    assert!(!matches!(events.try_recv(),Ok(event) if event["type"]=="lyric_available"));
    let (_, cached) = read().await.unwrap();
    assert_eq!(cached["text"],"[00:01]From cache","{cached}");
}
