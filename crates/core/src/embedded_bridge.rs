//! Ticketed PCM for single outputs and scheduled groups. Device telemetry is independent of playback.
use crate::{
    error::{ApiError, ApiResult},
    models::{Track, Zone},
    render_media::Recipe,
    state::AppState,
};
use rmusic_audio::output::OutputLimits;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::mpsc;

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
pub(crate) struct Format {
    pub(crate) rate_hz: u32,
    bits: u16,
    channels: u16,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Capabilities {
    profiles: Vec<Format>,
    rates_hz: Vec<u32>,
    formats: Vec<String>,
    channels: Vec<u16>,
}

impl Capabilities {
    fn parse(value: &Value) -> ApiResult<Self> {
        let invalid = || ApiError::bad("embedded_pcm_v1 需要有效的 PCM 格式组合");
        let mut c: Self = serde_json::from_value(value.clone()).map_err(|_| invalid())?;
        let count = c
            .rates_hz
            .len()
            .saturating_mul(c.formats.len())
            .saturating_mul(c.channels.len());
        if c.profiles.is_empty() {
            if !(1..=128).contains(&count) {
                return Err(invalid());
            }
            for format in &c.formats {
                let bits = match format.as_str() {
                    "s16le" => 16,
                    "s24le" => 24,
                    "s32le" => 32,
                    _ => return Err(invalid()),
                };
                for &rate_hz in &c.rates_hz {
                    for &channels in &c.channels {
                        c.profiles.push(Format {
                            rate_hz,
                            bits,
                            channels,
                        });
                    }
                }
            }
        } else if !c.rates_hz.is_empty() || !c.formats.is_empty() || !c.channels.is_empty() {
            return Err(invalid());
        }
        if c.profiles.len() > 128
            || c.profiles.iter().any(|f| {
                !(8000..=768000).contains(&f.rate_hz)
                    || !matches!(f.bits, 16 | 24 | 32)
                    || !matches!(f.channels, 1 | 2)
            })
        {
            return Err(invalid());
        }
        Ok(c)
    }

    fn within(&self, limits: &OutputLimits) -> impl Iterator<Item = Format> + '_ {
        let (rate, bits, channels) = (
            limits.max_sample_rate,
            limits.max_bit_depth,
            limits.channels,
        );
        self.profiles.iter().copied().filter(move |f| {
            rate.is_none_or(|max| f.rate_hz <= max)
                && bits.is_none_or(|max| f.bits <= max)
                && channels.is_none_or(|count| f.channels == count)
        })
    }

    fn select(
        &self,
        track: &Track,
        dsp_rate: Option<u32>,
        limits: &OutputLimits,
    ) -> ApiResult<Format> {
        // Online queue snapshots can predate the file probe. Ignore unverified hints.
        let observed = &track.provider_data["source_audio"];
        let verified = observed["verified"] == true;
        let field = |primary: u32, key: &str, fallback: u32| {
            if primary != 0 {
                return primary;
            }
            observed[key]
                .as_u64()
                .filter(|&n| verified && n > 0)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(fallback)
        };
        let bits = field(track.bit_depth, "bit_depth", 0);
        let channels = field(track.channels, "channels", 2);
        let rate = dsp_rate.unwrap_or_else(|| field(track.sample_rate, "sample_rate", 0));
        // Keep the native clock and precision when possible. The legacy
        // allow_conversion flag never expands the hardware profile list.
        let native = self
            .within(limits)
            .filter(|f| {
                bits != 1
                    && f.rate_hz == rate
                    && u32::from(f.bits) >= bits
                    && u32::from(f.channels) >= channels
            })
            .min_by_key(|f| {
                (
                    f.channels,
                    if bits == 0 { u16::MAX - f.bits } else { f.bits },
                )
            });
        native
            .or_else(|| {
                self.within(limits)
                    .max_by_key(|f| (f.rate_hz, f.bits, f.channels))
            })
            .ok_or_else(|| ApiError::bad("设备上报的 PCM 格式与输出限制不兼容，请调整上限或声道"))
    }
}

