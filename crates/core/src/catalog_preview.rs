//! Online catalog results are retained briefly for ID-based client actions.
use crate::{error::ApiResult, models::Track, state::AppState};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

const TTL: Duration = Duration::from_secs(30 * 60);
const CAPACITY: usize = 16_384;

#[derive(Clone)]
pub(crate) struct Preview {
    pub track: Track,
    pub generation: i64,
    expires: Instant,
}

#[derive(Default)]
pub(crate) struct Cache(HashMap<String, Preview>, HashMap<String, HashSet<String>>);

impl Cache {
    fn remove(&mut self, id: &str) {
        let Some(old) = self.0.remove(id) else { return };
        let t = old.track;
        for credit in crate::artist_credits::credits(&t.source, &t.artist, &t.provider_data) {
            if let Some(ids) = self.1.get_mut(&credit.id) {
                ids.remove(id);
                if ids.is_empty() { self.1.remove(&credit.id); }
            }
        }
    }

    fn insert(&mut self, tracks: &[Track], generation: i64) {
        let now = Instant::now();
        // Reads already reject expired entries. Sweep only under capacity pressure.
        if self.0.len() + tracks.len() > CAPACITY {
            let expired:Vec<_> = self.0.iter().filter(|(_, p)| p.expires <= now).map(|(id,_)| id.clone()).collect();
            for id in expired { self.remove(&id); }
        }
        for track in tracks {
            self.remove(&track.id);
            for credit in crate::artist_credits::credits(&track.source, &track.artist, &track.provider_data) {
                self.1.entry(credit.id).or_default().insert(track.id.clone());
            }
            self.0.insert(track.id.clone(), Preview { track: track.clone(), generation, expires: now + TTL });
        }
        if self.0.len() > CAPACITY {
            let excess = self.0.len() - CAPACITY;
            let mut oldest: Vec<_> = self.0.iter().map(|(id, entry)| (entry.expires, id.clone())).collect();
            oldest.select_nth_unstable(excess - 1);
            for (_, id) in oldest.into_iter().take(excess) {
                self.remove(&id);
            }
        }
    }

    fn get(&self, id: &str) -> Option<&Preview> {
        self.0.get(id).filter(|preview| preview.expires > Instant::now()
            && crate::accounts::scope::online_allowed(&preview.track.source))
    }
}

pub(crate) async fn remember(s: &AppState, source: &str, generation: i64, tracks: &[Track]) -> ApiResult<()> {
    crate::provider_session::validate(s, source, generation).await?;
    if !tracks.is_empty() {
        s.catalog_previews.lock().await.insert(tracks, generation);
    }
    Ok(())
}

pub(crate) async fn matching(s: &AppState, ids: &[String]) -> Vec<Preview> {
    let previews = s.catalog_previews.lock().await;
    let mut seen = HashSet::new();
    ids.iter().filter(|id| seen.insert(*id)).filter_map(|id| previews.get(id).cloned()).collect()
}

pub(crate) async fn track(s: &AppState, id: &str) -> ApiResult<Option<Track>> {
    let preview = s.catalog_previews.lock().await.get(id).cloned();
    let Some(preview) = preview else { return Ok(None); };
    if crate::provider_session::validate(s, &preview.track.source, preview.generation).await.is_err() {
        return Ok(None);
    }
    Ok(Some(preview.track))
}

pub(crate) async fn lookup(s: &AppState, id: &str) -> ApiResult<Option<Track>> {
    let Some((source, _)) = id.split_once(':').filter(|(source,key)| crate::connectors::valid_id(source)
        && !key.is_empty() && key.len() <= 256 && !key.chars().any(|c| c.is_whitespace() || c.is_control())) else {
        return Ok(None);
    };
    if !crate::accounts::scope::online_allowed(source) { return Ok(None); }
    let Ok(descriptor) = crate::connectors::manifest(s,source).await else { return Ok(None); };
    if !descriptor["capabilities"].as_array().is_some_and(|items| items.iter().any(|item| item=="track_lookup_v1")) {
        return Ok(None);
    }
    crate::plugin::check_enabled(s,source).await?;
    let epoch = crate::provider_session::start(s,source).await?;
    let response = s.plugin.call(source,"track_lookup",serde_json::json!({"track_id":id})).await?;
    let tracks = crate::plugin::validated_tracks(source, &serde_json::json!({"items":[response["track"]]}))?;
    let Some(track) = tracks.first().filter(|t| t.id==id) else {
        return Err(crate::error::ApiError::missing());
    };
    remember(s,source,epoch,&tracks).await?;
    Ok(Some(track.clone()))
}

