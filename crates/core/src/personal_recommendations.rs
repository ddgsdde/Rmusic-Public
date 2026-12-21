//! Account-owned daily lists and on-demand recording neighbours.
use super::*;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Weak};
use tokio::sync::Mutex;

const DAILY_SIZE: usize = 40;
// A short foreground verification can publish a usable list before slower
// providers finish. Only the background job promotes it to a final snapshot.
const PROVISIONAL: u8 = 2;
const DAILY_GENERATION: u8 = 3;
const BRAINZ_MATCH: &str = "ListenBrainz 相似录音，已匹配可播版本";

pub(crate) type DailyLocks = Mutex<HashMap<String, Weak<Mutex<()>>>>;

pub(super) struct Intent {
    hints: Vec<crate::listenbrainz::Song>,
    previous: HashSet<String>,
    collaborators: Vec<String>,
    genres: Vec<String>,
}
fn key(t: &Track) -> &str {
    if t.recording_id.is_empty() {
        &t.id
    } else {
        &t.recording_id
    }
}
fn same(a: &str, b: &str) -> bool {
    !a.trim().is_empty() && a.trim().to_lowercase() == b.trim().to_lowercase()
}
pub(super) fn nomination_matches(hint: &crate::listenbrainz::Song, track: &Track) -> bool {
    if !same(&hint.artist, &track.artist) && !credits(track).next().is_some_and(|artist| same(&hint.artist, artist)) {
        return false;
    }
    same(&hint.title, &track.title) || track.provider_data["canonical_title"].as_str()
        .is_some_and(|title| same(&hint.title, title))
}
fn credits(track: &Track) -> impl Iterator<Item = &str> {
    track
        .artist
        .split(" / ")
        .map(str::trim)
        .filter(|v| !v.is_empty() && *v != "未知歌手" && !v.eq_ignore_ascii_case("unknown artist"))
}
impl Intent {
    pub(super) fn score(
        &self,
        row: &Candidate,
        seed: Option<&Candidate>,
        base: f64,
        reason: &'static str,
        liked: bool,
        affinity: f64,
    ) -> Option<(f64, &'static str)> {
        let track = &row.track;
        let proposed = self
            .hints
            .iter()
            .any(|h| nomination_matches(h, track));
        let unheard = row.seconds == 0. && row.plays == 0. && row.skips == 0.;
        if let Some(seed) = seed {
            let seed = &seed.track;
            if same(&seed.title, &track.title)
                && same(&seed.artist, &track.artist)
                && (seed.duration - track.duration).abs() <= 2.0
            {
                return None;
            }
            let shared = credits(seed).any(|a| credits(track).any(|b| same(a, b)));
            let genre = feature(track, "genre").is_some_and(|g| self.genres.contains(&g));
            let collaborator =
                credits(track).any(|name| self.collaborators.iter().any(|other| same(name, other)));
            let (weight, explanation) = if proposed {
                (if genre || shared { 29. } else { 25. }, BRAINZ_MATCH)
            } else if affinity>0. {
                (16. + 25.*affinity, "常在同一歌单或连续聆听中出现")
            } else if genre && shared {
                (25., "曲风相近，有共同演出者")
            } else if genre {
                (22., "曲风相近")
            } else if shared {
                (16., "有共同演出者")
            } else if collaborator {
                (14., "来自这首歌演出者的合作音乐人")
            } else {
                return None;
            };
            return Some((
                weight + base.clamp(-10., 12.) * 0.15 + if unheard { 3. } else { 0. },
                explanation,
            ));
        }
        let novelty = if unheard && !liked { 16. } else { 0. };
        let repetition = if self.previous.contains(key(track)) {
            26.
        } else {
            0.
        };
        let style = feature(track, "genre").is_some_and(|g| self.genres.contains(&g));
        Some((
            base + novelty + if style { 4. } else { 0. } - repetition
                + if proposed { 18. } else { 0. },
            if proposed {
                BRAINZ_MATCH
            } else {
                reason
            },
        ))
    }
}

