//! End-to-end API/channel group checks; synthetic clocks and frames, no audio hardware.
use super::*;
async fn create_device(f: &Fixture, p: &mut [Peer], track: &str, repeat: &str) -> Value {
    enable_v2(f, p).await;
    for peer in p.iter_mut() {
        let mut endpoint = f.s.endpoints.write().await;
        if !endpoint[&peer.endpoint]["bridge_protocol"].is_object() {
            endpoint.get_mut(&peer.endpoint).unwrap()["bridge_protocol"] = json!({"major":1,"negotiated":true,"transport":"media_pull","group":true});
        }
        for cap in [
            "continuous_pcm",
            "http_pull",
            "group_output_final_v2",
            "device_clock_v1",
            "programme_clock_v1",
            "visualization_v1",
            "group_volume_v1",
        ] {
            endpoint.get_mut(&peer.endpoint).unwrap()["capabilities"][cap] = json!(true);
        }
        drop(endpoint);
        let mut z = f.s.zones.read().await[&peer.zone].clone();
        let t = library::get_track(&f.s, track.into()).await.unwrap();
        z.queue = vec![t.clone()];
        z.track = Some(t);
        z.status = "paused".into();
        z.repeat = repeat.into();
        z.autoplay.enabled = false;
        f.s.save_zone(z).await.unwrap();
    }
    let(status,group)=f.call("POST","/api/v1/device-groups",Some(json!({"request_id":uuid::Uuid::new_v4().to_string(),"name":"客厅与书房","zone_ids":p.iter().map(|p|&p.zone).collect::<Vec<_>>(),"source_zone_id":p[0].zone}))).await;
    assert_eq!(status, StatusCode::CREATED, "{group}");
    for peer in p {
        assert_eq!(receive(peer).await["type"], "stop");
    }
    group
}
async fn ready_device(f: &Fixture, p: &mut [Peer]) -> (Vec<Value>, Vec<Value>) {
    let mut commands = vec![];
    for peer in p.iter_mut() {
        let stop = receive(peer).await;
        assert_eq!(stop["type"], "stop");
        let command = receive(peer).await;
        assert_eq!(command["type"], "prepare_start");
        prepare_v2(f, peer, &command).await;
        commands.push(command);
    }
    for (i, command) in commands.iter().enumerate() {
        let mut v = ready(command);
        v["measured_version"] = json!(2);
        v["sample_rate"] = commands[i]["stream"]["rate_hz"].as_u64().map_or(json!(768000),Value::from);
        v["buffered_frames"] = json!(9600);
        report(f, &p[i], v).await;
    }
    let mut commits = vec![];
    for peer in p.iter_mut() {
        let commit = receive(peer).await;
        assert_eq!(commit["type"], "commit_start");
        commits.push(commit);
    }
    let id = commands[0]["start"]["plan_id"].as_str().unwrap();
    let state = f
        .call("GET", &format!("/api/v1/sync/starts/{id}"), None)
        .await
        .1;
    let deadline = state["deadline_core_ns"].as_u64().unwrap();
    tokio::time::sleep(std::time::Duration::from_nanos(
        deadline.saturating_sub(clock::now_ns()) + 1_000_000,
    ))
    .await;
    for i in 0..p.len() {
        let mut v = final_report_value(&commands[i], &commits[i], 0, json!([]));
        v["phase"] = json!("released");
        v["final"] = json!(false);
        v["measured_version"] = json!(2);
        v["sample_rate"] = commands[i]["stream"]["rate_hz"].as_u64().map_or(json!(768000),Value::from);
        v["buffered_frames"] = json!(9600);
        report(f, &p[i], v).await;
    }
    (commands, commits)
}
#[tokio::test]
async fn device_group_transport_projects_real_progress_and_restores_queues_after_eof() {
    let f = Fixture::new().await;
    let (track, _) = f.add_audio().await;
    let mut p = peers(&f, 32).await;
    let group = create_device(&f, &mut p, &track, "off").await;
    let path = format!("/api/v1/zones/{}", group["zone_id"].as_str().unwrap());
    let (status, v) = f
        .call("POST", &format!("{path}/play"), Some(json!({})))
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let (commands, _) = ready_device(&f, &mut p).await;
    for i in 0..2 {
        report(&f,&p[i],json!({"type":"state","zone_id":p[i].zone,"core_playback_id":commands[i]["playback_id"],"track_id":track,"status":"playing","measured_version":2,"position":0.001,"frames":768,"sample_rate":768000})).await;
    }
    let z = f.call("GET", &path, None).await.1;
    assert_eq!(z["status"], "playing");
    assert_eq!(z["position"], 0.001);
    assert!(z["playback_id"]
        .as_str()
        .is_some_and(|v| v.starts_with(group["id"].as_str().unwrap())));
    let member_path = format!("/api/v1/device-groups/{}/members/{}/volume", group["id"].as_str().unwrap(), p[0].zone);
    let (status, saved) = f.call("PATCH", &member_path, Some(json!({"volume":0.42}))).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let wire = receive(&mut p[0]).await;
    assert_eq!(wire["type"], "group_volume");
    assert_eq!(wire["volume"], 0.42);
    assert_eq!(wire["start"], commands[0]["start"]);
    assert!(p[1].rx.try_recv().is_err());
    assert_eq!(f.call("GET", &path, None).await.1["playback_id"], z["playback_id"]);
    for body in [json!({"volume":0.3}),json!({"muted":true}),json!({"shuffle":true,"volume":0.8})] {
        assert_eq!(f.call("PATCH",&path,Some(body)).await.0,StatusCode::CONFLICT);
        assert_eq!(f.s.zones.read().await[&p[0].zone].volume,0.42);
        assert!(p.iter_mut().all(|peer|peer.rx.try_recv().is_err()));
    }
    let before=crate::device_groups::load(&f.s,group["id"].as_str().unwrap()).await.unwrap().unwrap().job_id;
    assert_eq!(f.call("POST",&format!("{path}/queue"),Some(json!({"track_ids":[track]}))).await.0,StatusCode::OK);
    let after=crate::device_groups::load(&f.s,group["id"].as_str().unwrap()).await.unwrap().unwrap().job_id;
    assert_eq!(before,after,"tail append must keep the current output epoch");assert!(p.iter_mut().all(|p|p.rx.try_recv().is_err()));
    let body=json!({"after":0.});let visual=f.call("POST",&format!("{path}/visualization"),Some(body.clone())).await.1;assert_eq!(visual["supported"],true);assert_eq!(receive(&mut p[0]).await["type"],"visualization_lease");
    crate::visualization::accept(&f.s,&p[0].tx,json!({"version":1,"zone_id":p[0].zone,"endpoint_id":p[0].endpoint,"track_id":track,"core_playback_id":commands[0]["playback_id"],"position":0.001,"frames":[{"playback_id":commands[0]["playback_id"],"position":0.001,"bands":[1,2,3,4,5,6,7,8],"energy":20,"peak":50}]})).await;
    let visual=f.call("POST",&format!("{path}/visualization"),Some(body)).await.1;assert_eq!(visual["playback_id"],z["playback_id"]);assert_eq!(visual["frames"][0]["playback_id"],z["playback_id"]);assert_eq!(visual["frames"][0]["energy"],20);
    assert_eq!(f.call("POST",&format!("{path}/pause"),Some(json!({"control":{"endpoint_id":group["endpoint_id"],"track_id":track,"playback_id":"stale"}}))).await.0,StatusCode::CONFLICT);
    assert_eq!(f.call("PUT",&format!("{path}/queue"),Some(json!({"track_ids":[track]}))).await.0,StatusCode::OK);
    for i in 0..2 {
        let(status,v)=f.call("POST",&format!("/api/v1/zones/{}/ended",p[i].zone),Some(json!({"track_id":track,"playback_id":commands[i]["playback_id"],"measured_version":2,"position":0.002,"frames":1536,"sample_rate":768000}))).await;
        assert_eq!(status, StatusCode::OK, "{v}");
    }
    assert_eq!(f.call("GET", &path, None).await.1["status"], "stopped");
    assert_eq!(
        f.call(
            "DELETE",
            &format!("/api/v1/device-groups/{}", group["id"].as_str().unwrap()),
            None
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    for peer in p {
        let z = f.s.zones.read().await[&peer.zone].clone();
        assert_eq!(z.status, "paused");
        assert_eq!(z.queue.len(), 1);
        assert_eq!(z.position, 0.);
    }
    assert_eq!(
        sessions(&f).await,
        1,
        "one shared listen, never one per member"
    );
}
#[tokio::test]
async fn device_group_pause_retains_confirmed_position_then_resume_uses_one_common_deadline() {
    pause_resume(false).await;
}
#[tokio::test]
async fn mixed_pcm_device_group_pause_and_resume_uses_common_deadline() {
    pause_resume(true).await;
}
async fn pause_resume(mixed: bool) {
    let f = Fixture::new().await;
    let (track, _) = f.add_audio().await;
    let mut p = peers(&f, 32).await;
    if mixed { enable_pcm(&f,&p).await; }
    let group = create_device(&f, &mut p, &track, "off").await;
    let path = format!("/api/v1/zones/{}", group["zone_id"].as_str().unwrap());
    assert_eq!(
        f.call("POST", &format!("{path}/play"), Some(json!({})))
            .await
            .0,
        StatusCode::OK
    );
    let (commands, commits) = ready_device(&f, &mut p).await;
    assert_eq!(
        f.call("POST", &format!("{path}/pause"), Some(json!({})))
            .await
            .0,
        StatusCode::OK
    );
    for peer in &mut p {
        assert_eq!(receive(peer).await["type"], "cancel_start");
    }
    for i in 0..2 {
        let rate = if mixed && i==1 {48000} else {768000};
        let source = json!({"playback_id":commands[i]["playback_id"],"track_id":track,"frames":rate/1000,"position":0.001,"ended":false});
        let mut v = final_report_value(&commands[i], &commits[i], rate/1000, json!([source]));
        v["measured_version"] = json!(2);
        v["sample_rate"] = json!(rate);
        report(&f, &p[i], v).await;
    }
    if mixed {
        let id=group["id"].as_str().unwrap();
        for (peer,delay) in p.iter().zip([-20,35]) {
            let path=format!("/api/v1/device-groups/{id}/members/{}/delay",peer.zone);
            let (status,row)=f.call("PATCH",&path,Some(json!({"delay_ms":delay}))).await;
            assert_eq!(status,StatusCode::OK,"{row}");assert_eq!(row["delay_ms"],delay);
            assert!(row["network_rtt_ms"].is_number());
            assert_eq!(f.call("PATCH",&path,Some(json!({"delay_ms":501}))).await.0,StatusCode::BAD_REQUEST);
        }
        let mut report=final_report_value(&commands[1],&commits[1],48,json!([{"playback_id":commands[1]["playback_id"],"track_id":track,"frames":48,"position":0.001,"ended":false}]));
        report["measured_version"]=json!(2);
        let receipt=json!({"request_id":uuid::Uuid::new_v4().to_string(),"endpoint_id":p[1].endpoint,"captured_at":chrono::Utc::now().timestamp_millis(),"captured_host_ns":commits[1]["deadline_host_ns"].as_u64().unwrap()+1_000_000,"report":report});
        let path=format!("/api/v1/sync/starts/{}/final-receipts",commands[1]["start"]["plan_id"].as_str().unwrap());
        let (status,result)=f.call("POST",&path,Some(receipt.clone())).await;
        assert_eq!(status,StatusCode::OK,"{result}");assert_eq!(result["applied"],false);
        let mut invalid=receipt;invalid["report"]["sequence_final"][0]["frames"]=json!(49);
        assert!(!f.call("POST",&path,Some(invalid)).await.0.is_success());
    }
    let z = f.call("GET", &path, None).await.1;
    assert_eq!(z["status"], "paused");
    assert_eq!(z["position"], 0.001);
    assert_eq!(
        f.call("POST", &format!("{path}/play"), Some(json!({})))
            .await
            .0,
        StatusCode::OK
    );
    let mut newer = vec![];
    for peer in &mut p {
        let c = receive(peer).await;
        assert_eq!(c["type"], "prepare_start");
        assert_eq!(c["position"], 0.001);
        prepare_v2(&f, peer, &c).await;
        newer.push(c);
    }
    for i in 0..2 {
        let mut v = ready(&newer[i]);
        v["measured_version"] = json!(2);
        v["sample_rate"] = if mixed && i==1 {json!(48000)} else {json!(768000)};
        v["buffered_frames"] = json!(9600);
        if mixed && i==1 {
            assert_eq!(newer[i]["start_frame"],48);
            assert_ne!(newer[i]["stream_epoch"],commands[i]["stream_epoch"]);
        }
        report(&f, &p[i], v).await;
    }
    let a = receive(&mut p[0]).await;
    let b = receive(&mut p[1]).await;
    assert_eq!(a["type"], "commit_start");
    assert_eq!(b["type"], "commit_start");
    assert_eq!(
        a["deadline_host_ns"].as_i64().unwrap() - p[0].offset,
        b["deadline_host_ns"].as_i64().unwrap() - p[1].offset - if mixed {55_000_000}else{0}
    );
}

#[tokio::test]
async fn device_group_repeat_one_restarts_the_group_without_consuming_the_saved_member_queue() {
    let f = Fixture::new().await;
    let (track, _) = f.add_audio().await;
    let mut p = peers(&f, 32).await;
    let group = create_device(&f, &mut p, &track, "one").await;
    let path = format!("/api/v1/zones/{}", group["zone_id"].as_str().unwrap());
    assert_eq!(
        f.call("POST", &format!("{path}/play"), Some(json!({})))
            .await
            .0,
        StatusCode::OK
    );
    let (commands, _) = ready_device(&f, &mut p).await;
    for i in 0..2 {
        let(status,v)=f.call("POST",&format!("/api/v1/zones/{}/ended",p[i].zone),Some(json!({"track_id":track,"playback_id":commands[i]["playback_id"],"measured_version":2,"position":0.001,"frames":768,"sample_rate":768000}))).await;
        assert_eq!(status, StatusCode::OK, "{v}");
    }
    for peer in &mut p {
        assert_eq!(receive(peer).await["type"], "stop");
        let mut next = receive(peer).await;
        if next["type"]=="cancel_preload" {next=receive(peer).await;}
        assert_eq!(next["type"], "prepare_start");
        assert_eq!(next["position"], 0.);
        assert_eq!(next["track"]["id"], track);
        assert_ne!(next["playback_id"], commands[0]["playback_id"]);
    }
    let z = f.call("GET", &path, None).await.1;
    assert_eq!(z["repeat"], "one");
    assert_eq!(z["queue"].as_array().unwrap().len(), 1);
    let original = crate::device_groups::load(&f.s, group["id"].as_str().unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(original.zone_ids.len(), 2);
    assert_eq!(original.job_offset, 0);
}

#[tokio::test]
async fn device_group_active_transfer_prepares_before_stopping_and_reuses_ready_output() {
    let f=Fixture::new().await;
    let (track,_)=f.add_audio().await;
    let mut p=peers(&f,32).await;
    let group=create_device(&f,&mut p,&track,"off").await;
    let group_id=group["zone_id"].as_str().unwrap();
    let mut source=f.s.zones.read().await[&p[0].zone].clone();
    source.id="travel-zone".into();source.endpoint_id="travel-endpoint".into();
    source.queue.push(source.queue[0].clone());source.queue_index=1;source.status="playing".into();
    source.playback_id=Some("travel-playback".into());source.volume=0.25;
    source.updated_at=chrono::Utc::now().timestamp_millis();
    f.s.save_zone(source.clone()).await.unwrap();
    let(tx,mut rx)=tokio::sync::mpsc::channel(32);
    f.s.bridges.write().await.insert(source.endpoint_id.clone(),tx);
    f.s.endpoints.write().await.insert(source.endpoint_id.clone(),json!({"id":source.endpoint_id,"kind":"alsa","online":true,"capabilities":{"playback_instance":true}}));
    let path=format!("/api/v1/zones/{}/transfer",source.id);
    let body=json!({"target_zone_id":group_id,"expected_playback_id":source.playback_id});
    let (moved,(commands,commits))=tokio::join!(f.call("POST",&path,Some(body)),ready_device(&f,&mut p));
    assert_eq!(moved.0,StatusCode::OK,"{}",moved.1);
    assert_eq!(moved.1["target"]["status"],"playing");assert_eq!(moved.1["target"]["queue_index"],1);
    assert_eq!(moved.1["target"]["queue"],serde_json::to_value(&source.queue).unwrap());
    assert_eq!(rx.recv().await.unwrap()["type"],"stop");
    let path=format!("/api/v1/zones/{group_id}/transfer");
    let body=json!({"target_zone_id":source.id,"expected_playback_id":moved.1["target"]["playback_id"]});
    let (returned,prepared)=tokio::join!(f.call("POST",&path,Some(body)),async {
        let prepared=rx.recv().await.unwrap();assert_eq!(prepared["type"],"play");
        assert_eq!(prepared["paused"],true);
        f.s.endpoints.write().await.get_mut(&source.endpoint_id).unwrap()["ready_playback_id"]=prepared["playback_id"].clone();
        for i in 0..p.len(){
            assert_eq!(receive(&mut p[i]).await["type"],"cancel_start");
            assert!(rx.try_recv().is_err(),"target started before the source group settled");
            let mut final_value=final_report_value(&commands[i],&commits[i],0,json!([]));
            final_value["measured_version"]=json!(2);final_value["sample_rate"]=json!(768000);
            report(&f,&p[i],final_value).await;
        }
        let resumed=tokio::time::timeout(std::time::Duration::from_secs(3),rx.recv()).await.unwrap().unwrap();
        assert_eq!(resumed["type"],"play");assert_eq!(resumed["paused"],false);assert_eq!(resumed["playback_id"],prepared["playback_id"]);
        prepared
    });
    assert_eq!(returned.0,StatusCode::OK,"{}",returned.1);
    assert_eq!(returned.1["target"]["status"],"playing");assert_eq!(returned.1["target"]["volume"],0.25);
    assert_eq!(returned.1["target"]["queue_index"],1);assert_eq!(returned.1["target"]["playback_id"],prepared["playback_id"]);
    assert_eq!(returned.1["source"]["status"],"stopped");
}

async fn enable_pcm(f: &Fixture, p: &[Peer]) {
    enable_v2(f,p).await;
    let mut endpoints=f.s.endpoints.write().await;
    let e=endpoints.get_mut(&p[1].endpoint).unwrap();
    e["kind"]=json!("embedded");
    e["bridge_version"]=json!("1.0.0");
    for key in ["pcm_group_v1","group_output_final_v2","device_clock_v1","programme_clock_v1"] {
        e["capabilities"][key]=json!(true);
    }
    e["capabilities"]["embedded_pcm_v1"]=json!({"profiles":[
        {"rate_hz":48000,"bits":16,"channels":1},{"rate_hz":96000,"bits":24,"channels":2}
    ]});
    assert!(crate::embedded_bridge::register(e).unwrap());
    let msg=json!({"protocol_version":1,"rbp":{"major":1,"minor":0,"transport":"pcm_pull"}});
    e["bridge_protocol"]=json!(rmusic_remote::bridge_protocol::negotiate(&msg,e).unwrap());
    assert!(crate::device_groups::eligible(e));
}

#[tokio::test]
async fn mixed_pcm_group_preroll_handoff_and_revocation() {
    let f=Fixture::new().await;
    let (track,wav)=f.add_audio().await;
    let mut p=peers(&f,32).await;
    enable_pcm(&f,&p).await;
    let token="mixed-bridge";
    let hash=crate::auth::hash(token);
    let endpoint=p[1].endpoint.clone();
    let session=hash.clone();
    f.s.db.run(move|db|{
        db.execute("INSERT INTO sessions(hash,user_id,expires,name,scopes,created_at) SELECT ?1,id,?2,?3,?4,0 FROM users WHERE role='admin'",
            rusqlite::params![session,chrono::Utc::now().timestamp()+3600,format!("LAN bridge:{endpoint}"),json!(["control","read",format!("lan-bridge:{endpoint}")]).to_string()])?;
        Ok(())
    }).await.unwrap();
    f.s.bridge_owners.write().await.insert(p[1].endpoint.clone(),hash);
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address=listener.local_addr().unwrap();
    let app=f.app.clone();
    let server=tokio::spawn(async move {axum::serve(listener,app).await.unwrap()});
    let mut req=request(&track,&p);
    req["queue"]=json!([track,track]);
    req["measured_version"]=json!(2);
    let (status,result)=f.call("POST","/api/v1/sync/starts",Some(req.clone())).await;
    assert_eq!(status,StatusCode::ACCEPTED,"{result}");
    let cmds=[receive(&mut p[0]).await,receive(&mut p[1]).await];
    assert!(cmds[0]["url"].is_string());
    assert!(cmds[1].get("url").is_none() && cmds[1].get("dsp").is_none());
    assert_eq!(cmds[1]["min_buffer_frames"],7200);
    let a=prepare_v2(&f,&p[0],&cmds[0]).await;
    let (status,b)=call(&f.app,"POST",&format!("/api/v1/zones/{}/prepare",p[1].zone),Some(token),Some(json!({"endpoint_id":p[1].endpoint,"track_id":track,"playback_id":cmds[1]["playback_id"],"measured_version":2}))).await;
    assert_eq!(status,StatusCode::OK,"{b}");
    assert!(a["items"][0]["media_path"].is_string());
    let next=&b["items"][0];
    assert!(next.get("media_path").is_none());
    assert_ne!(cmds[1]["playback_id"],next["playback_id"]);
    assert_ne!(cmds[1]["stream_epoch"],next["stream_epoch"]);
    let url=|v:&Value|format!("http://{address}/{}",v["stream"]["path"].as_str().unwrap());
    let first=url(&cmds[1]);
    let second=url(next);
    let client=reqwest::Client::builder().no_proxy().build().unwrap();
    for path in [&first,&second] {
        let r=client.get(path).send().await.unwrap();
        assert_eq!(r.status(),StatusCode::OK);
        assert_eq!(r.bytes().await.unwrap().as_ref(),&wav[44..]);
    }
    assert_eq!(client.get(first.replace("bits=16","bits=24")).send().await.unwrap().status(),StatusCode::FORBIDDEN);
    for i in 0..2 {
        let mut r=ready(&cmds[i]);r["measured_version"]=json!(2);r["buffered_frames"]=json!(9600);
        report(&f,&p[i],r).await;
        if i==0 {assert!(p.iter_mut().all(|peer|peer.rx.try_recv().is_err()));}
    }
    let commits=[receive(&mut p[0]).await,receive(&mut p[1]).await];
    let deadline=commits[0]["deadline_host_ns"].as_i64().unwrap()-p[0].offset;
    assert_eq!(deadline,commits[1]["deadline_host_ns"].as_i64().unwrap()-p[1].offset);
    tokio::time::sleep(std::time::Duration::from_nanos((deadline as u64).saturating_sub(clock::now_ns())+2_000_000)).await;
    for i in 0..2 {
        let mut r=final_report_value(&cmds[i],&commits[i],0,json!([]));
        r["phase"]=json!("released");r["final"]=json!(false);r["measured_version"]=json!(2);
        report(&f,&p[i],r).await;
    }
    for (i,plan) in [&a,&b].into_iter().enumerate() {
        let mut body=handoff(&cmds[i],plan,0,4800,48);body["measured_version"]=json!(2);
        let path=format!("/api/v1/zones/{}/handoff",p[i].zone);
        let (status,result)=if i==1 {
            call(&f.app,"POST",&path,Some(token),Some(body)).await
        } else {
            assert_eq!(call(&f.app,"POST",&path,Some(token),Some(body.clone())).await.0,StatusCode::FORBIDDEN);
            f.call("POST",&path,Some(body)).await
        };
        assert_eq!(status,StatusCode::OK,"{result}");assert_eq!(result["applied"],true);
    }
    assert_eq!(client.get(first).send().await.unwrap().status(),StatusCode::FORBIDDEN);
    assert_eq!(client.get(&second).send().await.unwrap().status(),StatusCode::OK);
    crate::sync_start::peer_changed(&f.s,&p[1].endpoint).await.unwrap();
    assert_eq!(client.get(second).send().await.unwrap().status(),StatusCode::FORBIDDEN);
    assert_eq!(receive(&mut p[0]).await["type"],"cancel_start");
    server.abort();
}

#[tokio::test]
async fn device_group_hardware_readback_and_software_gain_are_independent() {
    let f = Fixture::new().await;
    let (track, _) = f.add_audio().await;
    let mut p = peers(&f, 16).await;
    let group = create_device(&f, &mut p, &track, "off").await;
    let id=group["id"].as_str().unwrap();
    let target = format!("/api/v1/device-groups/{id}/members/{}/volume",p[1].zone);
    let endpoint = p[1].endpoint.clone();
    let z=p[1].zone.clone();
    let original=f.s.zones.read().await[&z].volume;
    {
        let mut endpoints=f.s.endpoints.write().await;
        let e=endpoints.get_mut(&endpoint).unwrap();
        e["output_config"]=json!({"volume_control":"device"});
        e["device_volume"]=json!({"supported":true,"value":0.35,"step_index":21,"step_count":61,"muted":false,"mute_supported":true});
        e["capabilities"]["device_mute_v1"]=json!(true);
        e["capabilities"]["group_volume_v1"]=json!(false);
    }
    let data=f.call("GET","/api/v1/device-groups",None).await.1;
    let row=data["items"][0]["members"].as_array().unwrap().iter().find(|r|r["zone_id"]==z).unwrap();
    assert_eq!(row["volume"],0.35);
    assert_eq!(row["device_volume"]["step_index"],21);
    let master=format!("/api/v1/zones/{}",group["zone_id"].as_str().unwrap());
    for (path,body) in [(&target,json!({"volume":0.504})),(&target,json!({"muted":true}))] {
        let ((status,result),())=tokio::join!(f.call("PATCH",path,Some(body.clone())),async {
            let cmd=receive(&mut p[1]).await;
            assert_eq!(cmd["type"],"device_volume");
            assert_eq!(cmd["value"],body["volume"]);
            assert_eq!(cmd["muted"],body["muted"]);
            let _guard=f.s.zone_lock.try_lock().unwrap();
            let state=json!({"supported":true,"value":0.5,"step_count":61,"step_index":30,"mute_supported":true,"muted":body["muted"]==true});
            f.s.endpoints.write().await.get_mut(&endpoint).unwrap()["device_volume"]=state.clone();
            f.s.emit("device_volume",json!({"endpoint_id":endpoint,"request_id":cmd["request_id"],"state":state}));
        });
        assert_eq!(status,StatusCode::OK,"{result}");
        assert_eq!(result["volume"],0.5);
        assert_eq!(result["muted"],body["muted"]==true);
        assert_eq!(f.s.zones.read().await[&z].volume,original);
    }
    assert_eq!(f.call("PATCH",&master,Some(json!({"volume":0.5}))).await.0,StatusCode::CONFLICT);
    assert!(p.iter_mut().all(|peer|peer.rx.try_recv().is_err()));
    f.s.endpoints.write().await.get_mut(&endpoint).unwrap()["output_config"]["volume_control"]=json!("fixed");
    assert_eq!(f.call("PATCH",&target,Some(json!({"volume":0.9}))).await.0,StatusCode::BAD_REQUEST);
    assert!(p[1].rx.try_recv().is_err());
}