pub(crate) fn check_limits(profile: &Value, limits: &OutputLimits) -> ApiResult<()> {
    let caps = Capabilities::parse(profile)?;
    if limits
        .max_sample_rate
        .is_some_and(|max| caps.profiles.iter().all(|f| f.rate_hz < max))
        || limits
            .max_bit_depth
            .is_some_and(|max| caps.profiles.iter().all(|f| f.bits < max))
        || limits.max_dsd_rate.is_some()
        || caps.within(limits).next().is_none()
    {
        return Err(ApiError::bad(
            "输出上限超出硬件能力，或没有符合设置的 PCM 格式",
        ));
    }
    Ok(())
}

pub(crate) fn register(endpoint: &mut Value) -> ApiResult<bool> {
    let Some(obj) = endpoint.as_object_mut() else {
        return Ok(false);
    };
    obj.remove("device_telemetry");
    obj.remove("stream_epoch");
    let Some(profile) = endpoint["capabilities"].get("embedded_pcm_v1") else {
        return Ok(false);
    };
    let parsed = Capabilities::parse(profile)?;
    let caps = &mut endpoint["capabilities"];
    // The inventory only has per-axis choices. Playback always checks whole tuples.
    use std::collections::BTreeSet;
    caps["sample_rates"] = json!(parsed
        .profiles
        .iter()
        .map(|f| f.rate_hz)
        .collect::<BTreeSet<_>>());
    caps["bit_depths"] = json!(parsed
        .profiles
        .iter()
        .map(|f| f.bits)
        .collect::<BTreeSet<_>>());
    for key in [
        "playback_instance",
        "http_pull",
        "media_url_api_relative",
        "core_pcm_dsp_v1",
    ] {
        caps[key] = json!(true);
    }
    // A partial implementation cannot accept scheduled commands, including
    // direct /sync/starts calls. Never infer support from the firmware version.
    let group = rmusic_remote::bridge_protocol::group_contract(endpoint);
    let caps = &mut endpoint["capabilities"];
    for key in [
        "continuous_pcm",
        "scheduled_start_v1",
        "scheduled_queue_v1",
        "group_output_v2",
        "group_output_final_v2",
        "programme_clock_v1",
        "measured_listens_v2",
        "host_clock_v1",
        "device_clock_v1",
    ] {
        if !group {
            caps[key] = json!(false);
        }
    }
    for key in [
        "programme_clock_v2",
        "group_rate_lease_v1",
        "pcm_rate_adjustment_v1",
        "continuous_recovery",
        "strict_sync",
        "gapless",
        "continuous_queue_refresh",
    ] {
        caps[key] = json!(false);
    }
    for key in ["ready_playback_id", "playback"] {
        endpoint.as_object_mut().unwrap().remove(key);
    }
    Ok(true)
}

#[derive(Clone)]
pub(crate) struct Grant {
    group: Option<(String, u64)>,
    endpoint: String,
    zone: String,
    playback: String,
    epoch: u64,
    format: Format,
    start: f64,
}

impl Grant {
    pub(crate) async fn validate(
        &self,
        s: &AppState,
        id: &str,
        owner: &str,
        epoch: u64,
        rate_hz: u32,
        bits: u16,
        channels: u16,
        start: f64,
    ) -> ApiResult<()> {
        if self.epoch != epoch
            || self.start != start
            || self.format
                != (Format {
                    rate_hz,
                    bits,
                    channels,
                })
        {
            return Err(ApiError::forbidden());
        }
        let _lock = s.zone_lock.lock().await;
        if let Some((plan, generation)) = &self.group {
            // During pre-roll the public zone is still stopped. Only the live
            // schedule may authorize a reserved occurrence, never the track ID alone.
            let context = crate::sync_start::queue::pcm_context(
                s,
                plan,
                &self.zone,
                &self.endpoint,
                &self.playback,
                id,
            )
            .await;
            if context != Some((*generation, self.format))
                || !s
                    .bridge_owners
                    .read()
                    .await
                    .get(&self.endpoint)
                    .is_some_and(|v| v == owner)
            {
                return Err(ApiError::forbidden());
            }
            return Ok(());
        }
        let active = s.zones.read().await.get(&self.zone).is_some_and(|z| {
            z.endpoint_id == self.endpoint
                && z.playback_id.as_ref() == Some(&self.playback)
                && matches!(z.status.as_str(), "playing" | "paused")
                && z.track.as_ref().is_some_and(|t| t.id == id)
        });
        if !active
            || !s
                .bridge_owners
                .read()
                .await
                .get(&self.endpoint)
                .is_some_and(|v| v == owner)
            || !s
                .endpoints
                .read()
                .await
                .get(&self.endpoint)
                .is_some_and(|e| e["online"] == true && e["stream_epoch"] == epoch)
        {
            return Err(ApiError::forbidden());
        }
        Ok(())
    }
}

