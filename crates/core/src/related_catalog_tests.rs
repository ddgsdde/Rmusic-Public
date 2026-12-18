use super::*;

#[tokio::test]
async fn artist_pages_reuse_the_platform_credit_when_the_display_name_is_localized() {
    let f = Fixture::new().await;
    f.collection_tracks().await;
    let mut online = library::get_track(&f.s, "qq-only".into()).await.unwrap();
    online.id = "example:31NS".into();
    online.source = "example".into();
    online.artist = "泽野弘之".into();
    online.provider_data = json!({"artist_ids":["156620523"],"release_id":"sign"});
    let people = json!([{"id":"156620523","name":"泽野弘之"}]);
    let mut saved = online.clone();
    saved.artist = "澤野弘之".into();
    saved.provider_data = json!({"artist_ids":[],"artist_credits":[],
        "provider_metadata":{"matched":true,"source":"example","track":online,"artists":people}});
    let name = saved.artist.clone();
    f.s.db.run(move |c| library::upsert(c, &saved, None, None, 0, 0, None, None)).await.unwrap();
    let artist_id = crate::auth::hash(&name);
    let dir = f.s.config.plugin_dir.join("example");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("manifest.json"), json!({"id":"example","name":"Example Music",
        "capabilities":["metadata","related_catalog_v1","artist_albums_v1","artist_profile_v1"]}).to_string()).unwrap();
    std::fs::write(dir.join("tracks.json"), json!({"source":"example","matched":true,"kind":"artist","page":1,
        "collection":{"id":"156620523","name":"泽野弘之"},"artists":people,"anchor":online,"items":[online]}).to_string()).unwrap();
    std::fs::write(dir.join("provider.py"), r#"import json,sys,pathlib
tracks=json.loads(pathlib.Path(__file__).with_name('tracks.json').read_text())
for line in sys.stdin:
    r=json.loads(line)
    p=r['params']
    result={'source':'example','matched':False}
    if p.get('artist_id')=='156620523':
        if r['method']=='related_catalog':
            result=tracks
        if r['method']=='artist_albums':
            result={'source':'example','artist_id':p['artist_id'],'anchor':tracks['anchor'],'page':1,
                'items':[{'source':'example','release_id':'sign','title':'Sign'}]}
        if r['method']=='artist_profile':
            result={'source':'example','matched':True,'id':p['artist_id'],'description':'作曲家简介'}
    print(json.dumps({'id':r['id'],'result':result}),flush=True)
"#).unwrap();
    let path = format!("/api/v1/library/catalog/artist/{artist_id}");
    let (status, detail) = f.call("GET", &format!("{path}?artist_view=true"), None).await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["name"], name);
    assert_eq!(detail["platforms"][0]["items"][0]["id"], online.id, "{detail}");
    let (_, albums) = f.call("GET", &format!("{path}/albums?artist_view=true"), None).await;
    assert_eq!(albums["platforms"][0]["items"][0]["release_id"], "sign", "{albums}");
    let (_, profiles) = f.call("GET", &format!("{path}/sources"), None).await;
    assert_eq!(profiles["profile"]["description"], "作曲家简介", "{profiles}");
    let (_, links) = f.call("POST", "/api/v1/library/links", Some(json!({
        "track_id":online.id,"artist":name,"album":online.album,"resolve_credits":true
    }))).await;
    let canonical = crate::auth::hash(concat!("artist\0example\0","156620523"));
    assert_eq!(links["artists"][0]["id"], canonical, "{links}");
    assert_eq!(links["artists"][0]["name"], name);
    let (_, redirected) = f.call("GET", &format!("{path}?remote=false"), None).await;
    assert_eq!(redirected["id"], canonical);
    f.s.plugin.stop("example").await;
}

