//! R-Music Bridge Protocol 1.0. The enclosing WebSocket protocol stays at v1.
//! No extra handshake. Both peers must explicitly agree before playback.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Transport {
    MediaPull,
    PcmPull,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct Offer {
    pub major: u16,
    pub minor: u16,
    pub transport: Transport,
    #[serde(default)]
    pub signal_delta_v1: bool,
}

impl Offer {
    pub fn native() -> Self {
        Self {
            major: 1,
            minor: 0,
            transport: Transport::MediaPull,
            signal_delta_v1: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Agreement {
    #[serde(flatten)]
    pub offer: Offer,
    pub negotiated: bool,
    pub group: bool,
}

pub fn pcm_endpoint(endpoint: &Value) -> bool {
    endpoint["capabilities"]["embedded_pcm_v1"].is_object()
}

// This is static admission only. Leases, freshness, output readiness and clock
// calibration must still be checked by the group scheduler before commit.
pub fn group_contract(endpoint: &Value) -> bool {
    let caps = &endpoint["capabilities"];
    let kind = endpoint["kind"].as_str().unwrap_or("");
    if matches!(kind, "" | "android" | "browser" | "group" | "ios")
        || matches!(caps["platform"].as_str(), Some("android" | "ios"))
        || (pcm_endpoint(endpoint) && caps["pcm_group_v1"] != true)
    {
        return false;
    }
    if caps["continuous_pcm"] != true || caps["http_pull"] != true {
        return false;
    }
    [
        "playback_instance",
        "scheduled_start_v1",
        "scheduled_queue_v1",
        "group_output_v2",
        "group_output_final_v2",
        "measured_listens_v2",
        "host_clock_v1",
        "device_clock_v1",
        "programme_clock_v1",
    ]
    .iter()
    .all(|key| caps[*key] == true)
}

pub fn group_eligible(endpoint: &Value) -> bool {
    let protocol = &endpoint["bridge_protocol"];
    protocol["negotiated"] == true
        && protocol["major"] == 1
        && protocol["group"] == true
        && protocol["transport"]
            == if pcm_endpoint(endpoint) {
                "pcm_pull"
            } else {
                "media_pull"
            }
        && group_contract(endpoint)
}

fn valid_version(value: &Value) -> bool {
    let Some(version) = value.as_str() else {
        return false;
    };
    let mut parts = version.split('.');
    (0..3).all(|_| {
        parts.next().is_some_and(|s| {
            !s.is_empty()
                && s.len() <= 9
                && (s.len() == 1 || !s.starts_with('0'))
                && s.bytes().all(|b| b.is_ascii_digit())
        })
    }) && parts.next().is_none()
}

/// The caller validates the actual PCM tuples before publishing the endpoint.
/// Never infer a command dialect from a vendor, a model name or an OS.
pub fn negotiate(register: &Value, endpoint: &Value) -> Result<Agreement, &'static str> {
    let transport = if pcm_endpoint(endpoint) {
        Transport::PcmPull
    } else {
        Transport::MediaPull
    };
    let mut offer = Offer {
        transport,
        signal_delta_v1: false,
        ..Offer::native()
    };
    let value = register.get("rbp").ok_or("rbp_required")?;
    if !valid_version(&endpoint["bridge_version"]) {
        return Err("invalid_bridge_version");
    }
    {
        let requested: Offer =
            serde_json::from_value(value.clone()).map_err(|_| "invalid_rbp_offer")?;
        if requested.major != 1 || register["protocol_version"] != 1 {
            return Err("unsupported_rbp_version");
        }
        if requested.transport != transport {
            return Err("rbp_transport_mismatch");
        }
        if transport == Transport::MediaPull
            && (endpoint["capabilities"]["http_pull"] != true
                || endpoint["capabilities"]["playback_instance"] != true)
        {
            return Err("rbp_media_capabilities_required");
        }
        offer.signal_delta_v1 = requested.signal_delta_v1;
    }
    Ok(Agreement {
        offer,
        negotiated: true,
        group: group_contract(endpoint),
    })
}

fn ordinary(report: &Value) -> bool {
    report["type"] == "state"
        && matches!(report["status"].as_str(), Some("playing" | "paused"))
        && ["zone_id", "endpoint_id", "track_id", "core_playback_id"]
            .iter()
            .all(|k| report[*k].as_str().is_some_and(|s| !s.is_empty()))
}

fn same_stream(a: &Value, b: &Value) -> bool {
    [
        "zone_id",
        "endpoint_id",
        "track_id",
        "core_playback_id",
        "stream_epoch",
        "sample_rate",
        "status",
    ]
    .iter()
    .all(|k| a[*k] == b[*k])
}

/// One full baseline per socket. Never compact local callbacks or clock/final reports.
#[derive(Default)]
pub struct SignalEncoder {
    enabled: bool,
    revision: u32,
    base: Option<(Instant, Value)>,
}

impl SignalEncoder {
    pub fn registered(&mut self, reply: &Value, endpoint: &str) -> Result<(), &'static str> {
        if reply["endpoint_id"] != endpoint {
            return Err("registered endpoint mismatch");
        }
        self.base = None;
        self.enabled = false;
        let value = reply.get("rbp").ok_or("RBP acknowledgement required")?;
        {
            let accept: Agreement =
                serde_json::from_value(value.clone()).map_err(|_| "invalid RBP response")?;
            if !accept.negotiated
                || accept.offer.major != 1
                || accept.offer.minor != 0
                || accept.offer.transport != Transport::MediaPull
                || reply["protocol_version"] != 1
            {
                return Err("incompatible RBP response");
            }
            self.enabled = accept.offer.signal_delta_v1;
        }
        Ok(())
    }

    pub fn compact(&mut self, report: &mut Value, now: Instant) {
        if !self.enabled {
            return;
        }
        if !ordinary(report) || !report["signal_path"].is_object() {
            self.base = None;
            return;
        }
        if self.base.as_ref().is_some_and(|(at, base)| {
            now.saturating_duration_since(*at) < Duration::from_secs(2)
                && same_stream(report, base)
                && base["signal_path"] == report["signal_path"]
        }) {
            if let Some(obj) = report.as_object_mut() {
                obj.remove("signal_path");
            }
        } else {
            self.revision = self.revision.wrapping_add(1).max(1);
            self.base = Some((now, report.clone()));
        }
        report["signal_revision"] = json!(self.revision);
    }
}

/// Use only a previously accepted report from this socket. A miss never
/// discards playback progress and never reuses a different track's signal.
pub fn restore_signal(report: &mut Value, endpoint: &Value) {
    let base = &endpoint["playback"];
    if report.get("signal_path").is_none()
        && ordinary(report)
        && endpoint["bridge_protocol"]["signal_delta_v1"] == true
        && report["endpoint_id"] == endpoint["id"]
        && report["signal_revision"]
            .as_u64()
            .is_some_and(|n| (1..=u32::MAX as u64).contains(&n))
        && report["signal_revision"] == base["signal_revision"]
        && same_stream(report, base)
        && base["signal_path"].is_object()
    {
        report["signal_path"] = base["signal_path"].clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accepted() -> Value {
        let register = json!({"protocol_version":1,"rbp":Offer::native(),
            "endpoint":{"id":"speaker","bridge_version":"1.0.0","kind":"network_player","capabilities":{
                "http_pull":true,"playback_instance":true,"continuous_pcm":true,
                "scheduled_start_v1":true,"scheduled_queue_v1":true,"group_output_v2":true,
                "group_output_final_v2":true,"measured_listens_v2":true,"host_clock_v1":true,
                "device_clock_v1":true,"programme_clock_v1":true}}});
        let mut e = register["endpoint"].clone();
        e["bridge_protocol"] = json!(negotiate(&register, &e).unwrap());
        e
    }

    #[test]
    fn group_depends_on_full_contract_not_driver_name() {
        let mut e = accepted();
        assert!(group_eligible(&e));
        e["bridge_protocol"] = Value::Null;
        assert!(!group_eligible(&e));
        e["kind"] = json!("alsa");
        assert!(!group_eligible(&e));
        for k in accepted()["capabilities"].as_object().unwrap().keys() {
            let mut e = accepted();
            e["capabilities"][k] = json!(false);
            assert!(!group_eligible(&e), "{k}");
        }
        for kind in ["android", "ios", "group", "browser"] {
            let mut e = accepted();
            e["kind"] = json!(kind);
            assert!(!group_eligible(&e));
        }
    }

    #[test]
    fn mixed_group_needs_explicit_pcm_contract() {
        let mut e = accepted();
        e["kind"] = json!("embedded");
        e["capabilities"]["embedded_pcm_v1"] = json!({});
        let req = json!({"protocol_version":1,"rbp":{"major":1,"minor":0,"transport":"pcm_pull"}});
        assert!(!negotiate(&req, &e).unwrap().group);
        e["capabilities"]["pcm_group_v1"] = json!(true);
        e["bridge_protocol"] = json!(negotiate(&req, &e).unwrap());
        assert!(group_eligible(&e));
        e["capabilities"]["programme_clock_v1"] = json!(false);
        assert!(!group_eligible(&e));
        assert!(!negotiate(&req, &e).unwrap().group);
    }

    #[test]
    fn explicit_offer_and_software_version_are_required() {
        let e = accepted();
        let mut request = json!({"protocol_version":1});
        assert_eq!(negotiate(&request, &e).unwrap_err(), "rbp_required");
        request["rbp"] = json!(Offer::native());
        for version in [
            Value::Null,
            json!("01.0.0"),
            json!("1.0"),
            json!("1.0.0\n"),
            json!(1),
        ] {
            let mut bad = e.clone();
            bad["bridge_version"] = version;
            assert_eq!(
                negotiate(&request, &bad).unwrap_err(),
                "invalid_bridge_version"
            );
        }
        for invalid in [
            Value::Null,
            json!({"major":2,"minor":0,"transport":"media_pull"}),
            json!({"major":1,"minor":0,"transport":"pcm_pull"}),
            json!({"major":1,"minor":0,"transport":"media_pull","signal_delta_v1":1}),
        ] {
            request["rbp"] = invalid;
            assert!(negotiate(&request, &e).is_err());
        }
        request["rbp"] = json!({"major":1,"minor":99,"transport":"media_pull","future":true});
        let response = negotiate(&request, &e).unwrap();
        assert!(response.negotiated && !response.offer.signal_delta_v1);
        assert_eq!(response.offer.minor, 0);
    }

    #[test]
    fn signal_delta_roundtrip_reconnect_identity_and_bytes() {
        let mut e = accepted();
        let mut encoder = SignalEncoder::default();
        let reply =
            json!({"endpoint_id":"speaker","protocol_version":1,"rbp":e["bridge_protocol"]});
        let mut v = json!({"type":"state","status":"playing","endpoint_id":"speaker","zone_id":"z",
            "core_playback_id":"p","track_id":"t","sample_rate":48000,"signal_path":{"processing":["x".repeat(512)]}});
        let now = Instant::now();
        encoder.compact(&mut v, now);
        assert!(v.get("signal_revision").is_none());
        assert!(encoder.registered(&reply, "other").is_err());
        encoder.registered(&reply, "speaker").unwrap();
        let (mut original, mut compact) = (0, 0);
        for i in 0..40 {
            let mut wire = v.clone();
            wire["frames"] = json!(i * 12000);
            original += wire.to_string().len();
            encoder.compact(&mut wire, now + Duration::from_millis(i * 250));
            compact += wire.to_string().len();
            assert_eq!(wire.get("signal_path").is_some(), i % 8 == 0);
            if i == 1 {
                for key in [
                    "core_playback_id",
                    "zone_id",
                    "track_id",
                    "stream_epoch",
                    "sample_rate",
                    "status",
                    "endpoint_id",
                    "signal_revision",
                ] {
                    let mut bad = wire.clone();
                    bad[key] = json!("other");
                    restore_signal(&mut bad, &e);
                    assert!(bad.get("signal_path").is_none(), "{key}");
                }
            }
            restore_signal(&mut wire, &e);
            assert_eq!(wire["signal_path"], v["signal_path"]);
            e["playback"] = wire;
        }
        println!("signal test: {original} -> {compact} bytes");
        assert!(compact * 2 < original);
        v["signal_path"]["gain_db"] = json!(-2);
        let mut next = v.clone();
        encoder.compact(&mut next, now + Duration::from_secs(10));
        assert!(next["signal_path"].is_object());
        encoder.registered(&reply, "speaker").unwrap();
        let mut first = v.clone();
        encoder.compact(&mut first, now + Duration::from_secs(10));
        assert!(first["signal_path"].is_object());
        encoder
            .registered(&json!({"endpoint_id":"speaker"}), "speaker")
            .unwrap_err();
        encoder.compact(&mut v, now + Duration::from_secs(10));
        assert!(v.get("signal_revision").is_none());
    }
}
