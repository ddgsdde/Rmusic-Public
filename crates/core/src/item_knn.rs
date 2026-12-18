//! Account-local item cosine similarity. Build only the rows needed by this request,
//! never a catalogue-sized pair matrix or an all-users listening profile.
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
struct Contexts {
    groups: Vec<Vec<String>>,
    frequency: HashMap<String, usize>,
}
impl Contexts {
    fn add(&mut self, ids: Vec<String>) {
        let mut seen = HashSet::new();
        let ids: Vec<_> = ids
            .into_iter()
            .filter(|id| !id.is_empty() && seen.insert(id.clone()))
            .collect();
        if ids.len() < 2 {
            return;
        }
        for id in &ids {
            *self.frequency.entry(id.clone()).or_default() += 1;
        }
        self.groups.push(ids);
    }

    fn neighbours(&self, anchors: &[String]) -> HashMap<String, f64> {
        let mut result = HashMap::<String, f64>::new();
        let mut used = HashSet::new();
        for (position, seed) in anchors
            .iter()
            .filter(|id| used.insert(*id))
            .take(6)
            .enumerate()
        {
            let Some(&n) = self.frequency.get(seed) else {
                continue;
            };
            let mut shared = HashMap::<&str, (usize, f64)>::new();
            for group in &self.groups {
                if !group.contains(seed) {
                    continue;
                }
                // Large playlists carry less evidence than short sessions.
                let weight = (8. / group.len() as f64).min(1.).sqrt();
                for id in group.iter().filter(|id| *id != seed) {
                    let pair = shared.entry(id).or_default();
                    pair.0 += 1;
                    pair.1 += weight;
                }
            }
            let mut scores: Vec<_> = shared
                .into_iter()
                .map(|(id, (support, overlap))| {
                    let cosine = overlap / ((n * self.frequency[id]) as f64).sqrt();
                    (id, cosine * support as f64 / (support as f64 + 1.5))
                })
                .collect();
            scores.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
            for (id, similarity) in scores.into_iter().take(32) {
                *result.entry(id.to_owned()).or_default() +=
                    similarity / (1. + position as f64 * 0.65);
            }
        }
        result.values_mut().for_each(|v| *v = v.min(1.));
        result
    }
}