#[tokio::test]
async fn album_detail_shows_one_hundred_tracks_before_paging() {
    let f=Fixture::new().await;f.collection_tracks().await;
    let mut seed=library::get_track(&f.s,"qq-only".into()).await.unwrap();
    seed.id="example:Song000".into();seed.source="example".into();seed.recording_id=seed.id.clone();
    seed.provider_data=json!({"release_id":"HundredAlbum","artist_ids":["Artist001"]});
    let items=(0..101).map(|i|{let mut t=seed.clone();t.id=format!("example:Song{i:03}");t.recording_id=t.id.clone();t.track_number=i+1;t}).collect::<Vec<_>>();
    let records=items.clone();f.s.db.run(move|c|{for track in records{library::upsert(c,&track,None,None,0,0,None,None)?;}Ok(())}).await.unwrap();
    let dir=f.s.config.plugin_dir.join("example");std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("manifest.json"),json!({"id":"example","name":"fixture","version":"1","capabilities":["metadata","related_catalog_v1"]}).to_string()).unwrap();
    std::fs::write(dir.join("response.json"),json!({"matched":true,"source":"example","anchor":seed,"kind":"album","collection":{"id":"HundredAlbum","name":"Album"},"artists":[{"id":"Artist001","name":"Artist"}],"items":items,"total":101}).to_string()).unwrap();
    std::fs::write(dir.join("provider.py"),"import json,sys,pathlib\nfor line in sys.stdin:\n r=json.loads(line);p=r['params'].get('page',1);v=json.loads(pathlib.Path(__file__).with_name('response.json').read_text());v['items']=v['items'][(p-1)*50:p*50];v['page']=p;v['next_page']=p+1 if p*50<v['total'] else None\n print(json.dumps({'id':r['id'],'result':v}),flush=True)\n").unwrap();
    let uri="/api/v1/library/catalog/album/release:example:HundredAlbum";
    let(status,first)=f.call("GET",uri,None).await;assert_eq!(status,StatusCode::OK,"{first}");
    assert_eq!(first["local"]["items"].as_array().unwrap().len(),100);assert_eq!(first["local"]["next_page"],2);
    let platform=&first["platforms"][0];assert_eq!(platform["items"].as_array().unwrap().len(),100,"{first}");assert_eq!(platform["next_page"],2);
    let(status,second)=f.call("GET",&(uri.to_owned()+"?page=2&local_page=2"),None).await;assert_eq!(status,StatusCode::OK,"{second}");
    assert_eq!(second["local"]["items"].as_array().unwrap().len(),1);assert!(second["local"]["next_page"].is_null());
    assert_eq!(second["platforms"][0]["items"].as_array().unwrap().len(),1);assert!(second["platforms"][0]["next_page"].is_null());
    f.s.db.run(|c|{c.execute("DELETE FROM tracks WHERE id='example:Song100'",[])?;Ok(())}).await.unwrap();
    let(_,hundred)=f.call("GET",&(uri.to_owned()+"?remote=false"),None).await;
    assert_eq!(hundred["local"]["items"].as_array().unwrap().len(),100);assert!(hundred["local"]["next_page"].is_null());
    f.s.plugin.stop("example").await;
}
#[tokio::test]
async fn related_catalog_checks_identity_before_import_and_never_fetches_audio(){
    let f=Fixture::new().await;f.collection_tracks().await;
    let path=f._dir.path().join("seed.flac");std::fs::write(&path,b"synthetic-no-audio").unwrap();
    f.s.db.run(move|c|{c.execute("UPDATE tracks SET path=?1 WHERE id='local-shared'",[path.to_string_lossy().to_string()])?;Ok(())}).await.unwrap();
    let seed=library::get_track(&f.s,"local-shared".into()).await.unwrap();
    let mut anchor=seed.clone();anchor.id="example:Anchor001".into();anchor.source="example".into();anchor.recording_id=anchor.id.clone();anchor.provider_data=json!({"release_id":"Album001","artist_ids":["Artist001"]});
    let mut second=anchor.clone();second.id="example:Missing002".into();second.recording_id=second.id.clone();second.title="其他曲目".into();second.track_number=2;
    let dir=f.s.config.plugin_dir.join("example");std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("manifest.json"),json!({"id":"example","name":"fixture","version":"1","capabilities":["metadata","related_catalog_v1"]}).to_string()).unwrap();
    std::fs::write(dir.join("provider.py"),"import json,sys,pathlib\nfor line in sys.stdin:\n r=json.loads(line);p=r['params'];v=json.loads(pathlib.Path(__file__).with_name('response.json').read_text());v['page']=p.get('page',1)\n print(json.dumps({'id':r['id'],'result':v}),flush=True)\n").unwrap();
    let mut reply=json!({"matched":true,"source":"example","anchor":anchor,"kind":"album","collection":{"id":"Album001","name":"夜航"},"artists":[{"id":"Artist001","name":"林间"}],"items":[anchor,second],"page":1,"total":51,"next_page":2});
    std::fs::write(dir.join("response.json"),reply.to_string()).unwrap();
    let uri="/api/v1/library/tracks/local-shared/related?kind=album&artist_id=";
    assert_eq!(call(&f.app,"GET",uri,None,None).await.0,StatusCode::UNAUTHORIZED);
    let(status,page)=f.call("GET",uri,None).await;assert_eq!(status,StatusCode::OK,"{page}");assert_eq!(page["items"][0]["id"],seed.id);assert_eq!(page["items"][1]["id"],second.id);assert_eq!(page["next_page"],2);
    assert_eq!(page["identity_basis"],"exact_tags_duration_unique_candidate");
    let(_,library_page)=f.call("GET","/api/v1/library/tracks?source=example",None).await;assert_eq!(library_page["total"],0);
    let(_,albums)=f.call("GET","/api/v1/library/albums?source=example",None).await;assert_eq!(albums["total"],0);
    let(_,home)=f.call("GET","/api/v1/library/home",None).await;let(_,visible_albums)=f.call("GET","/api/v1/library/albums",None).await;assert_eq!(home["albums"].as_array().unwrap().len() as u64,visible_albums["total"].as_u64().unwrap());
    // Two recordings can open the same release. A snapshot confirmed against another
    // anchor must be refreshed, never trusted blindly or surfaced as an identity error.
    crate::catalog_preview::promote(&f.s, std::slice::from_ref(&second.id)).await.unwrap();
    let saved_cover=format!("/api/v1/covers/{}",crate::auth::hash("confirmed-song-cover"));
    f.s.db.run({let cover=saved_cover.clone();move|c|{c.execute("UPDATE tracks SET cover_url=?1 WHERE id='example:Missing002'",[cover])?;Ok(())}}).await.unwrap();
    let uri_anchor="/api/v1/library/tracks/example:Anchor001/related?kind=album";
    let(status,opened)=f.call("GET",uri_anchor,None).await;assert_eq!(status,StatusCode::OK,"{opened}");assert_eq!(opened["items"][1]["cover_url"],saved_cover);
    f.s.db.run(|c|{c.execute("INSERT INTO catalog_profiles(kind,entity_id,manual)VALUES('track','example:Missing002',?1)",[json!({"image_url":""}).to_string()])?;Ok(())}).await.unwrap();
    reply["anchor"]=json!(second);std::fs::write(dir.join("response.json"),reply.to_string()).unwrap();
    let(status,opened)=f.call("GET","/api/v1/library/tracks/example:Missing002/related?kind=album",None).await;assert_eq!(status,StatusCode::OK,"{opened}");assert_eq!(opened["collection"]["id"],"Album001");assert!(opened["items"][1]["cover_url"].is_null());
    reply["anchor"]=json!(anchor);std::fs::write(dir.join("response.json"),reply.to_string()).unwrap();
    let counts=f.s.db.run(|c|Ok((c.query_row("SELECT COUNT(*) FROM cache_entries",[],|r|r.get::<_,i64>(0))?,c.query_row("SELECT COUNT(*) FROM jobs WHERE kind='cache_fill'",[],|r|r.get::<_,i64>(0))?))).await.unwrap();assert_eq!(counts,(0,0));
    reply["items"][1]["id"]=json!("example:Foreign003");reply["items"][1]["provider_data"]["release_id"]=json!("DifferentAlbum");std::fs::write(dir.join("response.json"),reply.to_string()).unwrap();
    assert_eq!(f.call("GET",&(uri.to_owned()+"&refresh=true"),None).await.0,StatusCode::BAD_REQUEST);
    assert!(library::get_track(&f.s,"example:Foreign003".into()).await.is_err());
    reply["items"]=json!([]);reply["anchor"]["provider_data"]["subtitle"]=json!("Live");std::fs::write(dir.join("response.json"),reply.to_string()).unwrap();
    assert_eq!(f.call("GET",&(uri.to_owned()+"&refresh=true"),None).await.0,StatusCode::BAD_REQUEST);
    reply["anchor"]["provider_data"]["subtitle"]=json!("");reply["kind"]=json!("artist");reply["collection"]["id"]=json!("OtherSinger");std::fs::write(dir.join("response.json"),reply.to_string()).unwrap();
    assert_eq!(f.call("GET","/api/v1/library/tracks/local-shared/related?kind=artist",None).await.0,StatusCode::BAD_REQUEST);
    assert_eq!(library::get_track(&f.s,seed.id.clone()).await.unwrap().album,seed.album);
    f.s.plugin.stop("example").await;
}