pub(crate) async fn command(
    s: &AppState,
    z: &Zone,
    kind: &str,
    profile: &Value,
    config: &Value,
) -> ApiResult<Value> {
    let mut cmd = json!({"type":kind,"endpoint_id":z.endpoint_id,"zone_id":z.id,
        "playback_id":z.playback_id,"track_id":z.track.as_ref().map(|t|&t.id),
        "position":z.position,"paused":z.status=="paused","volume":z.volume,"muted":z.muted});
    if !matches!(kind, "play" | "seek" | "dsp") || z.playback_id.is_none() {
        return Ok(cmd);
    }
    let track = z.track.as_ref().ok_or_else(ApiError::missing)?;
    let album = crate::loudness::album_measurement(s, z, track, z.queue_index, &z.queue).await?;
    let recipe = Recipe::new(z, album)?;
    let format = select_format(s, z, track, &recipe, profile, config).await?;
    attach_stream(s, &mut cmd, z, track, recipe, format, None).await?;
    Ok(cmd)
}

pub(crate) async fn select_format(
    s: &AppState,
    z: &Zone,
    track: &Track,
    recipe: &Recipe,
    profile: &Value,
    config: &Value,
) -> ApiResult<Format> {
    let capabilities = Capabilities::parse(profile)?;
    // A reconnecting bridge may send a stale or incomplete copy of the settings.
    // Core's saved limits take precedence, including after a restart.
    let id = z.endpoint_id.clone();
    let saved =
        s.db.run(move |db| {
            use rusqlite::OptionalExtension;
            Ok(db
                .query_row(
                    "SELECT config FROM output_settings WHERE id=?1",
                    [id],
                    |row| row.get::<_, String>(0),
                )
                .optional()?)
        })
        .await?;
    let limits: OutputLimits = match saved {
        Some(json) => serde_json::from_str(&json),
        None if config.is_object() => serde_json::from_value(config.clone()),
        None => Ok(OutputLimits::default()),
    }
    .map_err(|_| ApiError::bad("设备输出限制无效"))?;
    let target = recipe.dsp.sample_rate.filter(|_| recipe.dsp.enabled);
    // A download may have completed since the queue was created. Refresh only
    // missing facts, without changing the queue, track identity or access policy.
    let format = if track.source != "local"
        && (track.sample_rate == 0 || track.bit_depth == 0 || track.channels == 0)
        && track.provider_data["source_audio"]["verified"] != true
    {
        let mut current = crate::library::get_track(s, track.id.clone()).await?;
        if track.sample_rate != 0 {
            current.sample_rate = track.sample_rate;
        }
        if track.bit_depth != 0 {
            current.bit_depth = track.bit_depth;
        }
        if track.channels != 0 {
            current.channels = track.channels;
        }
        capabilities.select(&current, target, &limits)?
    } else {
        capabilities.select(track, target, &limits)?
    };
    Ok(format)
}