/// Snapshot the selected previews before opening the caller's transaction.
pub(crate) async fn promote(s: &AppState, ids: &[String]) -> ApiResult<()> {
    let mut previews = matching(s, ids).await;
    let cached = previews.iter().map(|p| p.track.id.as_str()).collect::<HashSet<_>>();
    let unseen = ids.iter().filter(|id| id.contains(':') && !cached.contains(id.as_str())).cloned().collect::<Vec<_>>();
    if !unseen.is_empty() {
        let (saved, missing) = s.db.read(move |c| {
            let saved = c.prepare("SELECT id FROM tracks WHERE id IN (SELECT value FROM json_each(?1))")?
                .query_map([serde_json::to_string(&unseen)?], |r| r.get::<_,String>(0))?
                .collect::<rusqlite::Result<HashSet<_>>>()?;
            Ok((saved, unseen))
        }).await?;
        let mut loaded = Vec::new();
        for id in missing.iter().filter(|id| !saved.contains(*id)) {
            if lookup(s,id).await?.is_some() { loaded.push(id.clone()); }
        }
        previews.extend(matching(s,&loaded).await);
    }
    if previews.is_empty() { return Ok(()); }
    let promoted = s.db.run(move |c| {
        let tx = c.transaction()?;
        let mut inserted = false;
        let mut promoted = Vec::new();
        let mut sources = HashSet::new();
        for Preview { track, generation, .. } in previews {
            if !tx.query_row("SELECT EXISTS(SELECT 1 FROM tracks WHERE id=?1)", [&track.id], |r| r.get::<_, bool>(0))? {
                if sources.insert((track.source.clone(), generation)) {
                    crate::provider_session::check(&tx, &track.source, generation)?;
                }
                crate::library::upsert(&tx, &track, None, None, 0, 0, None, None)?;
                inserted = true;
            }
            promoted.push(track.id);
        }
        tx.commit()?;
        Ok((inserted,promoted))
    }).await?;
    {
        let mut cache = s.catalog_previews.lock().await;
        for id in &promoted.1 { cache.remove(id); }
    }
    if promoted.0 { s.emit("library", serde_json::json!({})); }
    Ok(())
}

pub(crate) async fn recording(s: &AppState, sample: &Track) -> ApiResult<Vec<Track>> {
    let Some(isrc) = crate::music_identity::isrc(&sample.provider_data) else { return Ok(vec![]); };
    let candidates = {
        let cache = s.catalog_previews.lock().await;
        cache.0.keys().filter_map(|id| cache.get(id)).filter(|p|
            crate::music_identity::isrc(&p.track.provider_data).as_ref() == Some(&isrc)).take(100).cloned().collect::<Vec<_>>()
    };
    active(s, candidates).await
}

// Profiles need a representative track per provider, not the entire discography.
// Check permissions and generations on read even when a credit is indexed.
pub(crate) async fn artist_anchors(s: &AppState, linked: &[String]) -> ApiResult<Vec<Track>> {
    let candidates = {
        let cache = s.catalog_previews.lock().await;
        let mut newest = HashMap::new();
        for entry in linked.iter().filter_map(|id| cache.1.get(id)).flatten().filter_map(|key| cache.get(key)) {
            let slot = newest.entry((&entry.track.source,entry.generation)).or_insert(entry);
            if entry.expires > slot.expires { *slot = entry; }
        }
        newest.into_values().cloned().collect()
    };
    active(s, candidates).await
}

pub(crate) async fn entity(s: &AppState, kind: &str, id: &str, seed: Option<&Track>) -> ApiResult<Vec<Track>> {
    let candidates = {
        let previews = s.catalog_previews.lock().await;
        previews.0.keys().filter_map(|key| previews.get(key)).filter(|entry| {
            let t = &entry.track;
            if kind == "album" {
                crate::artist_credits::release_key(&t.source, &t.provider_data).as_deref() == Some(id)
                    || seed.is_some_and(|seed| crate::music_identity::barcode(&seed.provider_data)
                        .is_some_and(|key| crate::music_identity::barcode(&t.provider_data).as_ref() == Some(&key)))
            } else {
                let credits = crate::artist_credits::credits(&t.source, &t.artist, &t.provider_data);
                credits.iter().any(|credit| credit.id == id)
                    || seed.is_some_and(|seed| crate::music_identity::same_performer_recording(seed, t, None))
            }
        }).take(400).cloned().collect::<Vec<_>>()
    };
    active(s, candidates).await
}

async fn active(s: &AppState, candidates: Vec<Preview>) -> ApiResult<Vec<Track>> {
    let mut active = HashMap::new();
    let mut result = Vec::new();
    for entry in candidates {
        let key = (entry.track.source.clone(), entry.generation);
        let valid = match active.get(&key) {
            Some(valid) => *valid,
            None => {
                let valid = crate::provider_session::validate(s, &key.0, key.1).await.is_ok();
                active.insert(key, valid);
                valid
            }
        };
        if valid { result.push(entry.track); }
    }
    result.sort_by(|a, b| (a.disc_number, a.track_number, &a.id).cmp(&(b.disc_number,b.track_number,&b.id)));
    Ok(result)
}