pub(super) fn examples(
    c: &Connection,
    user: &str,
    seed: Option<&str>,
    predicate: &str,
) -> anyhow::Result<Vec<Track>> {
    if let Some(seed) = seed {
        let sql = format!("SELECT t.* FROM tracks t WHERE t.id=?1 AND {predicate}");
        return Ok(c
            .query_row(&sql, [seed], Track::from_row)
            .optional()?
            .into_iter()
            .collect());
    }
    let fav = format!("favorites-{}", crate::auth::hash(user));
    let mut result = vec![];
    for query in [
        format!("SELECT t.* FROM account_track_stats p JOIN tracks t ON t.id=p.track_id WHERE p.user_id=?1 AND p.play_count>p.skip_count AND {predicate} ORDER BY p.last_played_at DESC LIMIT 6"),
        format!("SELECT t.* FROM playlists l JOIN json_each(l.tracks) i JOIN tracks t ON t.id=i.value WHERE l.user_id=?1 AND l.id=?2 AND {predicate} ORDER BY i.key DESC LIMIT 6"),
        format!("SELECT t.* FROM account_track_stats p JOIN tracks t ON t.id=p.track_id WHERE p.user_id=?1 AND p.play_count>p.skip_count AND {predicate} ORDER BY p.play_seconds DESC LIMIT 4"),
    ] {
        let mut stmt=c.prepare(&query)?;
        let args=if stmt.parameter_count()==2{vec![user,fav.as_str()]}else{vec![user]};
        for row in stmt.query_map(rusqlite::params_from_iter(args),Track::from_row)? {
            let track=row?;if !result.iter().any(|t:&Track|t.id==track.id){result.push(track);}
        }
    }
    if result.is_empty() {
        let sql=format!("SELECT t.* FROM tracks t WHERE t.available=1 AND {predicate} ORDER BY t.created_at DESC LIMIT 4");
        result = c
            .prepare(&sql)?
            .query_map([], Track::from_row)?
            .collect::<rusqlite::Result<_>>()?;
    }
    Ok(result)
}

fn collaborators(
    c: &Connection,
    anchors: &[Track],
    predicate: &str,
) -> anyhow::Result<Vec<String>> {
    let sql = format!(
        "SELECT b.name FROM track_artists a
        JOIN track_artists b ON b.track_id=a.track_id AND b.artist_id<>a.artist_id
        JOIN tracks t ON t.id=a.track_id
        WHERE a.artist_id IN (SELECT artist_id FROM track_artists WHERE track_id=?1) AND {predicate}
        GROUP BY b.name ORDER BY count(*) DESC, b.name LIMIT 4"
    );
    let mut statement = c.prepare(&sql)?;
    let mut names = Vec::new();
    for anchor in anchors.iter().take(3) {
        for row in statement.query_map([&anchor.id], |r| r.get::<_, String>(0))? {
            let name = row?;
            if !anchors
                .iter()
                .any(|t| credits(t).any(|own| same(own, &name)))
                && !names.contains(&name)
            {
                names.push(name);
            }
        }
    }
    Ok(names)
}

