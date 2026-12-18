use crate::{models::Zone, state::AppState};
use serde_json::Value;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const RETENTION: Duration = Duration::from_secs(30 * 60);

pub(crate) struct BufferedAndroid {
    owner: String,
    playback_id: String,
    track_id: String,
    suspended_at: i64,
    intent: uuid::Uuid,
    created: Instant,
}

async fn enabled(s: &AppState, endpoint: &str) -> bool {
    s.endpoints.read().await.get(endpoint).is_some_and(|e| {
        e["kind"] == "android" && e["capabilities"]["buffered_android_resume"] == true
    })
}

// Both transitions are serialized with zone controls. Any intervening control wins.
pub(super) async fn remember(s: &AppState, owner: &str, old: &Zone) {
    let (Some(playback_id), Some(track)) = (&old.playback_id, &old.track) else { return };
    if old.status != "playing" || !enabled(s, &old.endpoint_id).await { return; }
    let Some(suspended_at) = s.zones.read().await.get(&old.id).map(|z| z.updated_at) else { return };
    let mut pending = s.buffered_android.lock().await;
    pending.retain(|_, marker| marker.created.elapsed() <= RETENTION);
    pending.insert(old.id.clone(), BufferedAndroid {
        owner: owner.to_owned(),
        playback_id: playback_id.clone(),
        track_id: track.id.clone(),
        suspended_at,
        intent: old.intent,
        created: Instant::now(),
    });
}

pub(super) async fn resume(s: &AppState, owner: &str, tx: &mpsc::Sender<Value>, request: &Value) -> bool {
    let (Some(id), Some(playback), Some(track), Some(position), Some(status)) = (
        request["zone_id"].as_str(), request["playback_id"].as_str(), request["track_id"].as_str(),
        request["position"].as_f64(), request["status"].as_str(),
    ) else { return false };
    if !position.is_finite() || position < 0. || !matches!(status, "playing" | "paused") { return false; }
    let _lock = s.zone_lock.lock().await;
    let Some(mut zone) = s.zones.read().await.get(id).cloned() else { return false };
    if !s.bridges.read().await.get(&zone.endpoint_id).is_some_and(|socket| socket.same_channel(tx))
        || !enabled(s, &zone.endpoint_id).await { return false; }
    if zone.track.as_ref().is_none_or(|t| t.id != track) || zone.preparing.is_some() { return false; }
    // A reply might have been lost when Wi-Fi and mobile data switched again.
    if zone.playback_id.as_deref() == Some(playback) && zone.status == status { return true; }
    let applies = s.buffered_android.lock().await.get(id).is_some_and(|marker| {
        marker.owner == owner && marker.playback_id == playback && marker.track_id == track
            && marker.created.elapsed() <= RETENTION && marker.suspended_at == zone.updated_at
            && marker.intent == zone.intent && zone.status == "paused" && zone.playback_id.is_none()
    });
    if !applies { return false; }
    let duration = zone.track.as_ref().map_or(0., |t| t.duration);
    let position = if duration > 0. { position.min(duration) } else { position };
    zone.position = zone.position.max(position);
    zone.status = status.into();
    zone.playback_id = Some(playback.into());
    zone.updated_at = chrono::Utc::now().timestamp_millis();
    if let Err(error) = s.save_zone(zone.clone()).await {
        tracing::warn!(%error, zone_id = id, "failed to resume buffered Android playback");
        return false;
    }
    s.buffered_android.lock().await.remove(id);
    if status == "playing" {
        let _ = crate::stats::record_progress(s, &zone).await;
        crate::autoplay::prepare(s, &zone).await;
    }
    true
}
