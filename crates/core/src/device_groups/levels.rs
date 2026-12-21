//! Hardware gain belongs to the endpoint. Never restore it from a zone snapshot.
use super::*;

fn mode(e: &Value) -> &str {
    e["output_config"]["volume_control"]
        .as_str()
        .unwrap_or("software")
}
fn level(e: &Value) -> Option<f64> {
    let v = &e["device_volume"];
    (e["online"] == true && v["supported"] == true)
        .then(|| v["value"].as_f64())
        .flatten()
        .filter(|n| (0.0..=1.0).contains(n))
}
pub(super) fn describe(z: &Zone, endpoint: Option<&Value>) -> Value {
    let e = endpoint.unwrap_or(&Value::Null);
    let mode = mode(e);
    let hw = mode == "device";
    let online = e["online"] == true;
    let mute = hw
        && online
        && e["capabilities"]["device_mute_v1"] == true
        && e["device_volume"]["mute_supported"] == true;
    let software = mode == "software";
    let max = if software {
        e["output_config"]["volume_max"].as_f64().unwrap_or(1.)
    } else {
        1.
    };
    // Use the existing calibration only. No active probes or per-member DB queries.
    let clock = &e["clock_calibration"];
    let rtt = clock["network_rtt_ns"]
        .as_u64()
        .filter(|_| {
            online
                && clock["valid_until_core_ns"]
                    .as_u64()
                    .is_some_and(|v| v > crate::clock::now_ns())
        })
        .map(|ns| (ns as f64 / 100_000.).round() / 10.);
    json!({"network_rtt_ms":rtt,"zone_id":z.id,"endpoint_id":z.endpoint_id,"name":z.name,"online":online,"volume_control":mode,
        "volume":if hw {level(e).unwrap_or(0.)}else if software {z.volume.min(max)}else{1.},
        "muted":if hw {e["device_volume"]["muted"]==true}else{software && z.muted},
        "volume_max":max,"volume_supported":software || (hw && level(e).is_some()),
        "mute_supported":software || mute,"device_volume":if hw && online {&e["device_volume"]}else{&Value::Null}})
}

// Never hold zone_lock across a hardware round trip. A state report may
// precede the ACK on the very same WebSocket.
pub(super) async fn hardware(
    s: &AppState,
    id: &str,
    volume: Option<f64>,
    muted: Option<bool>,
) -> ApiResult<bool> {
    let endpoint = s
        .zones
        .read()
        .await
        .get(id)
        .ok_or_else(ApiError::missing)?
        .endpoint_id
        .clone();
    {
        let endpoints = s.endpoints.read().await;
        let e = endpoints.get(&endpoint).unwrap_or(&Value::Null);
        match mode(e) {
            "software" => return Ok(false),
            "device" => {}
            _ => return Err(ApiError::bad("此设备已设置固定音量")),
        }
        if level(e).is_none() {
            return Err(ApiError::bad("硬件音量尚未就绪"));
        }
        if muted.is_some()
            && (e["capabilities"]["device_mute_v1"] != true
                || e["device_volume"]["mute_supported"] != true)
        {
            return Err(ApiError::bad("此设备不支持硬件静音"));
        }
    }
    if muted == Some(true) {
        crate::devices::hardware_request(s, &endpoint, json!({"muted":true})).await?;
    }
    if let Some(v) = volume {
        crate::devices::hardware_request(s, &endpoint, json!({"value":v})).await?;
    }
    if muted == Some(false) {
        crate::devices::hardware_request(s, &endpoint, json!({"muted":false})).await?;
    }
    s.emit("device_groups", json!({}));
    Ok(true)
}
