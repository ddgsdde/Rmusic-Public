//! Bounded search presentation. Identity comes from provider credits, never fuzzy merging.
use crate::models::Track;
use serde_json::{json, Value};
use std::collections::BTreeMap;
fn score(query: &str, value: &str) -> u32 {
    let value = value.trim().to_lowercase();
    if value == query {
        100
    } else if value.starts_with(query) {
        75
    } else if value.contains(query) {
        50
    } else {
        0
    }
}
fn track_relevance(query: &str, t: &Track) -> u32 {
    let title = score(query, &t.title);
    let artist = score(query, &t.artist);
    let album = score(query, &t.album);
    if title == 100 {
        1000
    } else if artist == 100 {
        900
    } else if album == 100 {
        850
    } else {
        title * 3 + artist * 2 + album
    }
}
pub fn present(query: &str, mut tracks: Vec<Track>, notice: Option<&str>) -> Value {
    let query = query.trim().to_lowercase();
    let mut seen = std::collections::HashSet::new();
    tracks.retain(|t| seen.insert(t.id.clone()));
    tracks.sort_by_cached_key(|t| (std::cmp::Reverse(track_relevance(&query, t)), t.source != "local"));
    let mut albums = BTreeMap::new();
    let mut album_keys = BTreeMap::<String, String>::new();
    let mut recording_groups = BTreeMap::<String, Vec<&Track>>::new();
    for track in &tracks {
        if let Some(id) = crate::music_identity::isrc(&track.provider_data) {
            recording_groups.entry(id).or_default().push(track);
        }
    }
    let mut artist_keys = BTreeMap::<String, String>::new();
    for variants in recording_groups.values() {
        for (i, first) in variants.iter().enumerate() {
            for peer in variants.iter().skip(i+1) {
                if first.source != peer.source && crate::music_identity::same_performer_recording(first, peer, None) {
                    let root = crate::artist_credits::credits(&first.source,&first.artist,&first.provider_data).remove(0).id;
                    let id = crate::artist_credits::credits(&peer.source,&peer.artist,&peer.provider_data).remove(0).id;
                    artist_keys.entry(id).or_insert(root);
                }
            }
        }
    }
    let mut artists = BTreeMap::new();
    for t in &tracks {
        let mut anchor = t.clone();
        // Cards share identity with the stored track; omit descriptions/lyrics from repeated payloads.
        anchor.provider_data = json!({});
        for key in [
            "artist_credits",
            "artist_ids",
            "release_id",
            "cached_from",
            "quality_hint",
        ] {
            if let Some(value) = t.provider_data.get(key) {
                anchor.provider_data[key] = value.clone();
            }
        }

        if !t.album.trim().is_empty() {
            let id = crate::artist_credits::release_key(&t.source, &t.provider_data)
                .unwrap_or_else(|| {
                    crate::auth::hash(&format!("{}\0{}\0{}", t.source, t.album_artist, t.album))
                });
            let id = crate::music_identity::barcode(&t.provider_data)
                .map(|barcode| album_keys.entry(barcode).or_insert_with(|| id.clone()).clone()).unwrap_or(id);
            let item = albums.entry(id.clone()).or_insert_with(||json!({"id":id,"title":t.album,"artist":t.album_artist,"source":t.source,"sources":[],"cover_url":t.cover_url,"track":anchor,"relevance":score(&query,&t.album)*3+score(&query,&t.album_artist)}));
            add_source(item, &t.source);
        }
        let credits = crate::artist_credits::credits(&t.source, &t.artist, &t.provider_data);
        // Unresolved combined captions are songs, not a new "combined artist" entity.
        if credits.len() == 1
            && t.artist.contains(" / ")
            && !t.provider_data["artist_credits"].is_array()
        {
            continue;
        }
        for credit in credits {
            // A song cover is not an artist portrait. Keep the portrait absent unless explicitly supplied.
            let portrait = t.provider_data["artist_credits"]
                .as_array()
                .and_then(|v| v.iter().find(|v| v["name"] == credit.name))
                .and_then(|v| v["image_url"].as_str())
                .or_else(|| {
                    ["provider_metadata"]
                        .into_iter()
                        .filter_map(|key| t.provider_data[key]["artists"].as_array())
                        .flatten()
                        .find(|v| v["name"].as_str() == Some(&credit.name))
                        .and_then(|v| v["image_url"].as_str())
                        .filter(|v| v.starts_with("https://"))
                });
            let id = artist_keys.get(&credit.id).unwrap_or(&credit.id);
            let item=artists.entry(id.clone()).or_insert_with(||json!({"strong_identity":credit.id!=crate::auth::hash(&credit.name),"image_url":portrait,"id":id,"name":credit.name,"source":t.source,"sources":[],"track":anchor,"relevance":score(&query,&credit.name)*3}));
            add_source(item, &t.source);
            if item["image_url"].is_null() {
                if let Some(url) = portrait {
                    item["image_url"] = json!(url);
                }
            }
        }
    }
    let strong = artists
        .values()
        .filter(|v| v["strong_identity"] == true)
        .map(|v| (v["source"].clone(), v["name"].clone()))
        .collect::<Vec<_>>();
    artists.retain(|_, v| {
        v["strong_identity"] == true
            || !strong
                .iter()
                .any(|(s, n)| s == &v["source"] && n == &v["name"])
    });
    let sort = |map: BTreeMap<String, Value>| {
        let mut rows: Vec<_> = map.into_values().collect();
        rows.sort_by_key(|v| std::cmp::Reverse(v["relevance"].as_u64().unwrap_or(0)));
        rows
    };
    let groups = recording_groups.into_iter().filter(|(_,tracks)|tracks.len() > 1)
        .map(|(isrc, variants)| json!({"isrc":isrc,"preferred_track_id":variants.iter().find(|track|track.source=="local"&&track.available).unwrap_or(&variants[0]).id,
            "track_ids":variants.iter().map(|track| &track.id).collect::<Vec<_>>()})).collect::<Vec<_>>();
    json!({"total":tracks.len(),"items":tracks,"albums":sort(albums),"artists":sort(artists),"notice":notice,"source":"mixed","bounded":true,"catalog_scope":"matched_tracks","recording_groups":groups})
}
fn add_source(item: &mut Value, source: &str) {
    let sources = item["sources"].as_array_mut().unwrap();
    if !sources.iter().any(|value| value == source) { sources.push(json!(source)); }
}
pub async fn artwork(
    s: &crate::state::AppState,
    mut value: Value,
) -> crate::error::ApiResult<Value> {
    let keys = [("artists", "artist"), ("albums", "album")].into_iter()
        .flat_map(|(field, kind)| value[field].as_array().into_iter().flatten()
            .map(move |item| json!([kind,item["id"]]))).collect::<Vec<_>>();
    let covers = s.db.read(move |c| {
        Ok(c.prepare("SELECT j.value->>0,j.value->>1,
                COALESCE(NULLIF(m.data->'_resolved'->>'image_url',''),NULLIF(p.manual->>'image_url',''),
                         NULLIF(p.automatic->>'image_url',''),NULLIF(m.data->>'image_url',''))
            FROM json_each(?1) j
            LEFT JOIN catalog_profiles p ON p.kind=j.value->>0 AND p.entity_id=j.value->>1
            LEFT JOIN artist_metadata m ON j.value->>0='artist' AND m.artist_id=j.value->>1")?
            .query_map([json!(keys).to_string()], |r| Ok(((r.get::<_,String>(0)?,r.get::<_,String>(1)?),r.get::<_,Option<String>>(2)?)))?
            .collect::<rusqlite::Result<std::collections::HashMap<_,_>>>()?)
    }).await?;
    for (field, kind) in [("artists", "artist"), ("albums", "album")] {
        if let Some(items) = value[field].as_array_mut() {
            for item in items {
                let id = item["id"].as_str().unwrap_or("").to_owned();
                if let Some(Some(url)) = covers.get(&(kind.into(), id)) { item["image_url"] = json!(url); }
            }
        }
    }
    if let Some(artists) = value.get_mut("artists") {
        crate::artist_profiles::link_missing(s,artists,"image_url").await;
    }
    Ok(value)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relevance_prefers_exact_then_prefix_and_does_not_fold_editions() {
        assert!(score("iu", "IU") > score("iu", "IU live"));
        assert!(score("iu", "IU live") > score("iu", "with IU"));
        assert_eq!(score("iu", "Crush"), 0);
        let t = |id: &str, artist: &str, album: &str| Track {
            id: id.into(),
            title: id.into(),
            artist: artist.into(),
            album: album.into(),
            album_artist: artist.into(),
            source: "qqmusic".into(),
            provider_data: json!({"artist_ids":["crush","iu"]}),
            duration: 0.,
            track_number: 0,
            disc_number: 0,
            format: "unknown".into(),
            sample_rate: 0,
            bit_depth: 0,
            channels: 0,
            bitrate: 0,
            cover_url: None,
            recording_id: String::new(),
            available: true,
            created_at: 0,
            integrated_lufs: None,
        };
        let result = present(
            "IU",
            vec![
                t("one", "Crush / IU", "Live"),
                t("two", "Crush / IU", "Studio"),
            ],
            None,
        );
        assert_eq!(result["artists"].as_array().unwrap().len(), 2);
        assert_eq!(result["artists"][0]["name"], "IU");
        assert_eq!(result["albums"].as_array().unwrap().len(), 2);
        assert!(result["artists"][0].get("popularity").is_none());
        let solo = t("Solo", "IU", "Release");
        let mut feature = t("Other", "Other / IU", "Release");
        feature.title = "feat. IU".into();
        assert!(track_relevance("iu", &solo) > track_relevance("iu", &feature));
    }
}
