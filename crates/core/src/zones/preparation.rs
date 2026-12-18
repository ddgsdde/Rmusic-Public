//! Download-first admission for a selected zone track.
use super::*;
use crate::{media, models::ZonePreparation};
use std::time::Duration;
use tokio::sync::{watch, Mutex, MutexGuard};
use tokio_util::sync::CancellationToken;

pub(crate) struct NextOriginal {
    track_id: String,
    cancel: CancellationToken,
}

pub(crate) async fn cancel_prefetch(s: &AppState, id: &str) {
    if let Some(next) = s.next_originals.lock().await.remove(id) {
        next.cancel.cancel();
    }
}

pub(crate) async fn prefetch_next(s: &AppState, zone: &Zone) {
    let candidate = if zone.status == "playing" && zone.repeat != "one" {
        zone.queue.get(zone.queue_index + 1).or_else(|| {
            (zone.repeat == "all" && !zone.shuffle).then(|| zone.queue.first()).flatten()
        }).filter(|next| next.source != "local" && zone.track.as_ref().is_some_and(|current| current.id != next.id))
    } else {
        None
    };
    let mut pending = s.next_originals.lock().await;
    if let Some(previous) = pending.get(&zone.id) {
        if candidate.is_some_and(|next| next.id == previous.track_id)
            || zone.preparing.as_ref().is_some_and(|preparing| preparing.track_id == previous.track_id) {
            // A selected next track can finish its existing download before playback admission.
            return;
        }
        previous.cancel.cancel();
        pending.remove(&zone.id);
    }
    let Some(track) = candidate else { return; };
    let cancel = CancellationToken::new();
    pending.insert(zone.id.clone(), NextOriginal { track_id: track.id.clone(), cancel: cancel.clone() });
    drop(pending);
    let (s, id, track) = (s.clone(), zone.id.clone(), track.clone());
    tokio::spawn(async move {
        // A quick skip can invalidate the next track before it needs an upstream slot.
        tokio::select! {
            _ = cancel.cancelled() => return,
            _ = tokio::time::sleep(Duration::from_millis(180)) => {},
        }
        if !matches!(crate::accounts::scope::zone_policy(&s, &id).await, Ok(None)) {
            return;
        }
        let first = crate::cache_policy::download_first(&s, &track.source).await;
        let quality = crate::catalog::quality(&s, &track.source).await;
        if first {
            if let Some(options) = crate::connectors::original_downloads(&s, &track.source).await {
                if options.configured(&s, &track.source).await > 1 {
                    media::prefetch_original(&s, track.clone(), &quality, &cancel).await;
                }
            }
        }
        if track.sample_rate > 0 || cancel.is_cancelled() { return; }
        let known = &track.provider_data["source_audio"];
        let observed = if known["verified"] == true && known["sample_rate"].as_u64().unwrap_or(0) > 0 {
            known.clone()
        } else {
            let result = tokio::select! {
                _ = cancel.cancelled() => return,
                result = crate::catalog::next_audio(&s, &track, &quality, !first) => result,
            };
            let Ok(Some(observed)) = result else {return};
            observed
        };
        let _guard = s.zone_lock.lock().await;
        if cancel.is_cancelled() {return;}
        let mut zones = s.zones.write().await;
        let Some(zone) = zones.get_mut(&id) else {return};
        let mut changed = false;
        for item in &mut zone.queue {
            if item.id == track.id && item.source == track.source && item.sample_rate == 0 {
                changed |= crate::source_observation::apply(item, &observed);
            }
        }
        if changed {
            zone.queue_revision = zone.queue_revision.saturating_add(1);
            s.emit("zones_changed", json!({"id":id, "queue_revision":zone.queue_revision}));
        }
    });
}

pub(crate) async fn supersede(s: &AppState, id: &str) -> uuid::Uuid {
    let intent = uuid::Uuid::new_v4();
    if let Some(zone) = s.zones.write().await.get_mut(id) {
        zone.intent = intent;
        if let Some(preparing) = zone.preparing.take() {
            preparing.cancel.cancel();
            s.emit("zones_changed", json!({"id":id}));
            s.emit("zone_preparing", json!({"zone_id":id,"preparing":null}));
        }
    }
    intent
}

