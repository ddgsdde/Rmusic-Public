//! A scheduled PCM member consumes the same plan and gate as a native media
//! member. PCM conversion belongs to Core; no decoder or DSP runs twice.
use super::*;
use crate::{
    embedded_bridge::{self, Format},
    render_media::Recipe,
};

const PREROLL_MS: u64 = 150;

pub(super) async fn prepare(
    s: &AppState,
    m: &Member,
    endpoint: &Value,
) -> ApiResult<(Value, Format)> {
    let z = &m.zone;
    let track = z.track.as_ref().ok_or_else(ApiError::missing)?;
    let album = crate::loudness::album_measurement(s, z, track, z.queue_index, &z.queue).await?;
    let recipe = Recipe::new(z, album)?;
    let format = embedded_bridge::select_format(
        s,
        z,
        track,
        &recipe,
        &endpoint["capabilities"]["embedded_pcm_v1"],
        &endpoint["output_config"],
    )
    .await?;
    let mut cmd = json!({
        "type":"prepare_start","group_queue":true,"measured_version":2,
        "endpoint_id":z.endpoint_id,"zone_id":z.id,"playback_id":m.playback_id,
        "track":{"id":track.id,"duration":track.duration},"position":z.position,
        "start":m.token,"min_buffer_frames":min_frames(format.rate_hz),
        "volume":z.volume,"muted":z.muted
    });
    let plan = m.token["plan_id"].as_str().ok_or_else(ApiError::missing)?;
    let generation = m.token["generation"]
        .as_u64()
        .ok_or_else(ApiError::missing)?;
    embedded_bridge::attach_stream(
        s,
        &mut cmd,
        z,
        track,
        recipe,
        format,
        Some((plan.into(), generation)),
    )
    .await?;
    Ok((cmd, format))
}

fn min_frames(rate: u32) -> u64 {
    (u64::from(rate) * PREROLL_MS).div_ceil(1000)
}

pub(super) fn buffer_ready(report: &Value, rate: u32) -> bool {
    report["buffered_frames"]
        .as_u64()
        .is_some_and(|n| n >= min_frames(rate) || (n > 0 && report["buffer_complete"] == true))
}

// RTT is a scheduling budget, never evidence of an audible phase error.
// Retain the firmware's 150 ms gate contract and let pulls continue filling
// while waiting for a common deadline, bounded by the existing prepare lease.
pub(super) fn lead_ns(estimates: &[Value], mixed: bool) -> u64 {
    let rtt = estimates
        .iter()
        .filter_map(|e| e["network_rtt_ns"].as_u64())
        .max()
        .unwrap_or(0);
    let base = 500_000_000 + 2 * rtt;
    if mixed {
        base + (4 * rtt).min(500_000_000)
    } else {
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixed_pcm_clock_and_preroll_limits() {
        let lead = |a, b| lead_ns(&[a, b].map(|v| json!({"network_rtt_ns":v})), true);
        assert_eq!(lead(4_236_132, 7_078_278), 542_469_668);
        assert_eq!(lead(10_000_000, 85_000_000), 1_010_000_000);
        assert_eq!(lead(500_000_000, 4_000_000), 2_000_000_000);
        assert!(!buffer_ready(&json!({"buffered_frames":7199}), 48000));
        assert!(buffer_ready(&json!({"buffered_frames":7200}), 48000));
        assert!(buffer_ready(
            &json!({"buffered_frames":18,"buffer_complete":true}),
            48000
        ));
        assert!(!buffer_ready(
            &json!({"buffered_frames":0,"buffer_complete":true}),
            48000
        ));
    }
}