pub(crate) fn neighbours(
    c: &Connection,
    user: &str,
    predicate: &str,
    seed: Option<&str>,
    tail: &[String],
) -> anyhow::Result<HashMap<String, f64>> {
    if user.is_empty() || predicate == "0" {
        return Ok(HashMap::new());
    }
    let mut groups = Contexts::default();
    let mut anchors: Vec<String> = seed
        .into_iter()
        .map(str::to_owned)
        .chain(tail.iter().take(4).cloned())
        .collect();
    let mut sessions = HashMap::<String, (i64, Vec<String>)>::new();
    // The recent-session index bounds the read, including on a shared Core. Use
    // measured listening only and never infer ownership from a device's current user.
    let sql = format!("SELECT p.zone_id,p.started_at,t.id FROM
        (SELECT id,track_id,zone_id,started_at,play_seconds,counted,duration FROM play_sessions
         WHERE play_seconds>0 ORDER BY started_at DESC,id DESC LIMIT 4096) p
        JOIN account_session_owners o ON o.event_id=p.id AND o.user_id=?1
        JOIN tracks t ON t.id=p.track_id
        WHERE {predicate} AND (p.counted=1 OR p.play_seconds>=30 OR (p.duration>0 AND p.play_seconds>=p.duration*0.7))
        AND (o.external=0 OR EXISTS(SELECT 1 FROM external_accounts e WHERE e.user_id=o.user_id AND e.enabled=1 AND e.data_epoch=o.data_epoch))
        AND NOT EXISTS(SELECT 1 FROM recommendation_feedback f WHERE f.user_id=o.user_id AND f.track_id=t.id)
        ORDER BY p.started_at DESC,p.id DESC LIMIT 1200");
    let mut stmt = c.prepare(&sql)?;
    for row in stmt.query_map([user], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
        ))
    })? {
        let (zone, at, id) = row?;
        let (last, window) = sessions.entry(zone).or_default();
        if *last - at > 30 * 60 * 1000 || window.len() >= 12 {
            groups.add(std::mem::take(window));
        }
        *last = at;
        if seed.is_none() && anchors.len() < 6 && !anchors.contains(&id) {
            anchors.push(id.clone());
        }
        window.push(id);
    }
    for (_, window) in sessions.into_values() {
        groups.add(window);
    }
    let sql=format!("SELECT l.id,t.id FROM (SELECT id,tracks FROM playlists WHERE user_id=?1 AND smart_query IS NULL ORDER BY rowid DESC LIMIT 80) l
        JOIN json_each(l.tracks) i JOIN tracks t ON t.id=i.value WHERE {predicate} AND i.key<200 LIMIT 4000");
    let mut playlists = HashMap::<String, Vec<String>>::new();
    let mut stmt = c.prepare(&sql)?;
    for row in stmt.query_map([user], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        let (list, id) = row?;
        playlists.entry(list).or_default().push(id);
    }
    for list in playlists.into_values() {
        groups.add(list);
    }
    if seed.is_none() && anchors.len() < 6 {
        let sql=format!("SELECT t.id FROM account_track_stats p JOIN tracks t ON t.id=p.track_id WHERE p.user_id=?1
            AND p.play_count>p.skip_count AND {predicate} AND NOT EXISTS(SELECT 1 FROM recommendation_feedback f WHERE f.user_id=p.user_id AND f.track_id=t.id)
            ORDER BY p.last_played_at DESC LIMIT 6");
        for row in c
            .prepare(&sql)?
            .query_map([user], |r| r.get::<_, String>(0))?
        {
            anchors.push(row?);
        }
    }
    Ok(groups.neighbours(&anchors))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn item_knn_groups_only_real_listens_in_the_same_zone_and_window() -> anyhow::Result<()> {
        let c = Connection::open_in_memory()?;
        c.execute_batch(include_str!("schema.sql"))?;
        c.execute_batch("INSERT INTO users(id,username,password,role) VALUES
            ('a','a','','admin'),('b','b','','user');")?;
        for (id, user, zone, start, seconds) in [
            ("seed", "a", "desk", 0, 90),
            ("skip", "a", "desk", 100_000, 2),
            ("other-zone", "a", "phone", 110_000, 90),
            ("other-user", "b", "desk", 120_000, 90),
            ("pair", "a", "desk", 220_000, 90),
            ("later", "a", "desk", 2_100_000, 90),
        ] {
            c.execute("INSERT INTO tracks(id,title,artist,album,album_artist,source,format,recording_id,created_at)
                VALUES(?1,?1,?1,'','','local','flac',?1,1)", [id])?;
            c.execute("INSERT INTO play_sessions(id,zone_id,track_id,title,artist,duration,started_at,
                last_report_at,last_position,last_status,runtime_id,play_seconds,finished_at)
                VALUES(?1,?2,?1,?1,?1,180,?3,?3+?4*1000,?4,'stopped','test',?4,?3+?4*1000)",
                rusqlite::params![id,zone,start,seconds])?;
            c.execute("INSERT INTO account_session_owners(event_id,user_id,external) VALUES(?1,?2,0)", [id,user])?;
        }
        let scores = neighbours(&c, "a", "1", Some("seed"), &[])?;
        assert_eq!(scores.len(), 1);
        assert!(scores["pair"] > 0.);
        assert!(neighbours(&c, "a", "t.id != 'pair'", Some("seed"), &[])?.is_empty());
        Ok(())
    }

    #[test]
    fn item_knn_rewards_repeated_pairs_over_singletons_and_popular_tracks() {
        let mut groups = Contexts::default();
        for group in [
            vec!["a", "b", "b", "hit"],
            vec!["a", "b", "rare"],
            vec!["hit", "d"],
            vec!["hit", "e"],
        ] {
            groups.add(group.into_iter().map(String::from).collect());
        }
        let scores = groups.neighbours(&["a".into()]);
        assert!(scores["b"] > scores["rare"] && scores["rare"] > scores["hit"]);
        assert!(!scores.contains_key("a") && !scores.contains_key("d"));
    }
}