#[tokio::test]
async fn artist_queue_fills_after_initial_page_and_stops_if_replaced() {
    let f = Fixture::new().await;
    f.collection_tracks().await;
    let mut first = library::get_track(&f.s, "qq-only".into()).await.unwrap();
    first.id = "example:First".into();
    first.source = "example".into();
    first.artist = "Queue artist".into();
    first.provider_data = json!({"artist_ids":["QueueArtist"],"release_id":"QueueRelease"});
    let seed = first.clone();
    f.s.db.run(move |c| library::upsert(c,&seed,None,None,0,0,None,None)).await.unwrap();
    let artist_id = crate::auth::hash("artist\0example\0QueueArtist");
    let dir = f.s.config.plugin_dir.join("example");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("manifest.json"), json!({
        "id":"example","name":"Fixture","version":"1","capabilities":["metadata","related_catalog_v1","artist_discography_v1"],
        "auth_required":false
    }).to_string()).unwrap();
    std::fs::write(dir.join("track.json"), serde_json::to_vec(&first).unwrap()).unwrap();
    std::fs::write(dir.join("provider.py"), r#"import json, pathlib, sys, time
root=pathlib.Path(__file__).parent
anchor=json.loads((root/"track.json").read_text())
artist={"id":"QueueArtist","name":anchor["artist"]}
for line in sys.stdin:
    request=json.loads(line)
    page=request.get("params",{}).get("page",1)
    if page==2:
        (root/"requested").touch()
        for _ in range(300):
            if (root/"release").exists(): break
            time.sleep(.01)
        items=[anchor,dict(anchor,id="example:Second",recording_id="second")]
    else:
        items=[dict(anchor,id="example:Third",recording_id="third")]
    result=dict(source="example",matched=True,kind="artist",anchor=anchor,artists=[artist],collection=artist,
                page=page,items=items,next_page=3 if page==2 else None)
    print(json.dumps({"id":request["id"],"result":result}),flush=True)
"#).unwrap();
    for id in ["continue","replace"] {
        f.s.save_zone(crate::models::Zone::new(id.into(), id.into(), "offline-fixture".into())).await.unwrap();
    }
    let request = |sort: &str| json!({"track_ids":[first.id],"queue_index":0,"artist_continuation":{
        "artist_id":artist_id,"provider":"example","next_page":2,"sort":sort}});
    let (status, started) = f.call("PUT","/api/v1/zones/replace/queue",Some(request("default"))).await;
    assert_eq!(status,StatusCode::OK,"{started}");
    assert_eq!(started["queue"].as_array().unwrap().len(),1);
    tokio::time::timeout(std::time::Duration::from_secs(4), async {
        while !dir.join("requested").exists() { tokio::time::sleep(std::time::Duration::from_millis(10)).await; }
    }).await.unwrap();
    let (status, replaced) = f.call("PUT","/api/v1/zones/replace/queue",Some(json!({"track_ids":[first.id],"queue_index":0}))).await;
    assert_eq!(status,StatusCode::OK,"{replaced}");
    assert_eq!(replaced["queue_revision"].as_u64().unwrap(), started["queue_revision"].as_u64().unwrap()+1);
    std::fs::write(dir.join("release"),"").unwrap();

    let (status, started) = f.call("PUT","/api/v1/zones/continue/queue",Some(request("default"))).await;
    assert_eq!(status,StatusCode::OK,"{started}");
    assert_eq!(started["track"]["id"],first.id);
    tokio::time::timeout(std::time::Duration::from_secs(8), async {
        loop {
            if f.s.zones.read().await.get("continue").unwrap().queue.len()==3 { break; }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }).await.unwrap();
    let zones=f.s.zones.read().await;
    let continued=&zones["continue"];
    assert_eq!(continued.queue.iter().map(|track|track.id.as_str()).collect::<Vec<_>>(),
        ["example:First","example:Second","example:Third"]);
    assert_eq!(continued.queue_index,0);
    assert_eq!(zones["replace"].queue.len(),1);
    assert_eq!(zones["replace"].queue[0].id,first.id);
}