fn metadata_candidates(
    c: &Connection,
    anchors: &[Track],
    predicate: &str,
) -> anyhow::Result<Vec<String>> {
    let sql=format!("SELECT t.id FROM tracks t WHERE t.available=1 AND {predicate} AND (
      (?1<>'' AND lower(COALESCE(json_extract(t.provider_data,'$.genre'),json_extract(t.provider_data,'$.provider_metadata.background.genre'))) = ?1)
      OR t.id IN (SELECT b.track_id FROM track_artists a JOIN track_artists b ON b.artist_id=a.artist_id WHERE a.track_id=?2)
      OR (?3<>'' AND t.artist=?3)) ORDER BY t.created_at DESC LIMIT 120");
    let mut stmt = c.prepare(&sql)?;
    let mut ids = Vec::new();
    for t in anchors.iter().take(4) {
        ids.extend(
            stmt.query_map(
                params![feature(t, "genre").unwrap_or_default(), t.id, t.artist],
                |r| r.get::<_, String>(0),
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?,
        );
    }
    Ok(ids)
}

#[derive(Clone, Serialize, Deserialize)]
struct Pick {
    #[serde(default)]
    generation: u8,
    id: String,
    recording: String,
    reason: String,
    epoch: Option<i64>,
    #[serde(default)]
    score: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preview: Option<Track>,
}

// Request just the first reference recording's basic text tags. The connector owns its metadata cache.
async fn fill_genre(s: &AppState, track: &mut Track, providers: &[String]) {
    if feature(track, "genre").is_some()
        || !providers.contains(&track.source)
        || !crate::connectors::providers(s, "metadata")
            .await
            .contains(&track.source)
    {
        return;
    }
    let request = json!({"track_id": track.id, "track": {"id": track.id, "source": track.source, "title": track.title, "artist": track.artist}, "section": "basic"});
    let Ok(Ok(metadata)) = tokio::time::timeout(
        Duration::from_millis(2500),
        s.plugin.call(&track.source, "metadata", request),
    )
    .await
    else {
        return;
    };
    if metadata["matched"] == true
        && metadata["source"] == track.source
        && metadata["track"]["id"] == track.id
    {
        if let Some(style) = metadata["background"]["genre"]
            .as_str()
            .filter(|v| !v.trim().is_empty())
        {
            track.provider_data["genre"] = json!(style);
        }
    }
}

async fn platforms(s:&AppState, policy:Option<&crate::accounts::Policy>)->Vec<String> {
    let (search,resolve)=tokio::join!(crate::connectors::providers(s,"search"),crate::connectors::providers(s,"resolve"));
    search.into_iter().filter(|p|resolve.contains(p)&&policy.is_none_or(|v|v.providers.contains(p))).collect()
}

async fn generate(
    s: &AppState,
    a: &Auth,
    seed: Option<String>,
    day: &str,
    limit: usize,
    extend: bool,
    exploration: Option<&[Pick]>,
) -> ApiResult<Vec<Pick>> {
    let exploring = exploration.is_some();
    let policy = crate::accounts::policy(s, a).await?;
    let predicate = policy.as_ref().map_or_else(|| "1".into(), |p| p.sql("t"));
    let owner = a.id.clone();
    let seed_id = seed.clone();
    let scope = predicate.clone();
    let initial_scope = scope.clone();
    let mut anchors =
        s.db.read(move |c| examples(c, &owner, seed_id.as_deref(), &initial_scope))
            .await?;
    if seed.is_some() && anchors.is_empty() {
        return Err(ApiError::missing());
    }
    let providers = platforms(s,policy.as_ref()).await;
    if exploring && providers.is_empty() { return Ok(vec![]); }
    if let Some(anchor) = anchors.first_mut() {
        fill_genre(s, anchor, &providers).await;
    }
    let genres = anchors.iter().filter_map(|t| feature(t, "genre")).collect();
    let owner = a.id.clone();
    let date = day.to_owned();
    let daily = seed.is_none();
    let (anchors, mut ids, previous, collaborators) = s.db.read(move |c| {
        let ids = metadata_candidates(c, &anchors, &predicate)?;
        let mut previous = HashSet::new();
        if daily {
            let table = if exploring { "personal_exploration" } else { "personal_daily_lists" };
            let mut stmt = c.prepare(&format!("SELECT json_extract(p.value,'$.recording') FROM {table} d,json_each(d.picks) p WHERE d.user_id=?1 AND d.day>=date(?2,'-7 days') AND d.day<?2"))?;
            previous = stmt.query_map(params![owner,date], |r| r.get::<_,String>(0))?.collect::<rusqlite::Result<_>>()?;
        }
        let names = collaborators(c, &anchors, &predicate)?;
        Ok((anchors, ids, previous, names))
    }).await?;
    let mut epochs = HashMap::new();
    for provider in &providers {
        epochs.insert(
            provider.clone(),
            crate::provider_session::start(s, provider).await?,
        );
    }
    let mut terms = Vec::new();
    let mut term = |v: String| {
        let short = v.trim().chars().take(144).collect::<String>();
        if !short.is_empty() && !terms.contains(&short) {
            terms.push(short);
        }
    };
    let online=!providers.is_empty();
    for t in anchors.iter().take(if daily { 8 } else { 3 }) {
        if let Some(style) = feature(t, "genre") {
            term(style);
        }
        for artist in credits(t).take(2) {
            term(artist.to_owned());
        }
        if let Some(name) = collaborators.first() {
            term(name.clone());
        }
    }
    for name in collaborators.iter().skip(1) {
        term(name.clone());
    }
    // A new account (or several recent plays from one album) can yield only one
    // distinct search. Fill the remaining seed slots from other accessible artists.
    let seed_count = if exploring { 12 } else { 4 };
    if online && daily && terms.len() < seed_count {
        let artists = s.db.read(move |c| {
            let mut stmt = c.prepare(&format!("SELECT t.artist FROM tracks t
                WHERE t.available=1 AND t.source='local' AND t.artist NOT IN ('','未知歌手','Unknown Artist')
                AND {scope} GROUP BY t.artist ORDER BY MAX(t.created_at) DESC, t.artist LIMIT 20"))?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        }).await?;
        for artist in artists {
            let name = artist.trim().chars().take(144).collect::<String>();
            if !name.is_empty() && !terms.contains(&name) { terms.push(name); }
            if terms.len() >= seed_count { break; }
        }
    }
    if terms.is_empty() {
        terms.extend(["爵士", "民谣", "流行"].map(str::to_owned));
    }
    terms.truncate(if exploring { 14 } else if daily { 10 } else { 8 });
    let lookup=async {
        if online && policy.is_none() {
            if let Some(anchor)=anchors.first() {
                return crate::listenbrainz::related(s,anchor).await;
            }
        }
        vec![]
    };
    let catalogue=search_catalog(s,&a.id,Some(providers.clone()),terms,Duration::from_secs(6),usize::MAX);
    let (hints,candidates)=tokio::join!(lookup,catalogue);
    let mut candidates=candidates?;
    let terms=hints.iter().take(if daily {6} else {4}).map(|h|format!("{} {}",h.artist,h.title)).collect();
    candidates.extend(search_catalog(s,&a.id,Some(providers.clone()),terms,Duration::from_secs(5),usize::MAX).await?);
    candidates.append(&mut ids);
    let mut seen = HashSet::new();
    candidates.retain(|id| seen.insert(id.clone()));
    let mut ranked = rank(
        s,
        Some(a.id.clone()),
        seed,
        vec![],
        limit * 3,
        RankOptions {
            cloud: candidates,
            source: if exploring {Source::Cloud} else if online {Source::All} else {Source::Local},
            personal: Some(Intent {
                hints,
                previous,
                collaborators,
                genres,
            }),
            ..Default::default()
        },
    )
    .await?;
    ranked
        .items
        .retain(|track| track.source == "local" || epochs.contains_key(&track.source));
    if let Some(existing) = exploration {
        let mut known = library_identities(s, a).await?;
        for track in existing.iter().filter_map(|pick| pick.preview.as_ref()) {
            known.accept(track);
        }
        ranked.items.retain(|t| t.source != "local" && known.accept(t));
        // Keep today's existing daily picks behind fresh discoveries.
        if let Some(daily) = saved(s, &a.id, day).await? {
            let daily: HashSet<_> = daily.into_iter().map(|pick| pick.recording).collect();
            ranked.items.sort_by_key(|t| daily.contains(key(t)));
        }
    }
    if daily {
        let mut isrcs = HashSet::new();
        let mut titles = HashSet::new();
        ranked.items.retain(|t| {
            let name = (t.artist.trim().to_lowercase(), t.title.trim().to_lowercase());
            titles.insert(name) && crate::music_identity::isrc(&t.provider_data).is_none_or(|id| isrcs.insert(id))
        });
    }
    let mut pick = |t: &Track, pending: bool| Pick {
        generation: if pending { PROVISIONAL } else { DAILY_GENERATION },
        id: t.id.clone(),
        recording: key(t).to_owned(),
        reason: ranked.reasons.remove(&t.id).unwrap_or_default(),
        epoch: epochs.get(&t.source).copied(),
        score: ranked.scores.get(&t.id).copied(),
        preview: (t.source != "local").then(|| t.clone()),
    };
    if let Some(existing) = exploration {
        // Keep the ranked prefix stable. A slow source must not hide the first
        // playable cards while the rest of a long list is being verified.
        let mut partial = existing.to_vec();
        let mut remaining = ranked.items.as_slice();
        let deadline = tokio::time::Instant::now() + Duration::from_secs((limit as u64 * 4).max(180));
        while !remaining.is_empty() && partial.len() < limit {
            let first = partial.is_empty();
            let size = if first { 4 } else { 20 };
            let (batch, tail) = remaining.split_at(remaining.len().min(size));
            remaining = tail;
            let budget = deadline.saturating_duration_since(tokio::time::Instant::now());
            if budget.is_zero() { break; }
            let playable = verified_cloud(s, batch.iter(), budget.min(Duration::from_secs(if first { 20 } else { 90 })),
                size, limit - partial.len()).await;
            if playable.is_empty() { continue; }
            partial.extend(batch.iter().filter(|t| playable.contains(&t.id)).map(|t| pick(t, false)));
            if partial.len() < limit && !remaining.is_empty() {
                save_exploration(s, a, day, limit, &partial, false).await?;
            }
        }
        return Ok(partial.split_off(existing.len()));
    }
    let local = ranked.items.iter().filter(|t| t.source == "local").count();
    let target = if daily { (limit / 2).max(limit.saturating_sub(local)) } else { limit };
    let background = extend && daily && crate::traffic::background();
    let budget = if background { 180 } else if daily { 12 } else { 8 };
    let to_verify = ranked.items.iter().filter(|t| t.source != "local");
    let playable = verified_cloud(s, to_verify, Duration::from_secs(budget), limit * 3, target).await;
    let pending = daily && !background && playable.len() < target && ranked.items.len() - local > playable.len();
    if daily {
        tracing::info!(local, candidates=ranked.items.len()-local, verified=playable.len(), target, background, "daily discovery");
    }
    ranked.items.retain(|t| t.source == "local" || playable.contains(&t.id));
    if daily {
        // Rebalance after verification: a failed resolve must not cost a discovery slot.
        let (cloud, local): (Vec<_>, Vec<_>) = ranked.items.into_iter()
            .partition(|t| t.source != "local");
        let (mut cloud, mut local) = (cloud.into_iter(), local.into_iter());
        ranked.items = (0..limit).filter_map(|i| {
            if i % 2 == 0 { cloud.next().or_else(|| local.next()) }
            else { local.next().or_else(|| cloud.next()) }
        }).collect();
    }
    let picks = ranked.items.iter()
        .take(limit)
        .map(|t| pick(t, pending))
        .collect();
    Ok(picks)
}

async fn present(
    s: &AppState,
    a: &Auth,
    picks: Vec<Pick>,
    day: Option<String>,
) -> ApiResult<Value> {
    let policy = crate::accounts::policy(s, a).await?;
    let predicate = policy.as_ref().map_or_else(|| "1".into(), |p| p.sql("t"));
    let owner = a.id.clone();
    let mut remembered = HashMap::<(String,i64), Vec<Track>>::new();
    let response = s.db.read(move|c|{
        let sql=format!("SELECT t.* FROM tracks t WHERE t.id=?1 AND t.available=1 AND {predicate} AND NOT EXISTS(SELECT 1 FROM recommendation_feedback f JOIN tracks other ON other.id=f.track_id WHERE f.user_id=?2 AND (f.track_id=t.id OR (t.recording_id<>'' AND other.recording_id=t.recording_id)))");
        let mut stmt=c.prepare(&sql)?;
        let mut items=Vec::new();let mut reasons=HashMap::new();let mut scores=HashMap::new();
        for pick in picks {
            let stored=stmt.query_row(params![pick.id,owner],Track::from_row).optional()?;
            let t = match (stored,pick.preview) {
                (Some(t),_) => t,
                (None,Some(t)) if !c.query_row("SELECT EXISTS(SELECT 1 FROM recommendation_feedback WHERE user_id=?1 AND track_id=?2)",
                    params![owner,t.id],|r|r.get::<_,bool>(0))? => t,
                _ => continue,
            };
            if let Some(epoch)=pick.epoch {
                if policy.as_ref().is_some_and(|p|!p.providers.contains(&t.source)) || crate::provider_session::check(c,&t.source,epoch).is_err(){continue;}
            }
            if let Some(score)=pick.score {scores.insert(t.id.clone(),score);}
            reasons.insert(t.id.clone(),pick.reason);
            items.push((t, pick.epoch));
        }
        Ok((day,items,reasons,scores))
    }).await?;
    let (day,items,reasons,scores) = response;
    for (t, epoch) in &items {
        if let Some(epoch) = epoch { remembered.entry((t.source.clone(),*epoch)).or_default().push(t.clone()); }
    }
    for ((source, epoch), tracks) in remembered {
        let _ = crate::catalog_preview::remember(s, &source, epoch, &tracks).await;
    }
    Ok(json!({"algorithm":"item-knn","date":day,"items":items.into_iter().map(|(track,_)|track).collect::<Vec<_>>(),"reasons":reasons,"scores":scores}))
}

async fn local_day(s: &AppState) -> String {
    let tz = s
        .setting("statistics_timezone", json!(crate::stats::DEFAULT_TIMEZONE))
        .await;
    let tz = tz
        .as_str()
        .and_then(|name| name.parse::<chrono_tz::Tz>().ok())
        .unwrap_or(chrono_tz::Asia::Shanghai);
    Utc::now().with_timezone(&tz).date_naive().to_string()
}
async fn saved(s: &AppState, user: &str, day: &str) -> ApiResult<Option<Vec<Pick>>> {
    let (user, day) = (user.to_owned(), day.to_owned());
    Ok(s.db
        .read(move |c| {
            let raw = c
                .query_row(
                    "SELECT picks FROM personal_daily_lists WHERE user_id=?1 AND day=?2",
                    params![user, day],
                    |r| r.get::<_, String>(0),
                )
                .optional()?;
            Ok(raw.map(|s| serde_json::from_str(&s)).transpose()?)
        })
        .await?)
}
async fn current_daily(s:&AppState,a:&Auth,day:&str)->ApiResult<Option<Vec<Pick>>> {
    let Some(picks)=saved(s,&a.id,day).await? else {return Ok(None)};
    if picks.iter().any(|p| p.score.is_none() || (p.generation != DAILY_GENERATION
        && (p.generation != PROVISIONAL || crate::traffic::background()))) { return Ok(None); }
    let epochs = picks.iter().filter_map(|pick| pick.epoch.map(|epoch| (&pick.id, epoch, pick.preview.as_ref().map(|t| t.source.clone())))).collect::<Vec<_>>();
    if !epochs.is_empty() {
        let tracks = epochs.into_iter().map(|(id, epoch, provider)| (id.clone(), epoch, provider)).collect::<Vec<_>>();
        let current = s.db.read(move |c| {
            let mut source = c.prepare("SELECT source FROM tracks WHERE id=?1")?;
            for (id, epoch, preview) in tracks {
                let provider = source.query_row([id], |r| r.get::<_, String>(0)).optional()?.or(preview);
                if let Some(provider) = provider {
                    if crate::provider_session::check(c, &provider, epoch).is_ok() { return Ok(true); }
                }
            }
            Ok(false)
        }).await?;
        if !current { return Ok(None); }
    }
    Ok(Some(picks))
}
async fn daily_picks(s: &AppState, a: &Auth, day: &str) -> ApiResult<Vec<Pick>> {
    if let Some(picks)=current_daily(s,a,day).await? {return Ok(picks);}
    let lock = {
        let mut locks = s.daily_locks.lock().await;
        locks.retain(|_, v| v.strong_count() > 0);
        let entry = locks.entry(a.id.clone()).or_default();
        entry.upgrade().unwrap_or_else(|| {
            let lock = Arc::new(Mutex::new(()));
            *entry = Arc::downgrade(&lock);
            lock
        })
    };
    // Coalesce repeated home reads while a provider is still resolving tracks.
    let _guard = if crate::traffic::background() {
        let Ok(guard) = lock.try_lock() else { return Ok(Vec::new()) };
        guard
    } else { lock.lock().await };
    if let Some(picks)=current_daily(s,a,day).await? {return Ok(picks);}
    // The first pass is always short, even during the scheduled refresh at midnight.
    // Only extend verification once a readable snapshot exists for this account.
    let previous = if crate::traffic::background() {
        saved(s, &a.id, day).await?.filter(|p| p.first().is_some_and(|t| t.generation == PROVISIONAL))
    } else { None };
    let mut picks = generate(s, a, None, day, DAILY_SIZE, previous.is_some(), None).await?;
    if let Some(previous) = previous {
        let online = |list: &[Pick]| list.iter().filter(|p| p.epoch.is_some()).count();
        if online(&previous) > online(&picks) {
            picks = previous;
            for pick in &mut picks { pick.generation = DAILY_GENERATION; }
        }
    }
    if !picks.is_empty() {
        let raw = serde_json::to_string(&picks).map_err(anyhow::Error::from)?;
        let (user, date) = (a.id.clone(), day.to_owned());
        s.db.run(move |c| {
            c.execute(
                "INSERT INTO personal_daily_lists(user_id,day,picks) VALUES(?1,?2,?3) ON CONFLICT(user_id,day) DO UPDATE SET picks=excluded.picks",
                params![user, date, raw],
            )?;
            Ok(())
        })
        .await?;
        return Ok(saved(s, &a.id, day).await?.unwrap_or_default());
    }
    Ok(picks)
}
pub async fn daily(State(s): State<AppState>, a: Auth) -> ApiResult<Json<Value>> {
    a.require("read")?;
    let day = local_day(&s).await;
    let picks = daily_picks(&s, &a, &day).await?;
    if picks.first().is_some_and(|p| p.generation == PROVISIONAL) {
        let (state, auth, date) = (s.clone(), a.clone(), day.clone());
        tokio::spawn(async move { refresh_user(&state, auth, &date).await });
    }
    Ok(Json(present(&s, &a, picks, Some(day)).await?))
}
#[derive(Deserialize)]
pub struct SimilarRequest {
    track_id: String,
}
pub async fn similar(
    State(s): State<AppState>,
    a: Auth,
    Json(q): Json<SimilarRequest>,
) -> ApiResult<Json<Value>> {
    a.require("read")?;
    if q.track_id.is_empty() || q.track_id.len() > 256 {
        return Err(ApiError::bad("歌曲编号无效"));
    }
    let picks = generate(&s, &a, Some(q.track_id), &local_day(&s).await, 8, false, None).await?;
    Ok(Json(present(&s, &a, picks, None).await?))
}
async fn refresh_user(s: &AppState, a: Auth, day: &str) {
    let Ok(policy) = crate::accounts::policy(s, &a).await else { return };
    let task = crate::accounts::scope::REQUEST.scope((a.clone(), policy), async {
        let first = daily_picks(s, &a, day).await?;
        if first.first().is_some_and(|pick| pick.generation == PROVISIONAL) {
            daily_picks(s, &a, day).await?;
        }
        Ok::<_, ApiError>(())
    });
    if let Err(e) = crate::traffic::BACKGROUND.scope(true, task).await {
        tracing::debug!("personal daily list: {}", e.2);
    }
}

pub async fn refresh_due(s: &AppState) {
    let day = local_day(s).await;
    let date = day.clone();
    // Pre-warm accounts that used exploration yesterday. An unused account
    // without a prior list incurs no additional provider traffic.
    let users = s.db.read(move |c| {
        let mut query = c.prepare("WITH due AS (
            SELECT u.id, u.username, u.role,
              NOT EXISTS(SELECT 1 FROM personal_daily_lists d WHERE d.user_id=u.id AND d.day=?1
                AND json_extract(d.picks,'$[0].generation')=?2) AS needs_daily,
              (SELECT y.requested FROM personal_exploration y WHERE y.user_id=u.id AND y.day=date(?1,'-1 day')
                AND NOT EXISTS(SELECT 1 FROM personal_exploration x WHERE x.user_id=u.id AND x.day=?1)) AS target
            FROM users u WHERE u.role<>'external' OR EXISTS(
              SELECT 1 FROM external_accounts e WHERE e.user_id=u.id AND e.enabled=1))
            SELECT * FROM due WHERE needs_daily OR target IS NOT NULL")?;
        let rows = query.query_map(params![date, DAILY_GENERATION], |r| Ok((r.get::<_,String>(0)?,
            r.get::<_,String>(1)?, r.get::<_,String>(2)?, r.get::<_,bool>(3)?, r.get::<_,Option<i64>>(4)?)))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }).await;
    let Ok(users) = users else { return };
    for (id, username, role, needs_daily, target) in users {
        let a = Auth {
            id,
            username,
            role,
            interactive: false,
            totp_enabled: false,
            session_hash: String::new(),
            scopes: vec!["read".into()],
        };
        if needs_daily { refresh_user(s, a.clone(), &day).await; }
        if let Some(limit) = target {
            let query = Query(ExplorationQuery { limit: Some(limit as usize) });
            if let Err(e) = explore(State(s.clone()), a, query).await {
                tracing::debug!("exploration prewarm: {}", e.2);
            }
        }
    }
}

// A library recording may have several provider IDs. Keep previews out of this
// index: looking at a recommendation must not count as owning it.
#[derive(Default)]
struct LibraryIdentities {
    ids: HashSet<String>,
    recordings: HashSet<String>,
    isrcs: HashSet<String>,
    titles: HashSet<(String, String)>,
}
fn title_pair(artist: &str, title: &str) -> (String, String) {
    let normalize = |v: &str| v.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    (normalize(artist), normalize(title))
}
impl LibraryIdentities {
    fn accept(&mut self, t: &Track) -> bool {
        let pair = title_pair(&t.artist, &t.title);
        let isrc = crate::music_identity::isrc(&t.provider_data);
        if self.ids.contains(&t.id) || self.recordings.contains(key(t))
            || self.titles.contains(&pair) || isrc.as_ref().is_some_and(|v| self.isrcs.contains(v)) {
            return false;
        }
        self.ids.insert(t.id.clone());
        self.recordings.insert(key(t).to_owned());
        self.titles.insert(pair);
        if let Some(id) = isrc { self.isrcs.insert(id); }
        true
    }
}
async fn library_identities(s: &AppState, a: &Auth) -> ApiResult<LibraryIdentities> {
    let scope = crate::accounts::policy(s, a).await?.map_or_else(|| "1".into(), |p| p.sql("t"));
    let owner = a.id.clone();
    Ok(s.db.read_catalog(move |c| {
        let mut known = LibraryIdentities::default();
        let mut stmt = c.prepare(&format!("SELECT t.id,t.recording_id,t.artist,t.title,t.cached_from_track_id,
            coalesce(t.provider_data->>'$.identifiers.isrc',t.provider_data->>'$.isrc')
            FROM tracks t WHERE {scope} AND ((t.available=1 AND (t.source='local' OR t.catalog_browse_only=0))
            OR EXISTS(SELECT 1 FROM recommendation_feedback f WHERE f.user_id=?1 AND f.track_id=t.id))"))?;
        let mut rows = stmt.query([owner])?;
        while let Some(row) = rows.next()? {
            known.ids.insert(row.get(0)?);
            let recording: String = row.get(1)?;
            if !recording.is_empty() { known.recordings.insert(recording); }
            known.titles.insert(title_pair(&row.get::<_,String>(2)?,&row.get::<_,String>(3)?));
            if let Some(id) = row.get::<_,Option<String>>(4)? { known.ids.insert(id); }
            if let Some(raw) = row.get::<_,Option<String>>(5)? {
                if let Some(code) = crate::music_identity::isrc(&json!({"isrc":raw})) { known.isrcs.insert(code); }
            }
        }
        for id in c.prepare("SELECT track_id FROM cache_entries WHERE complete=1")?
            .query_map([], |row|row.get::<_,String>(0))? { known.ids.insert(id?); }
        Ok(known)
    }).await?)
}

#[derive(Deserialize)]
pub struct ExplorationQuery { limit: Option<usize> }

async fn extend_exploration(s:&AppState, a:&Auth, day:&str, target:usize, mut picks:Vec<Pick>) -> ApiResult<()> {
    let generated = generate(s, a, None, day, target, true, Some(&picks)).await?;
    let mut known = library_identities(s, a).await?;
    picks.retain(|pick| pick.preview.as_ref().is_some_and(|t| known.accept(t)));
    for pick in generated {
        if picks.len() >= target { break; }
        if pick.preview.as_ref().is_some_and(|t| known.accept(t)) { picks.push(pick); }
    }
    save_exploration(s, a, day, target, &picks, true).await
}

async fn save_exploration(s: &AppState, a: &Auth, day: &str, target: usize, picks: &[Pick], complete: bool) -> ApiResult<()> {
    let checked = if complete { Utc::now().timestamp() } else { 0 };
    let raw = serde_json::to_string(picks).map_err(anyhow::Error::from)?;
    let (owner,date) = (a.id.clone(),day.to_owned());
    s.db.run(move |c| {
        let tx = c.transaction()?;
        tx.execute("INSERT INTO personal_exploration(user_id,day,picks,requested,checked_at)
            VALUES(?1,?2,?3,?4,?5) ON CONFLICT(user_id,day) DO UPDATE SET
            picks=excluded.picks, requested=excluded.requested, checked_at=excluded.checked_at",
            params![owner,date,raw,target as i64,checked])?;
        tx.execute("DELETE FROM personal_exploration WHERE user_id=?1 AND day<date(?2,'-7 days')",params![owner,date])?;
        tx.commit()?;
        Ok(())
    }).await?;
    Ok(())
}

pub async fn explore(State(s):State<AppState>, a:Auth, Query(q):Query<ExplorationQuery>) -> ApiResult<Json<Value>> {
    a.require("read")?;
    let limit = q.limit.unwrap_or(40);
    if !(20..=100).contains(&limit) { return Err(ApiError::bad("探索数量应在 20 到 100 首之间")); }
    let day = local_day(&s).await;
    let lock = {
        let mut locks = s.daily_locks.lock().await;
        locks.retain(|_, v| v.strong_count() > 0);
        let entry = locks.entry(format!("explore:{}:{day}",a.id)).or_default();
        entry.upgrade().unwrap_or_else(|| {
            let lock = Arc::new(Mutex::new(()));
            *entry = Arc::downgrade(&lock);
            lock
        })
    };
    let guard = lock.try_lock_owned().ok();
    let (owner,date) = (a.id.clone(), day.clone());
    let (raw, requested, checked) = s.db.read(move |c| {
        Ok(c.query_row("SELECT picks,requested,checked_at FROM personal_exploration WHERE user_id=?1 AND day=?2",
            params![owner,date],|r| Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)? as usize,r.get::<_,i64>(2)?)))
            .optional()?.unwrap_or(("[]".into(),0,0)))
    }).await?;
    let mut picks:Vec<Pick> = serde_json::from_str(&raw).map_err(anyhow::Error::from)?;
    let saved_count = picks.len();
    if !picks.is_empty() {
        let mut known = library_identities(&s,&a).await?;
        let enabled = platforms(&s,crate::accounts::policy(&s,&a).await?.as_ref()).await;
        picks.retain(|p| p.preview.as_ref().is_some_and(|t| enabled.contains(&t.source) && known.accept(t)));
    }
    let mut result = present(&s,&a,picks.iter().take(limit).cloned().collect(),Some(day.clone())).await?;
    let count = result["items"].as_array().map_or(0,Vec::len);
    let pending = count < limit && (guard.is_none() || count < saved_count || limit > requested || Utc::now().timestamp() - checked > 900);
    if pending {
        if let Some(guard) = guard {
            let policy = crate::accounts::policy(&s,&a).await?;
            let valid = result["items"].as_array().unwrap().iter()
                .filter_map(|t|t["id"].as_str()).collect::<HashSet<_>>();
            picks.retain(|p| valid.contains(p.id.as_str()));
            tokio::spawn(async move {
                let _guard = guard;
                let job = crate::accounts::scope::REQUEST.scope((a.clone(),policy),
                    extend_exploration(&s,&a,&day,limit,picks));
                if let Err(err) = crate::traffic::BACKGROUND.scope(true,job).await {
                    tracing::warn!("exploration unavailable: {}",err.2);
                }
            });
        }
    }
    result["pending"] = json!(pending);
    result["limit"] = json!(limit);
    result["exploration"] = json!(true);
    Ok(Json(result))
}