/// A ticket binds one queue occurrence to its selected hardware format.
/// The first stream starts at the requested position, successors start at zero.
pub(crate) async fn attach_stream(
    s: &AppState,
    cmd: &mut Value,
    z: &Zone,
    track: &Track,
    mut recipe: Recipe,
    format: Format,
    group: Option<(String, u64)>,
) -> ApiResult<()> {
    let owner = s
        .bridge_owners
        .read()
        .await
        .get(&z.endpoint_id)
        .cloned()
        .ok_or_else(ApiError::forbidden)?;
    let playback = cmd["playback_id"]
        .as_str()
        .ok_or_else(ApiError::forbidden)?
        .to_owned();
    let target = recipe.dsp.sample_rate.filter(|_| recipe.dsp.enabled);
    if target.is_some() {
        recipe.dsp.sample_rate = Some(format.rate_hz);
    }
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let epoch = NEXT.fetch_add(1, Ordering::Relaxed);
    let Format {
        rate_hz,
        bits,
        channels,
    } = format;
    let frame = (cmd["position"].as_f64().unwrap_or(0.) * f64::from(rate_hz)).round() as u64;
    let start = frame as f64 / f64::from(rate_hz);
    recipe.embedded = Some(Grant {
        endpoint: z.endpoint_id.clone(),
        zone: z.id.clone(),
        playback,
        group,
        epoch,
        format,
        start,
    });
    let token = s
        .ticket_with_recipe(
            format!("embedded-pcm:{}", track.id),
            120,
            Some(owner),
            Some(recipe),
        )
        .await;
    let id = url::form_urlencoded::byte_serialize(track.id.as_bytes())
        .collect::<String>()
        .replace('+', "%20");
    let path = format!("api/v1/native-pcm/{id}?ticket={token}&core_render=true&stream_epoch={epoch}&rate={rate_hz}&bits={bits}&channels={channels}&start={start}");
    cmd["stream_epoch"] = json!(epoch);
    cmd["start_frame"] = json!(frame);
    cmd["stream"] = json!({"path":path,"rate_hz":rate_hz,"bits":bits,"channels":channels,"format":format!("s{bits}le")});
    Ok(())
}

// Activate only when a reserved command actually leaves the queue (transfer can roll back).
pub(crate) async fn activate(s: &AppState, tx: &mpsc::Sender<Value>, cmd: &Value) -> bool {
    let Some(id) = cmd["endpoint_id"].as_str() else {
        return false;
    };
    let _lock = s.zone_lock.lock().await;
    if !s
        .bridges
        .read()
        .await
        .get(id)
        .is_some_and(|current| current.same_channel(tx))
    {
        return false;
    }
    let mut endpoints = s.endpoints.write().await;
    let Some(e) = endpoints.get_mut(id) else {
        return false;
    };
    if !e["capabilities"]["embedded_pcm_v1"].is_object() {
        return false;
    }
    e["stream_epoch"] = cmd["stream_epoch"].clone();
    e["ready_playback_id"] = Value::Null;
    e["playback"] = Value::Null;
    true
}

fn snapshot(data: &Value) -> Option<Value> {
    let mut out = json!({});
    for (key, min, max) in [
        ("battery_percent", 0, 100),
        ("wifi_rssi_dbm", -127, 0),
        ("buffer_ms", 0, 600_000),
        ("underruns", 0, u32::MAX as i64),
        ("output_rate_hz", 8000, 768000),
        ("output_bits", 1, 32),
        ("slot_bits", 1, 64),
        ("channels", 1, 32),
        ("uptime_s", 0, u32::MAX as i64),
    ] {
        if let Some(n) = data[key].as_i64().filter(|n| (min..=max).contains(n)) {
            out[key] = json!(n);
        }
    }
    if let Some(b) = data["charging"].as_bool() {
        out["charging"] = json!(b);
    }
    for key in ["firmware", "model"] {
        if let Some(v) = data[key]
            .as_str()
            .filter(|v| !v.trim().is_empty() && v.len() <= 64 && !v.chars().any(char::is_control))
        {
            out[key] = json!(v);
        }
    }
    if out.as_object()?.is_empty() {
        return None;
    }
    out["reported_at_ms"] = json!(chrono::Utc::now().timestamp_millis());
    Some(out)
}

