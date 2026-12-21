use super::*;
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::{
    tungstenite::{client::IntoClientRequest, Message},
    MaybeTlsStream, WebSocketStream,
};
type Socket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

async fn send(socket: &mut Socket, v: Value) {
    socket
        .send(Message::Text(v.to_string().into()))
        .await
        .unwrap();
}

async fn receive(socket: &mut Socket, kind: &str) -> Value {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            match socket.next().await.unwrap().unwrap() {
                Message::Ping(p) => socket.send(Message::Pong(p)).await.unwrap(),
                Message::Text(text) => {
                    let v: Value = serde_json::from_str(&text).unwrap();
                    if v["type"] == kind {
                        return v;
                    }
                }
                _ => {}
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("missing {kind}"))
}

async fn register(address: std::net::SocketAddr, token: &str) -> Socket {
    let mut req = format!("ws://{address}/api/v1/bridge/events")
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("Authorization", format!("Bearer {token}").parse().unwrap());
    let (mut socket, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    send(&mut socket,json!({"type":"register","protocol_version":1,"rbp":{"major":1,"minor":0,"transport":"pcm_pull"},"endpoint":{"bridge_version":"1.0.0",
        "id":"p4","kind":"embedded","name":"P4","device_telemetry":{"battery_percent":90},
        "capabilities":{"embedded_pcm_v1":{"rates_hz":[44100,48000,96000],"formats":["s16le","s24le"],"channels":[1,2]}}
    }})).await;
    assert_eq!(
        receive(&mut socket, "registered").await["embedded_pcm_v1"],
        true
    );
    socket
}

#[tokio::test]
async fn embedded_bridge_streams_without_telemetry_and_rejects_stale_access() {
    let f = Fixture::new().await;
    let (id, wav) = f.add_audio().await;
    let hash = crate::auth::hash("test-lan-session");
    f.s.db.run(move |db|{
        db.execute("INSERT INTO sessions(hash,user_id,expires,name,scopes,created_at) SELECT ?1,id,?2,'LAN bridge:p4',?3,0 FROM users WHERE role='admin'",
            rusqlite::params![hash,chrono::Utc::now().timestamp()+3600,json!(["control","read","lan-bridge:p4"]).to_string()])?;
        Ok(())
    }).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = f.app.clone();
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let mut socket = register(address, "test-lan-session").await;
    let (status,result)=f.call("PATCH","/api/v1/zones/zone-local",Some(json!({"endpoint_id":"p4","autoplay":{"enabled":false,"source":"local","fallback_local":true}}))).await;
    assert_eq!(status, StatusCode::OK, "{result}");
    let (status, result) = f
        .call(
            "POST",
            "/api/v1/zones/zone-local/play",
            Some(json!({"track_id":id})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{result}");
    let play = receive(&mut socket, "play").await;
    assert_eq!(play["track_id"], id);
    assert!(play.get("track").is_none() && play.get("dsp").is_none());
    assert!(f.s.endpoints.read().await["p4"]
        .get("device_telemetry")
        .is_none());
    assert_eq!(play["stream"]["format"], "s16le");
    let url = |v: &Value| format!("http://{address}/{}", v["stream"]["path"].as_str().unwrap());
    let first = url(&play);
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let response = client.get(&first).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()["X-RMusic-Native-PCM"],
        "v1;rate=48000;bits=16;channels=1"
    );
    assert_eq!(response.bytes().await.unwrap().as_ref(), &wav[44..]);
    for (from, to) in [
        ("bits=16", "bits=24"),
        ("rate=48000", "rate=44100"),
        ("channels=1", "channels=2"),
        ("start=0", "start=0.1"),
        ("core_render=true", "core_render=false"),
        ("stream_epoch=", "unused="),
        ("native-pcm/", "media/"),
        ("native-pcm/", "native-flac/"),
    ] {
        let changed = first.replace(from, to);
        assert_ne!(first, changed);
        assert!(
            client
                .get(changed)
                .send()
                .await
                .unwrap()
                .status()
                .is_client_error(),
            "{from}"
        );
    }
    let (status, result) = f
        .call(
            "POST",
            "/api/v1/zones/zone-local/seek",
            Some(json!({"position":0.25})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{result}");
    let seek = receive(&mut socket, "seek").await;
    assert_eq!(seek["start_frame"], 12000);
    assert_ne!(seek["stream_epoch"], play["stream_epoch"]);
    assert!(client
        .get(&first)
        .send()
        .await
        .unwrap()
        .status()
        .is_client_error());
    assert_eq!(
        client
            .get(url(&seek))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap()
            .as_ref(),
        &wav[44 + 24000..]
    );
    send(&mut socket,json!({"type":"state","zone_id":"zone-local","track_id":id,"core_playback_id":seek["playback_id"],
        "stream_epoch":play["stream_epoch"],"status":"ended"})).await;
    let mut events = f.s.events.subscribe();
    send(&mut socket,json!({"type":"device_telemetry","endpoint_id":"browser-local","state":{"battery_percent":55}})).await;
    send(&mut socket,json!({"type":"device_telemetry","endpoint_id":"p4","state":{"battery_percent":66,"charging":false,
        "wifi_rssi_dbm":-49,"buffer_ms":480,"output_rate_hz":48000,"ignored":"secret","reported_at_ms":1}})).await;
    let event = tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            let e = events.recv().await.unwrap();
            if e["type"] == "device_telemetry" {
                break e;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(event["data"]["endpoint_id"], "p4");
    let (_, list) = f.call("GET", "/api/v1/endpoints", None).await;
    let state = &list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == "p4")
        .unwrap()["device_telemetry"];
    assert_eq!(state["battery_percent"], 66);
    assert_eq!(state["charging"], false);
    assert_eq!(state["wifi_rssi_dbm"], -49);
    assert_ne!(state["reported_at_ms"], 1);
    assert!(state.get("ignored").is_none());
    assert_eq!(f.s.zones.read().await["zone-local"].status, "playing");
    let _replacement = register(address, "test-lan-session").await;
    assert!(client
        .get(url(&seek))
        .send()
        .await
        .unwrap()
        .status()
        .is_client_error());
    assert!(f.s.endpoints.read().await["p4"]
        .get("device_telemetry")
        .is_none());
    server.abort();
}

#[tokio::test]
async fn embedded_bridge_handoff_waits_for_ready_without_telemetry_then_advances() {
    let f = Fixture::new().await;
    f.collection_tracks().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = f.app.clone();
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let mut socket = register(addr, &f.token).await;
    let (status, target) = f
        .call(
            "POST",
            "/api/v1/zones",
            Some(json!({"endpoint_id":"p4","name":"P4"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{target}");
    let (status, body) = f
        .call(
            "POST",
            "/api/v1/endpoints/browser",
            Some(json!({"id":"browser-phone","name":"Phone","playback_instance":true})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = f
        .call(
            "PUT",
            "/api/v1/zones/zone-local/queue",
            Some(json!({"track_ids":["local-shared","local-unknown"],"queue_index":0})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, source) = f
        .call(
            "POST",
            "/api/v1/zones/zone-local/play",
            Some(json!({"queue_index":0})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{source}");
    let app = f.app.clone();
    let token = f.token.clone();
    let transfer = tokio::spawn(async move {
        call(
            &app,
            "POST",
            "/api/v1/zones/zone-local/transfer",
            Some(&token),
            Some(
                json!({"target_zone_id":target["id"],"expected_playback_id":source["playback_id"]}),
            ),
        )
        .await
    });
    let prepare = receive(&mut socket, "play").await;
    assert_eq!(prepare["paused"], true);
    assert_eq!(prepare["stream"]["rate_hz"], 96000);
    assert_eq!(prepare["stream"]["format"], "s24le");
    assert_eq!(f.s.zones.read().await["zone-local"].status, "playing");
    let report = |v: &Value, status: &str| {
        json!({"type":"state","status":status,"zone_id":v["zone_id"],
        "track_id":v["track_id"],"core_playback_id":v["playback_id"],"stream_epoch":v["stream_epoch"]})
    };
    let mut ready = report(&prepare, "paused");
    ready["ready"] = json!(true);
    send(&mut socket, ready).await;
    let play = receive(&mut socket, "play").await;
    assert_eq!(play["paused"], false);
    assert_ne!(play["stream_epoch"], prepare["stream_epoch"]);
    let (status, result) = transfer.await.unwrap();
    assert_eq!(status, StatusCode::OK, "{result}");
    assert_eq!(result["source"]["status"], "stopped");
    assert_eq!(result["target"]["queue"], result["source"]["queue"]);
    assert_eq!(play["track_id"], "local-shared");
    send(&mut socket, report(&play, "ended")).await;
    let next = receive(&mut socket, "play").await;
    assert_eq!(next["track_id"], "local-unknown");
    assert_ne!(next["playback_id"], play["playback_id"]);
    assert_ne!(next["stream_epoch"], play["stream_epoch"]);
    server.abort();
}

#[tokio::test]
async fn embedded_bridge_applies_saved_limits_to_pcm_and_rejects_excess() {
    let f = Fixture::new().await;
    let (id, _) = f.add_audio().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = f.app.clone();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let _old = register(address, &f.token).await;
    let (status, device) = f.call("POST","/api/v1/devices/register",Some(json!({
        "id":"qa-speaker","name":"Speaker","platform":"embedded",
        "outputs":[{"id":"p4","kind":"embedded","name":"PCM","configurable":true,"default":true}]
    }))).await;
    assert_eq!(status, StatusCode::OK, "{device}");
    let output = &device["outputs"][0];
    assert_eq!(
        output["capabilities"]["sample_rates"],
        json!([44100, 48000, 96000])
    );
    assert_eq!(output["capabilities"]["bit_depths"], json!([16, 24]));
    let path = "/api/v1/outputs/p4/config";
    let mut config = output["config"].clone();
    config["max_sample_rate"] = json!(44100);
    config["max_bit_depth"] = json!(16);
    config["channels"] = json!(2);
    let (status, result) = f.call("PUT", path, Some(config.clone())).await;
    assert_eq!(status, StatusCode::OK, "{result}");
    for (key, value) in [
        ("max_sample_rate", 192000),
        ("max_bit_depth", 32),
        ("max_sample_rate", 32000),
    ] {
        let mut invalid = config.clone();
        invalid[key] = json!(value);
        assert_eq!(
            f.call("PUT", path, Some(invalid)).await.0,
            StatusCode::BAD_REQUEST
        );
    }
    // Simulate firmware which reconnects without the saved maxima.
    let mut socket = register(address, &f.token).await;
    let (status, result) = f.call("PATCH", "/api/v1/zones/zone-local",
        Some(json!({"endpoint_id":"p4","autoplay":{"enabled":false,"source":"local","fallback_local":true}}))).await;
    assert_eq!(status, StatusCode::OK, "{result}");
    let (status, result) = f
        .call(
            "POST",
            "/api/v1/zones/zone-local/play",
            Some(json!({"track_id":id})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{result}");
    let play = receive(&mut socket, "play").await;
    assert_eq!(play["stream"]["rate_hz"], 44100);
    assert_eq!(play["stream"]["bits"], 16);
    let response = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .get(format!(
            "http://{address}/{}",
            play["stream"]["path"].as_str().unwrap()
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()["X-RMusic-Native-PCM"],
        "v1;rate=44100;bits=16;channels=2"
    );
    let bytes = response.bytes().await.unwrap();
    assert_eq!(bytes.len(), 44100 * 2 * 2);
    assert!(bytes.iter().any(|b| *b != 0));
    server.abort();
}

#[tokio::test]
async fn rbp_negotiation_preserves_pcm_and_rejects_conflicting_offers_atomically() {
    let f=Fixture::new().await;
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address=listener.local_addr().unwrap();
    let app=f.app.clone();
    let server=tokio::spawn(async move { axum::serve(listener,app).await.unwrap(); });
    let mut socket=register(address,&f.token).await;
    let endpoint=||async { f.s.endpoints.read().await.get("p4").unwrap().clone() };
    assert_eq!(endpoint().await["bridge_protocol"]["negotiated"],true);
    send(&mut socket,json!({"type":"register","protocol_version":1,"endpoint":{"id":"p4","kind":"alsa"}})).await;
    assert_eq!(receive(&mut socket,"register_error").await["error"],"rbp_required");
    assert_eq!(endpoint().await["bridge_version"],"1.0.0");
    let mut msg=json!({"type":"register","protocol_version":1,
        "rbp":{"major":1,"minor":1,"transport":"pcm_pull","signal_delta_v1":true},
        "endpoint":{"id":"p4","bridge_version":"1.0.0","name":"P4","kind":"alsa","bridge_protocol":{"group":true},
        "playback":{"signal_path":{"fake":true}},"capabilities":{
        "embedded_pcm_v1":{"profiles":[{"rate_hz":48000,"bits":16,"channels":2}]},
        "group_output_v2":true,"continuous_pcm":true,"host_clock_v1":true}}});
    send(&mut socket,msg.clone()).await;
    let reply=receive(&mut socket,"registered").await;
    assert_eq!(reply["rbp"]["transport"],"pcm_pull");
    assert_eq!(reply["rbp"]["minor"],0);
    assert_eq!(reply["embedded_pcm_v1"],true);
    let stored=endpoint().await;
    assert_eq!(stored["bridge_protocol"],reply["rbp"]);
    assert_eq!(stored["bridge_protocol"]["group"],false);
    assert!(stored["playback"].is_null());
    assert!(!crate::device_groups::eligible(&stored));
    assert_eq!(stored["capabilities"]["group_output_v2"],false);
    msg["rbp"]["transport"]=json!("media_pull");
    send(&mut socket,msg.clone()).await;
    assert_eq!(receive(&mut socket,"register_error").await["error"],"rbp_transport_mismatch");
    assert_eq!(stored,endpoint().await);
    msg["endpoint"]["kind"]=json!("network_player");
    msg["endpoint"]["capabilities"]=json!({"http_pull":true,"playback_instance":true,
        "continuous_pcm":true,"scheduled_start_v1":true,"scheduled_queue_v1":true,"group_output_v2":true,
        "group_output_final_v2":true,"measured_listens_v2":true,"host_clock_v1":true,
        "device_clock_v1":true,"programme_clock_v1":true});
    send(&mut socket,msg.clone()).await;
    assert_eq!(receive(&mut socket,"registered").await["rbp"]["group"],true);
    assert!(crate::device_groups::eligible(&endpoint().await));
    msg["rbp"]["transport"]=json!("pcm_pull");
    msg["endpoint"]["kind"]=json!("embedded");
    msg["endpoint"]["capabilities"]["pcm_group_v1"]=json!(true);
    msg["endpoint"]["capabilities"]["embedded_pcm_v1"]=json!({"profiles":[{"rate_hz":48000,"bits":16,"channels":2}]});
    send(&mut socket,msg).await;
    let reply=receive(&mut socket,"registered").await;
    assert_eq!(reply["rbp"]["group"],true);
    assert_eq!(reply["rbp"]["transport"],"pcm_pull");
    assert_eq!(receive(&mut socket,"clock_probe").await["endpoint_id"],"p4");
    assert!(crate::device_groups::eligible(&endpoint().await));
    server.abort();
}
