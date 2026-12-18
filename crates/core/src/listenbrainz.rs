//! Public metadata only. Never send user IDs, provider IDs, playlists or listening events.
use crate::{models::Track, state::AppState};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};
use tokio::sync::Mutex;
use uuid::Uuid;

const ALGORITHM: &str = "session_based_days_7500_session_300_contribution_5_threshold_15_limit_50_skip_30_top_n_listeners_1000";
#[cfg(not(test))]
const METADATA: &str = "https://musicbrainz.org/ws/2/recording/";
#[cfg(not(test))]
const SIMILAR: &str = "https://labs.api.listenbrainz.org/similar-recordings/json";
#[derive(Clone, Debug)]
pub(crate) struct Song {
    pub title: String,
    pub artist: String,
}
#[derive(Default)]
pub(crate) struct Lookup {
    cache: Mutex<HashMap<String, (Instant, Vec<Song>)>>,
    gate: Mutex<Option<Instant>>,
    #[cfg(test)]
    pub fixture: std::sync::OnceLock<String>,
}
fn usable(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 200
        && !s.chars().any(char::is_control)
        && !s.contains("://")
        && !s.contains('\\')
        && !s.starts_with('/')
        && !matches!(
            s.to_lowercase().as_str(),
            "未知歌手" | "未知艺术家" | "unknown" | "unknown artist"
        )
}
fn exact(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}
fn recording(value: &Value, title: &str, artist: &str, duration: f64) -> Option<Uuid> {
    let rows = value["recordings"].as_array()?;
    rows.iter()
        .filter(|row| {
            exact(row["title"].as_str().unwrap_or(""), title)
                && row["artist-credit"].as_array().is_some_and(|credits| {
                    credits.iter().any(|credit| {
                        [credit["name"].as_str(), credit["artist"]["name"].as_str()]
                            .into_iter()
                            .flatten()
                            .any(|name| exact(name, artist))
                    })
                })
                && row["length"]
                    .as_f64()
                    .is_none_or(|ms| duration <= 0. || (ms / 1000. - duration).abs() <= 4.)
        })
        .filter_map(|row| Uuid::parse_str(row["id"].as_str()?).ok())
        .next()
}
fn parse(value: &Value, seed: Uuid) -> Vec<Song> {
    let mut seen = HashSet::new();
    let mut artists = HashMap::<String, usize>::new();
    let mut rows = value.as_array().cloned().unwrap_or_default();
    rows.sort_by_key(|row| std::cmp::Reverse(row["score"].as_i64().unwrap_or(0)));
    rows.into_iter()
        .filter_map(|r| {
            let mbid = Uuid::parse_str(r["recording_mbid"].as_str()?).ok()?;
            if mbid == seed || Uuid::parse_str(r["reference_mbid"].as_str()?).ok()? != seed {
                return None;
            }
            let title = r["recording_name"].as_str()?.trim();
            let artist = r["artist_credit_name"].as_str()?.trim();
            if !usable(title)
                || !usable(artist)
                || !seen.insert((title.to_lowercase(), artist.to_lowercase()))
            {
                return None;
            }
            let count = artists.entry(artist.to_lowercase()).or_default();
            if *count >= 2 {
                return None;
            }
            *count += 1;
            Some(Song {
                title: title.to_owned(),
                artist: artist.to_owned(),
            })
        })
        .take(8)
        .collect()
}

async fn get(s: &AppState, url: &str, params: &[(&str, &str)]) -> Option<Value> {
    let mut response = s
        .http
        .get(url)
        .query(params)
        .header(
            reqwest::header::USER_AGENT,
            concat!(
                "R-Music/",
                env!("CARGO_PKG_VERSION"),
                " (personal music library)"
            ),
        )
        .timeout(Duration::from_millis(2400))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let mut raw = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if raw.len() + chunk.len() > 512 * 1024 {
            return None;
        }
        raw.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&raw).ok()
}

pub(crate) async fn related(s: &AppState, track: &Track) -> Vec<Song> {
    if std::env::var("RMUSIC_LISTENBRAINZ").as_deref() == Ok("0") {
        return vec![];
    }
    let lookup = &s.listenbrainz;
    let artist = track.artist.split(" / ").next().unwrap_or("").trim();
    let title = track.title.trim();
    let embedded = track.provider_data["identifiers"]["musicbrainz"]["recording"][0]
        .as_str()
        .and_then(|v| Uuid::parse_str(v).ok());
    if embedded.is_none() && (!usable(title) || !usable(artist)) {
        return vec![];
    }
    let key = crate::auth::hash(&format!(
        "{embedded:?}\0{artist}\0{title}\0{:.0}",
        track.duration
    ));
    let mut cache = lookup.cache.lock().await;
    let now = Instant::now();
    cache.retain(|_, (until, _)| *until > now);
    if let Some((_, songs)) = cache.get(&key) {
        return songs.clone();
    }
    drop(cache);
    #[cfg(test)]
    let (metadata, similar) = match lookup.fixture.get() {
        Some(root) => (format!("{root}/recording"), format!("{root}/similar")),
        None => return vec![],
    };
    #[cfg(not(test))]
    let (metadata, similar) = (METADATA, SIMILAR);
    // One lookup at a time. Don't queue a foreground request behind a slow upstream.
    let Ok(mut last) = lookup.gate.try_lock() else {
        return vec![];
    };
    if last.is_some_and(|t| t.elapsed() < Duration::from_millis(1100)) {
        return vec![];
    }
    let fetch = async {
        let seed = if let Some(id) = embedded {
            id
        } else {
            *last = Some(Instant::now());
            let quote = |v: &str| v.replace('"', "\\\"");
            let query = format!(
                "recording:\"{}\" AND artist:\"{}\"",
                quote(title),
                quote(artist)
            );
            let raw = get(
                s,
                &metadata,
                &[("query", &query), ("fmt", "json"), ("limit", "5")],
            )
            .await?;
            recording(&raw, title, artist, track.duration)?
        };
        *last = Some(Instant::now());
        let raw = get(
            s,
            &similar,
            &[
                ("algorithm", ALGORITHM),
                ("recording_mbids", &seed.to_string()),
            ],
        )
        .await?;
        Some(parse(&raw, seed))
    };
    let songs = tokio::time::timeout(Duration::from_secs(4), fetch)
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    let ttl = if songs.is_empty() { 300 } else { 86400 };
    let mut cache = lookup.cache.lock().await;
    if cache.len() >= 256 {
        if let Some(old) = cache
            .iter()
            .min_by_key(|(_, v)| v.0)
            .map(|(k, _)| k.clone())
        {
            cache.remove(&old);
        }
    }
    cache.insert(
        key,
        (Instant::now() + Duration::from_secs(ttl), songs.clone()),
    );
    songs
}