pub(crate) async fn telemetry(s: &AppState, tx: &mpsc::Sender<Value>, v: &Value) {
    let Some(id) = v["endpoint_id"].as_str() else {
        return;
    };
    let Some(state) = snapshot(&v["state"]) else {
        return;
    };
    let bridges = s.bridges.read().await;
    if !bridges
        .get(id)
        .is_some_and(|current| current.same_channel(tx))
    {
        return;
    }
    let mut endpoints = s.endpoints.write().await;
    let Some(e) = endpoints.get_mut(id) else {
        return;
    };
    if e["device_telemetry"]["reported_at_ms"]
        .as_i64()
        .is_some_and(|last| (0..1000).contains(&(chrono::Utc::now().timestamp_millis() - last)))
    {
        return;
    }
    e["device_telemetry"] = state.clone();
    s.emit("device_telemetry", json!({"endpoint_id":id,"state":state}));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_bridge_registration_and_telemetry_are_independent() {
        let mut legacy = json!({"id":"desktop","capabilities":{"http_pull":true}});
        let before = legacy.clone();
        assert!(!register(&mut legacy).unwrap());
        assert_eq!(legacy, before);
        for value in [
            json!({}),
            json!(true),
            json!({"rates_hz":[900000],"formats":["s24le"],"channels":[2]}),
            json!({"profiles":[{"rate_hz":44100,"bits":20,"channels":2}]}),
        ] {
            assert!(Capabilities::parse(&value).is_err());
        }
        assert!(snapshot(
            &json!({"battery_percent":101,"wifi_rssi_dbm":-200,"output_rate_hz":999999,"unknown":3})
        )
        .is_none());
        let state = snapshot(&json!({"charging":true,"battery_percent":-1,"buffer_ms":0})).unwrap();
        assert!(state.get("battery_percent").is_none());
        assert_eq!(state["buffer_ms"], 0);
    }

    #[test]
    fn embedded_bridge_uses_verified_header_when_queue_format_is_missing() {
        let caps = Capabilities::parse(&json!({"allow_conversion":false, "rates_hz":[44100,48000],
            "formats":["s16le"], "channels":[2]}))
        .unwrap();
        let limits = OutputLimits::default();
        let mut track: Track = serde_json::from_value(json!({"id":"x","title":"","artist":"","album":"","album_artist":"",
          "duration":30,"track_number":0,"disc_number":0,"source":"provider","format":"unknown","sample_rate":0,
          "bit_depth":0,"channels":0,"bitrate":0,"recording_id":"","available":true,"created_at":0,
          "provider_data":{"source_audio":{"verified":true,"basis":"source_header","format":"alac","sample_rate":44100,"bit_depth":16}}})).unwrap();
        assert_eq!(caps.select(&track, None, &limits).unwrap().rate_hz, 44100);
        track.bit_depth = 24;
        assert_eq!(caps.select(&track, None, &limits).unwrap().rate_hz, 48000);
        track.bit_depth = 0;
        track.provider_data["source_audio"]["verified"] = json!(false);
        assert_eq!(caps.select(&track, None, &limits).unwrap().rate_hz, 48000);
    }

    #[test]
    fn embedded_bridge_selects_complete_profiles_under_manual_limits() {
        let caps = Capabilities::parse(&json!({"profiles":[
          {"rate_hz":44100,"bits":16,"channels":2},
          {"rate_hz":48000,"bits":24,"channels":2},
          {"rate_hz":96000,"bits":16,"channels":2}
        ]}))
        .unwrap();
        let mut track:Track=serde_json::from_value(json!({"id":"x","title":"","artist":"","album":"","album_artist":"",
          "duration":30,"track_number":0,"disc_number":0,"source":"local","format":"flac","sample_rate":96000,
          "bit_depth":24,"channels":2,"bitrate":0,"recording_id":"","available":true,"created_at":0})).unwrap();
        let mut limits = OutputLimits::default();
        let select = |track: &Track, dsp, limits: &OutputLimits| {
            let f = caps.select(track, dsp, limits).unwrap();
            (f.rate_hz, f.bits, f.channels)
        };
        assert_eq!(select(&track, None, &limits), (96000, 16, 2));
        assert_eq!(select(&track, Some(48000), &limits), (48000, 24, 2));
        track.sample_rate = 192000;
        limits.max_sample_rate = Some(48000);
        assert_eq!(select(&track, None, &limits), (48000, 24, 2));
        limits.max_bit_depth = Some(16);
        assert_eq!(select(&track, Some(192000), &limits), (44100, 16, 2));
        track.sample_rate = 44100;
        track.bit_depth = 16;
        assert_eq!(
            select(&track, None, &OutputLimits::default()),
            (44100, 16, 2)
        );
        track.sample_rate = 32000;
        assert_eq!(select(&track, None, &limits), (44100, 16, 2));
        limits.channels = Some(1);
        assert!(caps.select(&track, None, &limits).is_err());
    }
}
