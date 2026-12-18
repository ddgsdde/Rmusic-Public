use crate::models::Track;

use super::*;
    #[tokio::test]
    async fn discography_uses_verified_artist_and_opens_uncached_release_without_audio() {

        let f = Fixture::new().await;
        f.collection_tracks().await;
        let seed=f.s.db.run(|c|{
            let mut t=c.query_row("SELECT * FROM tracks WHERE id='qq-only'",[],Track::from_row)?;
            t.id="example:Seed01".into();t.recording_id=t.id.clone();t.source="example".into();t.artist="Singer".into();t.provider_data=json!({"artist_credits":[{"id":"Artist01","name":"Singer"}],"artist_ids":["Artist01"],"release_id":"OldAlbum"});
            crate::library::upsert(c,&t,None,None,0,0,None,None)?;Ok(t)
        }).await.unwrap();
        let artist =
            crate::artist_credits::credits(&seed.source, &seed.artist, &seed.provider_data)[0]
                .id
                .clone();
        let dir = f.s.config.plugin_dir.join("example");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("manifest.json"),json!({"id":"example","capabilities":["metadata","artist_albums_v1","album_catalog_v1","related_catalog_v1"]}).to_string()).unwrap();
        std::fs::write(dir.join("provider.py"),"import json,sys,pathlib\nfor line in sys.stdin:\n r=json.loads(line);v=json.loads(pathlib.Path(__file__).with_name('responses.json').read_text())[r['method']];print(json.dumps({'id':r['id'],'result':v}),flush=True)\n").unwrap();
        let mut song = seed.clone();
        song.id = "example:NewSong01".into();
        song.recording_id = song.id.clone();
        song.album = "New Album".into();
        song.provider_data["release_id"] = json!("NewAlbum01");
        let mut responses = json!({"artist_albums":{"source":"example","artist_id":"Artist01","anchor":seed,"page":1,"total":31,"next_page":2,"items":[{"source":"example","release_id":"NewAlbum01","title":"New Album","cover_url":"https://images.example/album.jpg"}]},"album_catalog":{"source":"example","release_id":"NewAlbum01","page":1,"items":[song]},"related_catalog":{"source":"example","matched":true,"kind":"album","anchor":song,"page":1,"collection":{"id":"NewAlbum01"},"artists":[{"id":"Artist01"}],"items":[song]}});
        let file = dir.join("responses.json");
        std::fs::write(&file, responses.to_string()).unwrap();
        let uri = format!("/api/v1/library/catalog/artist/{artist}/albums");
        let (status, data) = f.call("GET", &uri, None).await;
        assert_eq!(status, axum::http::StatusCode::OK, "{data}");
        assert_eq!(
            data["platforms"][0]["items"][0]["id"],
            "release:example:NewAlbum01"
        );
        assert!(data["platforms"][0]["items"][0]["cover_url"]
            .as_str()
            .unwrap()
            .starts_with("/api/v1/artwork/"));
        assert_eq!(data["platforms"][0]["next_page"], 2);
        assert!(crate::library::get_track(&f.s, song.id.clone())
            .await
            .is_err());
        let (status, album) = f
            .call(
                "GET",
                "/api/v1/library/catalog/album/release:example:NewAlbum01",
                None,
            )
            .await;
        assert_eq!(status, axum::http::StatusCode::OK, "{album}");
        assert_eq!(album["anchor"]["id"], song.id);
        let song_id = song.id.clone();
        assert!(!f.s.db.read(move |c| Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM tracks WHERE id=?1)",[song_id],|r|r.get::<_,bool>(0))?)).await.unwrap());
        let n =
            f.s.db
                .read(|c| {
                    Ok(c.query_row("SELECT COUNT(*) FROM cache_entries", [], |r| {
                        r.get::<_, i64>(0)
                    })?)
                })
                .await
                .unwrap();
        assert_eq!(n, 0);
        responses["artist_albums"]["artist_id"] = json!("ForeignArtist");
        std::fs::write(&file, responses.to_string()).unwrap();
        let (_, data) = f.call("GET", &(uri + "?refresh=true"), None).await;
        assert!(data["platforms"][0]["items"].as_array().unwrap().is_empty());
        assert!(data["platforms"][0]["notice"]
            .as_str()
            .unwrap()
            .contains("身份"));
        f.s.plugin.stop("example").await;
    }

