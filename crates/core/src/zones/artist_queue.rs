//! Fill the rest of an artist's platform catalog after the visible page starts.
use std::collections::HashSet;

use crate::{
    auth::Auth,
    error::ApiError,
    models::Zone,
    state::AppState,
};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
pub(super) struct Continuation {
    artist_id: String,
    provider: String,
    next_page: u32,
    sort: Option<String>,
}

pub(super) fn changed() -> ApiError {
    ApiError(StatusCode::CONFLICT, "queue_changed".into(), "播放队列已改变".into())
}

pub(super) fn spawn(s: &AppState, auth: Auth, zone: &Zone, next: Continuation) {
    if next.artist_id.is_empty() || next.artist_id.len() > 256
        || !crate::connectors::valid_id(&next.provider)
        || !crate::accounts::scope::online_allowed(&next.provider)
        || !zone.queue.iter().any(|track| track.source == next.provider)
        || !(2..=10000).contains(&next.next_page)
    {
        return;
    }
    let s = s.clone();
    let zone = zone.clone();
    let scope = crate::accounts::scope::current();
    tokio::spawn(crate::traffic::BACKGROUND.scope(true, async move {
        let work = fill(s, auth, zone, next);
        let result = if let Some(scope) = scope {
            crate::accounts::scope::REQUEST.scope(scope, work).await
        } else { work.await };
        if let Err(error) = result {
            if error.1 != "queue_changed" {
                tracing::warn!(code = %error.1, "artist queue continuation stopped");
            }
        }
    }));
}

async fn fill(s: AppState, auth: Auth, zone: Zone, next: Continuation) -> Result<(), ApiError> {
    let mut seen: HashSet<String> = zone.queue.iter().map(|track| track.id.clone()).collect();
    let mut count = zone.queue.len();
    let mut page = next.next_page;
    let mut revision = zone.queue_revision;
    while count < 10000 {
        if !s.zones.read().await.get(&zone.id).is_some_and(|z| z.queue_revision == revision) {
            break;
        }
        let data = crate::catalog_detail::artist_queue_page(
            &s, auth.clone(), next.artist_id.clone(), next.provider.clone(), next.sort.clone(), page,
        ).await?;
        if data["page"].as_u64() != Some(u64::from(page)) || data["matched"] != true {
            break;
        }
        let remaining = 10000 - count;
        let ids: Vec<_> = data["items"].as_array().into_iter().flatten()
            .filter(|track| track["available"] != false && track["source"] == next.provider)
            .filter_map(|track| track["id"].as_str())
            .filter(|id| seen.insert((*id).to_owned()))
            .take(remaining)
            .map(str::to_owned)
            .collect();
        if !ids.is_empty() {
            let request = super::Queue {
                track_ids: ids, queue_index: None, insertion_index: None, shuffle: None,
                online_radio: None, play_next: false, artist_continuation: None,
            };
            let updated = super::queue_change(&s, auth.clone(), zone.id.clone(), request, true, Some(revision)).await?.0;
            revision = updated.queue_revision;
            count = updated.queue.len();
        }
        let Some(cursor) = data["next_page"].as_u64().and_then(|value| u32::try_from(value).ok())
            .filter(|cursor| *cursor > page && *cursor <= 10000) else { break; };
        page = cursor;
    }
    Ok(())
}