pub(crate) struct Admission<'a> {
    pub lock: MutexGuard<'a, ()>,
    pub cached: Option<media::Active>,
    pub staged: bool,
}

async fn download_first(s: &AppState, track: &crate::models::Track) -> bool {
    let source = track.provider_data["cached_from"]["source"].as_str()
        .filter(|_| track.source == "local").unwrap_or(&track.source);
    crate::cache_policy::download_first(s, source).await
}

pub(crate) async fn wait<'a>(
    s: &'a AppState,
    gate: &'a Mutex<()>,
    lock: MutexGuard<'a, ()>,
    old: &Zone,
    zone: &mut Zone,
    finish_reason: Option<&str>,
) -> ApiResult<Admission<'a>> {
    let Some(track) = zone.track.as_ref() else {
        return Ok(Admission {
            lock,
            cached: None,
            staged: false,
        });
    };
    if !download_first(s, track).await {
        return Ok(Admission {
            lock,
            cached: None,
            staged: false,
        });
    }
    let was_local = track.source == "local";
    let track = crate::library::get_track(s, track.id.clone()).await?;
    if track.source == "local" {
        return Ok(Admission {
            lock,
            cached: None,
            staged: false,
        });
    }
    if was_local {
        zone.track = Some(track.clone());
        if let Some(item) = zone.queue.get_mut(zone.queue_index).filter(|item| item.id == track.id) {
            *item = track.clone();
        }
    }
    let cache_only = if let Some(policy) = crate::accounts::scope::zone_policy(s, &zone.id).await? {
        crate::accounts::scope::track(s, &policy, &track.id).await?;
        !policy.providers.contains(&track.source)
    } else {
        false
    };
    let quality = if cache_only {
        "cached".into()
    } else {
        crate::catalog::quality(s, &track.source).await
    };
    if let Some(cached) = media::retain_for_playback(s, &track, &quality, cache_only).await? {
        return Ok(Admission {
            lock,
            cached: Some(cached),
            staged: false,
        });
    }
    if cache_only {
        return Err(media::authorized_cache_missing());
    }
    if crate::device_groups::by_zone(s, &zone.id).await?.is_none() {
        super::processing_allowed(s, zone).await?;
    }
    if let Some(reason) = finish_reason {
        if old.playback_id.is_some() || old.status == "playing" {
            crate::stats::finish(s, old, reason).await?;
        }
    }
    super::dispatch(s, old, "stop").await?;
    crate::autoplay::cancel(s, &zone.id).await;

    let intent = supersede(s, &zone.id).await;
    zone.intent = intent;
    let cancel = tokio_util::sync::CancellationToken::new();
    let status = std::mem::replace(&mut zone.status, "stopped".into());
    let playback = zone.playback_id.take();
    zone.preparing = Some(ZonePreparation {
        track_id: track.id.clone(),
        title: track.title.clone(),
        status: "downloading",
        downloaded_bytes: 0,
        total_bytes: None,
        cancel: cancel.clone(),
    });
    zone.updated_at = chrono::Utc::now().timestamp_millis();
    s.save_zone_action(zone, Some("stop")).await?;
    s.emit(
        "zone_preparing",
        json!({"zone_id":zone.id,"preparing":zone.preparing}),
    );
    drop(lock);

    let (progress, mut updates) = watch::channel((0, 0));
    let zone_id = zone.id.clone();
    let download = async {
        if old.preparing.is_some() {
            let prefetching = s.next_originals.lock().await.get(&zone_id)
                .is_some_and(|next| next.track_id == track.id);
            if !prefetching {
                // Let a burst of track switches settle before opening another full download.
                tokio::select! {
                    _ = cancel.cancelled() => return Err(ApiError(
                        StatusCode::CONFLICT, "zone_preparation_superseded".into(), "播放准备已被新的操作取消".into(),
                    )),
                    _ = tokio::time::sleep(Duration::from_millis(100)) => {},
                }
            }
        }
        media::prepare_download(s, track, &quality, &cancel, Some(&progress)).await
    };
    tokio::pin!(download);
    let mut report_interval = tokio::time::interval(std::time::Duration::from_millis(200));
    let result = loop {
        tokio::select! {
            result = &mut download => break result,
            _ = report_interval.tick() => {
                if !updates.has_changed().unwrap_or(false) { continue; }
                let (done, total) = *updates.borrow_and_update();
                let _lock = gate.lock().await;
                let mut zones = s.zones.write().await;
                if let Some(current) = zones.get_mut(&zone.id).filter(|z| z.intent == intent) {
                    if let Some(preparing) = &mut current.preparing {
                        preparing.downloaded_bytes = done;
                        preparing.total_bytes = Some(total);
                        s.emit("zone_preparing", json!({"zone_id":zone.id,"preparing":preparing}));
                    }
                }
            }
        }
    };

    let lock = gate.lock().await;
    let current = {
        let mut zones = s.zones.write().await;
        let current = zones
            .get_mut(&zone.id)
            .filter(|z| z.intent == intent && z.preparing.is_some())
            .ok_or_else(|| {
                ApiError(
                    StatusCode::CONFLICT,
                    "zone_preparation_superseded".into(),
                    "播放准备已被新的操作取消".into(),
                )
            })?;
        current.preparing = None;
        current.clone()
    };
    s.emit("zones_changed", json!({"id":zone.id}));
    if let Err(error) = &result {
        s.emit(
            "zone_preparing",
            json!({"zone_id":zone.id,"preparing":null,"error":{"code":error.1,"message":error.2}}),
        );
    } else {
        s.emit(
            "zone_preparing",
            json!({"zone_id":zone.id,"preparing":null}),
        );
    }
    let cached = result?;
    *zone = current;
    zone.status = status;
    zone.playback_id = playback;
    zone.updated_at = chrono::Utc::now().timestamp_millis();
    Ok(Admission {
        lock,
        cached: Some(cached),
        staged: true,
    })
}