#[tokio::test]
async fn legacy_artist_caption_recovers_platform_tracks_albums_and_profile() {
    let f = Fixture::new().await;
    f.collection_tracks().await;
    let legacy = f.s.db.run(|c| {
        let mut t=c.query_row("SELECT * FROM tracks WHERE id='qq-only'",[],Track::from_row)?;
        t.id="example:legacy".into();
        t.source="example".into();
        t.artist="周杰伦".into();
        t.provider_data=json!({});
        crate::library::upsert(c,&t,None,None,0,0,None,None)?;
        Ok(t)
    }).await.unwrap();
    let id = crate::artist_credits::credits(&legacy.source,&legacy.artist,&legacy.provider_data)[0].id.clone();
    let mut anchor=legacy.clone();
    anchor.provider_data=json!({"artist_credits":[{"id":"performer","name":"周杰伦"}],"artist_ids":["performer"]});
    let artist=json!({"id":"performer","name":"周杰伦"});
    let dir=f.s.config.plugin_dir.join("example");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("manifest.json"),json!({"id":"example","capabilities":["metadata","artist_profile_v1","artist_albums_v1","related_catalog_v1","artist_discography_v1"]}).to_string()).unwrap();
    std::fs::write(dir.join("responses.json"),json!({
        "related_catalog":{"source":"example","matched":true,"kind":"artist","page":1,"anchor":anchor,"artists":[artist],"collection":artist,"items":[anchor]},
        "artist_profile":{"source":"example","matched":true,"id":"performer","description":"已确认的中文简介","image_url":"https://example.test/performer.jpg"},
        "artist_albums":{"source":"example","artist_id":"performer","anchor":anchor,"page":1,"total":1,
                         "items":[{"source":"example","release_id":"record","title":"平台专辑"}]}
    }).to_string()).unwrap();
    std::fs::write(dir.join("provider.py"), r#"import json,sys,pathlib
responses=json.loads(pathlib.Path(__file__).with_name('responses.json').read_text())
for line in sys.stdin:
 r=json.loads(line)
 if r['method'] in ('related_catalog','artist_profile'):
  assert r['params']['artist_name']=='周杰伦'
  assert r['params']['track']['id']=='example:legacy'
 if r['method'] in ('related_catalog','artist_albums'):
  assert r['params']['catalog_scope']=='discography'
 print(json.dumps({'id':r['id'],'result':responses[r['method']]}),flush=True)
"#).unwrap();
    let route=format!("/api/v1/library/catalog/artist/{id}");
    let (_,detail)=f.call("GET",&route,None).await;
    assert_eq!(detail["platforms"][0]["items"][0]["id"],"example:legacy","{detail}");
    let (_,albums)=f.call("GET",&format!("{route}/albums?provider=example"),None).await;
    assert_eq!(albums["platforms"][0]["items"][0]["title"],"平台专辑","{albums}");
    let (_,profile)=f.call("GET",&format!("{route}/sources"),None).await;
    assert_eq!(profile["profile"]["description"],"已确认的中文简介","{profile}");
    let (_,artists)=f.call("GET","/api/v1/library/artists",None).await;
    let card=artists["items"].as_array().unwrap().iter().find(|artist|artist["id"]==id).unwrap();
    assert_eq!(card["image_url"],profile["profile"]["image_url"]);
    assert!(card["image_url"].as_str().is_some_and(|url|url.starts_with("/api/v1/artwork/")));
    assert_eq!(card["description"],"已确认的中文简介");
    f.s.plugin.stop("example").await;
}

#[tokio::test]
async fn portrait_for_preview_uses_verified_credit_and_collapses_concurrent_requests() {
    let f=Fixture::new().await;
    f.collection_tracks().await;
    let mut t=f.s.db.read(|c|Ok(c.query_row("SELECT * FROM tracks WHERE id='qq-only'",[],Track::from_row)?)).await.unwrap();
    t.id="example:portrait".into();
    t.source="example".into();
    t.artist="Singer".into();
    t.provider_data=json!({"artist_credits":[{"id":"Artist01","name":"Singer"}],"artist_ids":["Artist01"]});
    let id=crate::artist_credits::credits(&t.source,&t.artist,&t.provider_data)[0].id.clone();
    let dir=f.s.config.plugin_dir.join("example");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("manifest.json"),json!({"id":"example","capabilities":["artist_profile_v1"]}).to_string()).unwrap();
    std::fs::write(dir.join("provider.py"),r#"import json,sys,pathlib
for line in sys.stdin:
 r=json.loads(line)
 assert r['method']=='artist_profile' and r['params']['artist_id']=='Artist01'
 with pathlib.Path(__file__).with_name('calls').open('a') as log: log.write('1')
 print(json.dumps({'id':r['id'],'result':{'matched':True,'source':'example','id':'Artist01','image_url':'https://example.test/portrait.png'}}),flush=True)
"#).unwrap();
    let png=data_encoding::BASE64.decode(b"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aXioAAAAASUVORK5CYII=").unwrap();
    let cover=crate::artwork_files::save(&f.s,&png).await.unwrap();
    f.s.db.run(move|c|{
        crate::media_assets::register(c,"https://example.test/portrait.png")?;
        c.execute("UPDATE artwork_sources SET cover_id=?1,fetched_at=unixepoch() WHERE url='https://example.test/portrait.png'",[cover])?;
        Ok(())
    }).await.unwrap();
    let epoch=crate::provider_session::start(&f.s,"example").await.unwrap();
    crate::catalog_preview::remember(&f.s,"example",epoch,&[t.clone()]).await.unwrap();
    let cards=crate::search_catalog::artwork(&f.s,json!({"artists":[{"id":id,"image_url":null}]})).await.unwrap();
    let path=format!("/api/v1/portraits/{id}");
    assert_eq!(cards["artists"][0]["image_url"],path);
    assert!(!dir.join("calls").exists());
    let request=||f.app.clone().oneshot(Request::builder().uri(&path).header("authorization",format!("Bearer {}",f.token)).body(Body::empty()).unwrap());
    let (a,b)=tokio::join!(request(),request());
    for result in [a,b] {
        let response=result.unwrap();
        assert_eq!(response.status(),StatusCode::OK);
        assert_eq!(to_bytes(response.into_body(),1024).await.unwrap().as_ref(),png);
    }
    assert_eq!(std::fs::read_to_string(dir.join("calls")).unwrap(),"1");
    t.artist="Different".into();
    t.provider_data=json!({});
    crate::catalog_preview::remember(&f.s,"example",epoch,&[t]).await.unwrap();
    assert_eq!(request().await.unwrap().status(),StatusCode::NOT_FOUND);
    f.s.plugin.stop("example").await;
}
