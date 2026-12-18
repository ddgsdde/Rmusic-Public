//! Exact cache lineage for projections; never merges editions by title.
use rusqlite::{Connection, OptionalExtension};
pub const ORIGINAL:&str="CASE WHEN t.source='local' AND t.recording_id<>'' AND EXISTS(SELECT 1 FROM tracks origin WHERE origin.id=t.cached_from_track_id AND origin.source=t.cached_from_source AND origin.recording_id=t.recording_id) THEN t.cached_from_track_id ELSE t.id END";
pub fn canonical(c: &Connection, id: &str) -> anyhow::Result<String> {
    Ok(c.query_row(
        &format!("SELECT {ORIGINAL} FROM tracks t WHERE t.id=?1"),
        [id],
        |r| r.get(0),
    )
    .optional()?
    .unwrap_or_else(|| id.into()))
}
const COPY_OF: &str = "l.source='local' AND l.recording_id=origin.recording_id AND origin.recording_id<>''
    AND l.cached_from_track_id=origin.id AND l.cached_from_source=origin.source";

pub fn unique(c: &Connection, ids: &[String]) -> anyhow::Result<Vec<String>> {
    if ids.is_empty() { return Ok(Vec::new()); }
    let mut canonical = c.prepare_cached(&format!(
        "SELECT j.key,COALESCE({ORIGINAL},j.value) FROM json_each(?1) j LEFT JOIN tracks t ON t.id=j.value"
    ))?;
    let mut seen = std::collections::HashSet::with_capacity(ids.len());
    let mut keys = vec![String::new(); ids.len()];
    let mut rows = canonical.query([serde_json::to_string(ids)?])?;
    while let Some(row) = rows.next()? {
        keys[row.get::<_, u32>(0)? as usize] = row.get(1)?;
    }
    keys.retain(|key| seen.insert(key.clone()));
    Ok(keys)
}

pub fn preferred(c: &Connection, keys: &[String]) -> anyhow::Result<Vec<String>> {
    if keys.is_empty() { return Ok(Vec::new()); }
    let mut copies = c.prepare_cached(&format!(
        "SELECT COALESCE((SELECT l.id FROM tracks l WHERE {COPY_OF} AND l.available=1
            ORDER BY (lower(l.format) IN ('flac','wav','aiff','alac','dsf','dff')) DESC,
                l.bit_depth DESC,l.sample_rate DESC,l.id LIMIT 1),origin.id,j.value)
         FROM json_each(?1) j LEFT JOIN tracks t ON t.id=j.value
         LEFT JOIN tracks origin ON origin.id=COALESCE({ORIGINAL},j.value) ORDER BY j.key"
    ))?;
    let rows = copies.query_map([serde_json::to_string(keys)?], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
pub fn favorites(c: &Connection, item: &mut serde_json::Value) -> anyhow::Result<()> {
    let ids: Vec<String> = serde_json::from_value(item["track_ids"].clone())?;
    let mut ids = unique(c, &ids)?;
    ids.reverse();
    let mut aliases = ids.clone();
    let mut copies = c.prepare_cached(&format!(
        "SELECT l.id FROM json_each(?1) j CROSS JOIN tracks origin ON origin.id=j.value
         JOIN tracks l ON {COPY_OF} ORDER BY j.key,l.available,l.rowid"
    ))?;
    aliases.extend(copies.query_map([serde_json::to_string(&ids)?], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?);
    item["track_ids"] = serde_json::json!(ids);
    item["alias_track_ids"] = serde_json::json!(aliases);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;
    use serde_json::json;

    #[test]
    fn collection_projection_preserves_order_identity_and_available_lossless_preference() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("schema.sql")).unwrap();
        db.execute_batch(include_str!("track_projections.sql")).unwrap();
        for (id, source, recording, format, depth, available, lineage) in [
            ("a", "qqmusic", "take", "alac", 24, true, json!(null)),
            ("b", "applemusic", "take", "alac", 24, true, json!(null)),
            ("a-mp3", "local", "take", "mp3", 32, true, json!({"track_id":"a","source":"qqmusic"})),
            ("a-flac", "local", "take", "flac", 16, true, json!({"track_id":"a","source":"qqmusic"})),
            ("a-missing", "local", "take", "flac", 24, false, json!({"track_id":"a","source":"qqmusic"})),
            ("different-take", "local", "another-take", "flac", 24, true, json!({"track_id":"a","source":"qqmusic"})),
            ("wrong-source", "local", "take", "flac", 24, true, json!({"track_id":"a","source":"applemusic"})),
        ] {
            db.execute("INSERT INTO tracks(id,source,recording_id,title,artist,album,album_artist,format,bit_depth,
                available,provider_data,created_at) VALUES (?1,?2,?3,'Same title','Artist','Album','Artist',?4,?5,?6,?7,0)",
                params![id,source,recording,format,depth,available,json!({"cached_from":lineage}).to_string()]).unwrap();
        }

        let domain = ["a", "b", "a-mp3", "a-flac", "a-missing", "different-take", "wrong-source", "removed"];
        for length in 0..=3 {
            for mut index in 0..domain.len().pow(length) {
                let mut input = Vec::new();
                let mut expected = Vec::new();
                for _ in 0..length {
                    let id = domain[index % domain.len()];
                    index /= domain.len();
                    input.push(id.to_string());
                    let original = match id { "a-mp3" | "a-flac" | "a-missing" => "a", _ => id };
                    if !expected.contains(&original) { expected.push(original); }
                }
                let keys = unique(&db, &input).unwrap();
                assert_eq!(keys, expected);
                assert_eq!(preferred(&db, &keys).unwrap(), expected.iter().map(|id|
                    if *id == "a" { "a-flac" } else { *id }).collect::<Vec<_>>());

                let mut favorite = json!({"track_ids":input});
                favorites(&db, &mut favorite).unwrap();
                expected.reverse();
                assert_eq!(favorite["track_ids"], json!(expected));
                let mut aliases = expected.clone();
                if expected.contains(&"a") { aliases.extend(["a-missing", "a-mp3", "a-flac"]); }
                assert_eq!(favorite["alias_track_ids"], json!(aliases));
            }
        }
    }
}