/// Continue a bridge-initiated switch without occupying its socket reader during provider I/O.
pub(crate) async fn defer_output_switch(s: &AppState, old: &Zone, next: &Zone) -> bool {
    let Some(track) = next.track.as_ref() else { return false; };
    if !download_first(s, track).await {
        return false;
    }
    let mut next = next.clone();
    next.intent = supersede(s, &old.id).await;
    let old = old.clone();
    let s = s.clone();
    tokio::spawn(async move {
        let lock = s.zone_lock.lock().await;
        if !s
            .zones
            .read()
            .await
            .get(&old.id)
            .is_some_and(|z| z.intent == next.intent)
        {
            return;
        }
        let result = async {
            let Admission {
                lock: _lock,
                cached: _cached,
                ..
            } = wait(&s, &s.zone_lock, lock, &old, &mut next, None).await?;
            if let Err(error) = super::dispatch(&s, &next, "play").await {
                // The previous stream has already ended. Keep the selected
                // queue entry retryable, even when the cache hit skipped staging.
                next.status = "paused".into();
                next.playback_id = None;
                next.updated_at = chrono::Utc::now().timestamp_millis();
                s.save_zone_action(&mut next, Some("ended")).await?;
                return Err(error);
            }
            crate::stats::record_progress(&s, &next).await?;
            s.save_zone_action(&mut next, Some("ended")).await?;
            crate::autoplay::prepare(&s, &next).await;
            Ok::<_, ApiError>(())
        }
        .await;
        if let Err(error) = result {
            if error.1 != "zone_preparation_superseded" {
                s.emit(
                    "playback_error",
                    json!({"zone_id":old.id,"code":error.1,"message":error.2}),
                );
            }
        }
    });
    true
}
