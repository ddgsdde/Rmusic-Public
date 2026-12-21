use crate::{
    auth::Auth,
    error::{ApiError, ApiResult},
    state::{AppState, Config},
};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashMap, path::PathBuf, sync::Arc};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout},
    sync::Mutex,
};
fn background_deferred() -> ApiError {
    ApiError(axum::http::StatusCode::SERVICE_UNAVAILABLE,"background_deferred".into(),"前台优先，后台资料补全已延后".into())
}
struct Process {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    dirty:bool,
    last_used:std::time::Instant,
}
struct RpcFlight<'a>{process:&'a mut Process,complete:bool}
impl std::ops::Deref for RpcFlight<'_>{type Target=Process;fn deref(&self)->&Process{self.process}}
impl std::ops::DerefMut for RpcFlight<'_>{fn deref_mut(&mut self)->&mut Process{self.process}}
impl Drop for RpcFlight<'_>{fn drop(&mut self){if !self.complete{self.process.dirty=true;let _=self.process.child.start_kill();}}}
#[derive(Clone)]
pub struct PluginManager {
    processes: Arc<Mutex<HashMap<String, Arc<Mutex<Process>>>>>,
    runtime_gates: Arc<std::sync::Mutex<HashMap<String, std::sync::Weak<tokio::sync::RwLock<()>>>>>,
    dir: PathBuf,
    data: PathBuf,
    python: String,
    background_yield: Arc<tokio::sync::Notify>,
    foreground_requests: Arc<std::sync::atomic::AtomicUsize>,
    foreground_last_activity: Arc<std::sync::atomic::AtomicI64>,
    traffic: Arc<crate::traffic::Traffic>,
    health_probes: Arc<Mutex<HashMap<String, std::time::Instant>>>,
}
impl PluginManager {
    pub fn new(c: &Config, foreground_requests: Arc<std::sync::atomic::AtomicUsize>, foreground_last_activity: Arc<std::sync::atomic::AtomicI64>, traffic:Arc<crate::traffic::Traffic>) -> Self {
        Self {
            processes: Default::default(),
            runtime_gates: Default::default(),
            dir: c.plugin_dir.clone(),
            data: c.data.join("providers"),
            python: c.python.clone(),
            background_yield: Default::default(),
            foreground_requests,
            foreground_last_activity,
            traffic,
            health_probes: Default::default(),
        }
    }
    pub async fn call(&self, id: &str, method: &str, params: Value) -> ApiResult<Value> {
        self.call_inner(id, method, params, false, None).await
    }
    pub(crate) async fn cleanup_media_staging(&self) -> anyhow::Result<()> {
        let mut providers = tokio::fs::read_dir(&self.dir).await?;
        while let Some(provider) = providers.next_entry().await? {
            let Some(id) = provider.file_name().into_string().ok().filter(|id| crate::connectors::valid_id(id)) else { continue; };
            let Ok(manifest) = tokio::fs::read(provider.path().join("manifest.json")).await else { continue; };
            let Ok(manifest) = serde_json::from_slice::<Value>(&manifest) else { continue; };
            let Some(directory) = manifest["ephemeral_media_directory"].as_str().filter(|name| crate::connectors::valid_id(name))
                else { continue; };
            let staging = self.data.join(&id).join(directory);
            match tokio::fs::symlink_metadata(&staging).await {
                Ok(info) if info.is_dir() && !info.file_type().is_symlink() => tokio::fs::remove_dir_all(staging).await?,
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }
    pub async fn call_declared(&self,id:&str,params:Value,manifest:Value)->ApiResult<Value>{
        self.call_inner(id,"extension_invoke",params,false,Some(manifest)).await
    }
    pub async fn background_metadata(&self, id:&str, params: Value) -> ApiResult<Value> {
        self.call_inner(id, "metadata", params, true, None).await
    }
    pub fn yield_background(&self) { self.background_yield.notify_waiters(); }
    pub fn frontend_busy(&self) -> bool {
        self.foreground_requests.load(std::sync::atomic::Ordering::Acquire)>0
            || chrono::Utc::now().timestamp()-self.foreground_last_activity.load(std::sync::atomic::Ordering::Relaxed)<8
    }
    pub(crate) fn runtime_gate(&self, id: &str) -> Arc<tokio::sync::RwLock<()>> {
        let mut gates = self.runtime_gates.lock().unwrap();
        gates.retain(|_, gate| gate.strong_count() > 0);
        if let Some(gate) = gates.get(id).and_then(std::sync::Weak::upgrade) { return gate; }
        let gate = Arc::new(tokio::sync::RwLock::new(()));
        gates.insert(id.to_owned(), Arc::downgrade(&gate));
        gate
    }
    async fn call_inner(&self, id: &str, method: &str, params: Value, background: bool, expected_manifest:Option<Value>) -> ApiResult<Value> {
        let mut yielded = Box::pin(self.background_yield.clone().notified_owned());
        if background { yielded.as_mut().enable(); }
        if background && self.frontend_busy() {
            return Err(background_deferred());
        }
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(ApiError::bad("插件 ID 无效"));
        }
        let runtime = self.runtime_gate(id);
        let _runtime=tokio::select! {
            biased;
            _ = yielded.as_mut(), if background => return Err(background_deferred()),
            guard = runtime.read_owned() => guard,
        };
        // Authorization was checked against this exact descriptor before entering the lifecycle lock.
        if let Some(expected)=expected_manifest {
            let current:Value=serde_json::from_slice(&tokio::fs::read(self.dir.join(id).join("manifest.json")).await.map_err(anyhow::Error::from)?).map_err(anyhow::Error::from)?;
            if current!=expected{return Err(ApiError(axum::http::StatusCode::CONFLICT,"plugin_manifest_changed".into(),"插件已更新，请重新读取扩展声明".into()));}
        }
        let catalog = matches!(method, "metadata" | "related_catalog" | "artist_albums" | "album_catalog" | "artist_profile");
        let catalog_batch = matches!(method, "related_catalog" | "artist_albums" | "album_catalog" | "artist_profile"
            | "playlists" | "playlist_tracks" | "playlist_snapshot" | "playlist_apply" | "sync" | "browse" | "recommendations");
        let isolated_candidate = crate::traffic::background() || matches!(method, "lyrics" | "lyric_lookup");
        let playback_read = matches!(method, "resolve" | "search" | "lyrics" | "track_lookup" | "qualities" | "health");
        let descriptor = if catalog || catalog_batch || isolated_candidate || playback_read {
            tokio::fs::read(self.dir.join(id).join("manifest.json")).await.ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()).unwrap_or_default()
        } else { Value::Null };
        let private_catalog = catalog && crate::plugin_contract::authenticated_catalog(&descriptor);
        if private_catalog && !crate::accounts::scope::online_allowed(id) {
            return Ok(json!({"matched":false,"source":id}));
        }
        let anonymous = (catalog && !private_catalog)
            || matches!(method, "public_recommendations" | "comments" | "public_metadata" | "artwork_probe" | "lyric_lookup");
        let supports = |capability: &str| descriptor["capabilities"].as_array()
            .is_some_and(|items| items.iter().any(|v| v == capability));
        let separate_batch = catalog_batch && !anonymous && (!needs_login(&descriptor)
            || supports("parallel_account_rpc_v1") || supports("isolated_background_v1"));
        let isolated = isolated_candidate && !anonymous && !catalog
            && supports(if method == "lyrics" { "isolated_lyrics_v1" } else { "isolated_background_v1" });
        let key = if background { format!("{id}:metadata") }
            // An anonymous lyric request should not queue behind artwork and comments.
            // Only opt-in providers can run another process, still subject to traffic limits.
            else if method == "lyric_lookup" && supports("isolated_lyrics_v1") { format!("{id}:public-lyrics") }
            else if anonymous { format!("{id}:public") }
            else if isolated { format!("{id}:{}", if method=="lyrics" {"lyrics"} else {"background"}) }
            else if separate_batch { format!("{id}:catalog") }
            else { id.to_owned() };
        let finish_playback_read = playback_read && key == id && supports("separate_playback_stream_v1");
        let isolated_credentials = isolated || separate_batch && supports("isolated_background_v1");
        let _admission=tokio::select! {
            biased;
            _ = yielded.as_mut(), if background => return Err(background_deferred()),
            permit=self.traffic.request(id,&key,method,background||crate::traffic::background())=>permit,
        };
        let prepare=async {
            let previous={self.processes.lock().await.get(&key).cloned()};
            if let Some(previous)=previous{let mut process=previous.lock().await;if process.dirty||process.child.try_wait().map_err(anyhow::Error::from)?.is_some(){let _=process.child.kill().await;drop(process);let mut processes=self.processes.lock().await;if processes.get(&key).is_some_and(|p|Arc::ptr_eq(p,&previous)){processes.remove(&key);}}}
            let mut processes = self.processes.lock().await;
            if !processes.contains_key(&key) {
                let dir = self.dir.join(id);
                let entry = dir.join("provider.py");
                if !entry.is_file() {
                    return Err(ApiError::missing());
                }
                let data = self.data.join(if anonymous {format!(".anonymous-{id}")} else {id.to_owned()});
                tokio::fs::create_dir_all(&data)
                    .await
                    .map_err(anyhow::Error::from)?;
                let entry=tokio::fs::canonicalize(entry).await.map_err(anyhow::Error::from)?;
                let local_python=if cfg!(windows){dir.join(".venv/Scripts/python.exe")}else{dir.join(".venv/bin/python")};
                let python=if local_python.is_file(){tokio::fs::canonicalize(local_python.parent().unwrap()).await.map_err(anyhow::Error::from)?.join(local_python.file_name().unwrap()).to_string_lossy().to_string()}else{self.python.clone()};
                let mut command = tokio::process::Command::new(python);
                command
                    .arg("-u")
                    .arg(entry)
                    .env("PYTHONUTF8","1")
                    .env("PYTHONIOENCODING","utf-8")
                    .env("RMUSIC_PROVIDER_DATA_DIR", &data)
                    .env("RMUSIC_PROVIDER_ANONYMOUS", if anonymous {"1"} else {"0"})
                    .env("RMUSIC_PROVIDER_BACKGROUND",if isolated_credentials{"1"}else{"0"})
                    .current_dir(&dir)
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::inherit())
                    .kill_on_drop(true);
                #[cfg(windows)] command.creation_flags(0x08000000);
                let mut child=command.spawn()
                    .map_err(|e| {
                        ApiError(
                            axum::http::StatusCode::SERVICE_UNAVAILABLE,
                            "plugin_start_failed".into(),
                            format!("插件无法启动：{e}"),
                        )
                    })?;
                let input = child.stdin.take().unwrap();
                let output = BufReader::new(child.stdout.take().unwrap());
                processes.insert(
                    key.clone(),
                    Arc::new(Mutex::new(Process {
                        child,
                        input,
                        output,
                        dirty:false,
                        last_used:std::time::Instant::now(),
                    })),
                );
            }
            let process = processes.get(&key).unwrap().clone();
            drop(processes);
            Ok::<_,ApiError>(process)
        };
        let process=tokio::select! {
            biased;
            _ = yielded.as_mut(), if background => return Err(background_deferred()),
            result = prepare => result?,
        };
        let mut p=tokio::select! {
            biased;
            _ = yielded.as_mut(), if background => return Err(background_deferred()),
            guard = process.clone().lock_owned() => guard,
        };
        if background && self.frontend_busy() {
            return Err(background_deferred());
        }
        let request_id = uuid::Uuid::new_v4().to_string();
        let limits=self.traffic.policy.read().unwrap().clone();
        let data = serde_json::to_vec(&json!({"id":request_id,"method":method,"params":params,"request_limits":limits}))
            .map_err(anyhow::Error::from)?;
        let seconds=if method=="extension_invoke" {25}else if method=="search" {15}else if matches!(method,"playlist_snapshot"|"playlist_apply"){300+(limits.playlists_ms/1000+1)*102}else{50};
        let (id, processes, traffic) = (id.to_owned(), self.processes.clone(), self.traffic.clone());
        let limit = if method == "extension_invoke" { 128 * 1024 } else { 16 * 1024 * 1024 };
        let rpc = async move {
            let _admitted = (_runtime, _admission);
            let mut p = RpcFlight { process: &mut p, complete: false };
            let request = tokio::time::timeout(std::time::Duration::from_secs(seconds), async {
                p.input.write_all(&data).await?;
                p.input.write_all(b"\n").await?;
                p.input.flush().await?;
                let mut line = String::new();
                let n = (&mut p.output).take(limit + 1).read_line(&mut line).await?;
                if n == 0 || line.len() > limit as usize {
                    anyhow::bail!("插件意外退出或响应过大");
                }
                let v: Value = serde_json::from_str(&line)?;
                if v["id"].as_str() != Some(&request_id) {
                    anyhow::bail!("插件响应 ID 不匹配");
                }
                Ok::<_, anyhow::Error>(v)
            });
            let (result, deferred) = tokio::select! {
                biased;
                _ = yielded.as_mut(), if background => (Err(anyhow::anyhow!("前台优先，后台资料补全已延后")),true),
                result = request => (result.map_err(|_| anyhow::anyhow!("请求超时")),false),
            };
            let v = match result.and_then(|value| value) {
                Ok(v) => v,
                Err(error) => {
                    let _ = p.child.kill().await;
                    let mut processes = processes.lock().await;
                    if processes.get(&key).is_some_and(|existing| Arc::ptr_eq(existing, &process)) {
                        processes.remove(&key);
                    }
                    if deferred { return Err(background_deferred()); }
                    return Err(ApiError(
                        axum::http::StatusCode::BAD_GATEWAY,
                        "plugin_unavailable".into(),
                        format!("插件请求失败：{error}"),
                    ));
                }
            };
            p.complete = true;
            p.last_used = std::time::Instant::now();
            if let Some(e) = v.get("error") {
                if e["code"].as_str().is_some_and(|code| code.contains("rate_limit")) {
                    traffic.cooldown(&id);
                }
                return Err(ApiError(
                    axum::http::StatusCode::BAD_GATEWAY,
                    e["code"].as_str().unwrap_or("provider_error").into(),
                    e["message"].as_str().unwrap_or("音源暂时不可用").into(),
                ));
            }
            Ok(v.get("result").cloned().unwrap_or(Value::Null))
        };
        if finish_playback_read {
            // The process also owns live media responses. Drain the admitted RPC even
            // when its caller leaves so canceling a lookup cannot terminate that audio.
            tokio::spawn(rpc).await.map_err(anyhow::Error::from)?
        } else {
            rpc.await
        }
    }
    /// Idle workers hold no in-memory source of truth. Persisted login/config is untouched.
    pub async fn release_idle(&self,idle:std::time::Duration)->usize {
        let snapshot=self.processes.lock().await.iter().map(|(key,p)|(key.clone(),p.clone())).collect::<Vec<_>>();let mut released=0;
        for(key,process)in snapshot {let Ok(mut guard)=process.try_lock()else{continue;};if guard.last_used.elapsed()<idle&&!guard.dirty{continue;}
            let mut entries=self.processes.lock().await;
            // A caller may already have acquired this Arc while waiting for the process mutex.
            // Mark dirty before releasing it; that caller will replace it on next invocation.
            if entries.get(&key).is_some_and(|p|Arc::ptr_eq(p,&process))&&Arc::strong_count(&process)==2 {
                guard.dirty=true;entries.remove(&key);drop(entries);let _=guard.child.kill().await;released+=1;
            }
        }released
    }
    pub async fn process_count(&self)->usize {self.processes.lock().await.len()}
    pub async fn stop_all(&self) {
        self.yield_background();
        let processes=std::mem::take(&mut *self.processes.lock().await);
        for (_,process) in processes {let _=process.lock().await.child.kill().await;}
    }
    pub async fn stop(&self, id: &str) {
        self.yield_background();
        for key in [id.to_owned(),format!("{id}:metadata"),format!("{id}:public"),format!("{id}:public-lyrics"),format!("{id}:background"),format!("{id}:lyrics"),format!("{id}:catalog")] {
            let process=self.processes.lock().await.remove(&key);
            if let Some(p) = process {
                let _ = p.lock().await.child.kill().await;
            }
        }
    }

    pub(crate) async fn discard_account_catalog(&self, id: &str) {
        if let Some(process) = self.processes.lock().await.remove(&format!("{id}:catalog")) {
            tokio::spawn(async move { let _ = process.lock().await.child.kill().await; });
        }
    }
}
pub async fn list(State(s): State<AppState>, a: Auth) -> ApiResult<Json<Value>> {
    a.require("read")?;
    let policy=crate::accounts::policy(&s,&a).await?;
    let mut items = vec![];
    let mut dirs = tokio::fs::read_dir(&s.config.plugin_dir)
        .await
        .map_err(anyhow::Error::from)?;
    while let Some(d) = dirs.next_entry().await.map_err(anyhow::Error::from)? {
        let path = d.path().join("manifest.json");
        if !path.is_file() {
            continue;
        }
        let Ok(bytes) = tokio::fs::read(path).await else {
            continue;
        };
        let Ok(mut manifest) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        let id = manifest["id"].as_str().unwrap_or("").to_string();
        if policy.as_ref().is_some_and(|p|!p.providers.contains(&id)){continue;}
        let pid = id.clone();
        let (enabled, context, authenticated, last_health, revision) = s.db.read(move |c| {
            Ok(c.query_row(
                "SELECT COALESCE(p.enabled,1),a.context,a.authenticated,a.updated_at,COALESCE(g.revision,0)
                FROM (SELECT ?1 AS id) m LEFT JOIN plugins p USING(id)
                LEFT JOIN provider_accounts a ON a.provider=m.id
                LEFT JOIN provider_generations g ON g.provider=m.id",
                [pid], |r| Ok((r.get::<_,bool>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,Option<bool>>(2)?,
                    r.get::<_,Option<i64>>(3)?,r.get::<_,i64>(4)?)),
            )?)
        }).await?;
        if !manifest["capabilities"].is_array(){manifest["capabilities"]=json!([]);}
        let login_required = needs_login(&manifest);
        if enabled && login_required && (authenticated.is_none() ||
            last_health.is_none_or(|at| at <= chrono::Utc::now().timestamp() - 60)) {
            refresh_authentication(&s, &id, revision, false).await;
        }
        manifest["enabled"] = json!(enabled);
        manifest["status"] = json!(if enabled { "installed" } else { "disabled" });
        manifest["verified"] = json!(false);
        manifest["authenticated"] = json!(!login_required || enabled && authenticated.unwrap_or_else(||
            context.as_deref().is_some_and(crate::playlist_sync::authenticated_context)));
        manifest["account_context"] = if policy.is_some() { Value::Null } else { json!(context) };
        items.push(manifest);
    }
    Ok(Json(json!({"items":items})))
}

fn needs_login(manifest: &Value) -> bool {
    ["login_types", "authentication"].iter().any(|key|
        manifest[*key].as_array().is_some_and(|items| !items.is_empty()))
        || manifest["capabilities"].as_array().into_iter().flatten().any(|cap|
            matches!(cap.as_str(), Some("login" | "login_qr" | "login_cookie" | "login_webview"
                | "login_challenge_v1" | "authenticated_catalog_v1")))
}

async fn refresh_authentication(s: &AppState, id: &str, revision: i64, forced: bool) {
    let Some(probe) = s.resources.job(&format!("provider-health:{id}")) else { return; };
    {
        let mut probes = s.plugin.health_probes.lock().await;
        let now = std::time::Instant::now();
        if !forced && probes.get(id).is_some_and(|at| *at > now) { return; }
        probes.insert(id.into(), now + std::time::Duration::from_secs(60));
    }
    let state = s.clone();
    let id = id.to_owned();
    tokio::spawn(async move {
        let _probe = probe;
        let params = if forced { json!({"verify_authentication":true}) } else { json!({}) };
        if let Ok(health) = state.plugin.call(&id, "health", params).await {
            let _ = crate::playlist_sync::save_account(&state, &id, &health, false, Some(revision)).await;
        }
    });
}

pub(crate) fn upstream_denied(s: &AppState, id: &str) {
    let (state, id) = (s.clone(), id.to_owned());
    tokio::spawn(async move {
        if !crate::connectors::manifest(&state, &id).await.is_ok_and(|manifest| needs_login(&manifest)) {
            return;
        }
        if let Ok(revision) = crate::provider_session::start(&state, &id).await {
            refresh_authentication(&state, &id, revision, true).await;
        }
    });
}
pub async fn check_enabled(s: &AppState, id: &str) -> ApiResult<()> {
    let pid = id.to_string();
    let enabled =
        s.db.read(move |c| {
            use rusqlite::OptionalExtension;
            Ok(
                c.query_row("SELECT enabled FROM plugins WHERE id=?1", [pid], |r| {
                    r.get::<_, bool>(0)
                })
                .optional()?
                .unwrap_or(true),
            )
        })
        .await?;
    if !enabled {
        return Err(ApiError::bad("音源插件已停用"));
    }
    Ok(())
}
#[derive(Deserialize)]
pub struct Toggle {
    enabled: bool,
}
pub async fn toggle(
    State(s): State<AppState>,
    a: Auth,
    Path(id): Path<String>,
    Json(v): Json<Toggle>,
) -> ApiResult<Json<Value>> {
    a.require("admin")?;
    let pid = id.clone();
    s.db.run(move|c|{crate::provider_session::bump(c,&pid)?;c.execute("INSERT INTO plugins(id,enabled,version) VALUES(?1,?2,'0.1.0') ON CONFLICT(id) DO UPDATE SET enabled=excluded.enabled",rusqlite::params![pid,v.enabled])?;Ok(())}).await?;
    if !v.enabled {
        s.plugin.stop(&id).await;
    }
    s.emit("plugins", json!({}));
    Ok(Json(json!({"id":id,"enabled":v.enabled})))
}
#[derive(Deserialize)]
pub struct Search {
    q: String,
}
pub async fn search(
    State(s): State<AppState>,
    a: Auth,
    Path(id): Path<String>,
    Query(v): Query<Search>,
) -> ApiResult<Json<Value>> {
    a.require("read")?;
    check_enabled(&s, &id).await?;
    if v.q.len() > 500 {
        return Err(ApiError::bad("搜索词过长"));
    }
    let epoch=crate::provider_session::start(&s,&id).await?;
    let mut result = s
        .plugin
        .call(&id, "search", json!({"query":v.q,"q":v.q}))
        .await?;
    let tracks = remember_page(&s, &id, &result, epoch).await?;
    result["items"] = serde_json::to_value(tracks).map_err(anyhow::Error::from)?;
    Ok(Json(result))
}
pub async fn qualities(State(s):State<AppState>,a:Auth,Path((id,track_id)):Path<(String,String)>)->ApiResult<Json<Value>>{
    a.require("read")?;check_enabled(&s,&id).await?;
    if !track_id.starts_with(&format!("{id}:"))||track_id.len()>256{return Err(ApiError::bad("歌曲与音源不匹配"));}
    let descriptor=crate::connectors::manifest(&s,&id).await?;
    if !descriptor["capabilities"].as_array().is_some_and(|values|values.iter().any(|v|v=="qualities")){return Err(ApiError::bad("此音源未提供音质查询"));}
    Ok(Json(s.plugin.call(&id,"qualities",json!({"track_id":track_id})).await?))
}
pub(crate) fn validated_tracks(id: &str, v: &Value) -> ApiResult<Vec<crate::models::Track>> {
    let mut tracks: Vec<crate::models::Track> =
        serde_json::from_value(v.get("items").cloned().unwrap_or(json!([])))
            .map_err(|_| provider_invalid("插件返回曲目格式错误"))?;
    let prefix = format!("{id}:");
    if tracks.len() > 10000 || tracks.iter().any(|t| {
        let suffix = t.id.strip_prefix(&prefix).unwrap_or("");
        t.source != id || suffix.is_empty() || suffix.len() > 256
            || suffix.chars().any(|c| c.is_whitespace() || c.is_control())
            || !t.duration.is_finite() || t.duration < 0.
    }) {
        return Err(provider_invalid("插件曲目 ID 或 source 不属于当前音源"));
    }
    for track in &mut tracks {
        if let Some(data)=track.provider_data.as_object_mut(){data.remove("source_audio");data.remove("artwork_album");}
    }
    Ok(tracks)
}
fn provider_invalid(message: &str) -> ApiError {
    ApiError(axum::http::StatusCode::BAD_GATEWAY, "invalid_provider_response".into(), message.into())
}
pub(crate) async fn remember_page(s: &AppState, id: &str, value: &Value, epoch: i64) -> ApiResult<Vec<crate::models::Track>> {
    let mut tracks = validated_tracks(id, value)?;
    crate::source_observation::hydrate_page(s, id, &mut tracks).await;
    crate::catalog_preview::remember(s, id, epoch, &tracks).await?;
    Ok(tracks)
}

pub(crate) async fn import(s: &AppState, id: &str, v: &Value) -> ApiResult<()> {
    let tracks = validated_tracks(id, v)?;
    s.db.run(move |c| {
        let tx = c.transaction()?;
        for mut t in tracks {
            use rusqlite::OptionalExtension;
            let old=tx.query_row("SELECT * FROM tracks WHERE id=?1",[&t.id],crate::models::Track::from_row).optional()?;
            if let Some(old)=old {
                if old.provider_data["manual_metadata"]==true {continue;}
                if let (Some(new),Some(previous))=(t.provider_data.as_object_mut(),old.provider_data.as_object()){for(k,v)in previous {new.entry(k.clone()).or_insert(v.clone());}}
                if let Some(observed)=old.provider_data.get("source_audio") {t.provider_data["source_audio"]=observed.clone();}
                t.cover_url=t.cover_url.or(old.cover_url);
            }
            if !t.provider_data.is_object(){t.provider_data=json!({});}
            t.provider_data.as_object_mut().unwrap().remove("catalog_browse_only");
            crate::library::upsert(&tx, &t, None, None, 0, 0, None, None)?;
        }
        tx.commit()?;
        Ok(())
    })
    .await?;
    s.emit("library", json!({}));
    Ok(())
}
#[derive(Deserialize)]
pub struct PlaylistQuery {
    collection: Option<String>,
    page: Option<u32>,
}
#[derive(Deserialize)]
pub struct PlaylistTracksQuery {
    page: Option<u32>,
}
fn playlist_page(page: Option<u32>) -> ApiResult<u32> {
    let page = page.unwrap_or(1);
    if !(1..=100000).contains(&page) {
        return Err(ApiError::bad("页码须为 1–100000"));
    }
    Ok(page)
}
pub async fn playlists(
    State(s): State<AppState>, a: Auth, Path(id): Path<String>, Query(v): Query<PlaylistQuery>,
) -> ApiResult<Json<Value>> {
    a.require("read")?;
    check_enabled(&s, &id).await?;
    let page = playlist_page(v.page)?;
    let collection = v.collection.as_deref().unwrap_or("all");
    if !matches!(collection, "all" | "created" | "collected") {
        return Err(ApiError::bad("歌单类型须为 all、created 或 collected"));
    }
    let epoch=crate::provider_session::start(&s,&id).await?;
    let mut result = s.plugin.call(&id, "playlists", json!({"collection":collection,"page":page})).await?;
    let entries = result["items"].as_array().ok_or_else(|| provider_invalid("插件歌单列表格式错误"))?;
    if entries.len() > 1000 || entries.iter().any(|item| {
        item["source"].as_str() != Some(&id) || item["id"].as_str().is_none_or(|v|v.is_empty() || v.len()>256)
            || item["name"].as_str().is_none() || item["track_count"].as_u64().is_none()
            || !matches!(item["kind"].as_str(), Some("created" | "collected" | "liked"))
            || !(item["cover_url"].is_null() || item["cover_url"].is_string())
    }) {
        return Err(provider_invalid("插件返回了无效歌单或其他音源的数据"));
    }
    validate_next_page(&result, page)?;
    if a.role!="external" {
        let items=result["items"].as_array().cloned().unwrap_or_default();
        let account=crate::playlist_sync::remember_directory_page(&s,&a.id,&id,epoch,items).await?;
        if let Some(account)=account { if let Some(items)=result["items"].as_array_mut(){for item in items {item["account_context"]=json!(account);}} }
    }
    Ok(Json(result))
}
pub async fn browse(State(s):State<AppState>,a:Auth,Path(id):Path<String>,Query(v):Query<PlaylistTracksQuery>)->ApiResult<Json<Value>> {
    a.require("read")?;
    check_enabled(&s,&id).await?;
    let manifest=crate::connectors::manifest(&s,&id).await?;
    if !manifest["capabilities"].as_array().is_some_and(|caps|caps.iter().any(|cap|cap=="browse_tracks_v1")){return Err(ApiError::missing());}
    let page=playlist_page(v.page)?;
    let epoch=crate::provider_session::start(&s,&id).await?;
    let result=s.plugin.call(&id,"browse",json!({"page":page})).await?;
    validate_next_page(&result,page)?;
    let tracks=remember_page(&s,&id,&result,epoch).await?;
    Ok(Json(json!({"items":tracks,"next_page":result["next_page"]})))
}
fn validate_next_page(result: &Value, page: u32) -> ApiResult<()> {
    if !result["next_page"].is_null() && result["next_page"].as_u64() != Some(u64::from(page)+1) {
        return Err(provider_invalid("插件返回了无效分页游标"));
    }
    Ok(())
}
pub async fn playlist_tracks(
    State(s): State<AppState>, a: Auth, Path((id, playlist_id)): Path<(String,String)>, Query(v): Query<PlaylistTracksQuery>,
) -> ApiResult<Json<Value>> {
    a.require("read")?;
    check_enabled(&s, &id).await?;
    let page = playlist_page(v.page)?;
    if playlist_id.is_empty() || playlist_id.len()>256 || playlist_id.chars().any(|c|c.is_control()) {
        return Err(ApiError::bad("歌单 ID 无效"));
    }
    let epoch=crate::provider_session::start(&s,&id).await?;
    let cached=crate::playlist_pages::get(&s,&a.id,&id,&playlist_id,page).await?;
    let cache_hit=cached.is_some();
    let account=crate::playlist_pages::context(&s,&id).await?;
    let result=if let Some(value)=cached{value}else{s.plugin.call(&id,"playlist_tracks",json!({"playlist_id":playlist_id,"page":page})).await?};
    if !crate::playlist_pages::validate(&result,&playlist_id,page) {
        return Err(provider_invalid("插件返回的歌单曲目分页无效"));
    }
    let mut result=result;
    // Legacy page-local counters cannot be a complete playlist length when a cursor remains.
    if result.get("total_known").is_none() && !result["next_page"].is_null()
        && result["total"].as_u64().unwrap_or_default() <= result["items"].as_array().map_or(0,Vec::len) as u64 {
        result["total_known"]=json!(false);
    }
    let tracks = remember_page(&s, &id, &result, epoch).await?;
    if !cache_hit{crate::playlist_pages::save(&s,&a.id,&id,&playlist_id,page,account.as_deref(),&result).await?;}
    result["items"]=serde_json::to_value(crate::catalog::prefer_local(&s,tracks).await?).map_err(anyhow::Error::from)?;
    Ok(Json(result))
}
pub async fn login_start(
    State(s): State<AppState>,
    a: Auth,
    Path(id): Path<String>,
    secure: Option<axum::Extension<crate::remote_access::SecureIngress>>,
    payload: Option<Json<Value>>,
) -> ApiResult<Json<Value>> {
    a.require("admin")?;
    let params = payload.map(|Json(v)|v).unwrap_or_else(||json!({}));
    let descriptor=crate::connectors::manifest(&s,&id).await?;
    let params = crate::plugin_contract::login_parameters(&descriptor, params)?;
    let kind = params["type"].as_str().unwrap_or("").to_owned();
    if has_login_challenge(&descriptor)
        && descriptor["authentication"].as_array().into_iter().flatten().any(|option| {
            option["id"] == kind.as_str() && option["fields"].as_array().into_iter()
                .flatten().any(|field| field["kind"] == "secret")
        })
    {
        require_secure_provider_login(secure)?;
    }
    check_enabled(&s,&id).await?;
    let mut result=s.plugin.call(&id,"login_start",params).await?;
    if let Some(url) = result.get("authorization_url") {
        if url.as_str().and_then(|text| url::Url::parse(text).ok())
            .is_none_or(|url| url.scheme() != "https" || url.host_str().is_none()
                || !url.username().is_empty() || url.password().is_some()) {
            return Err(provider_invalid("音源返回了无效的授权地址"));
        }
    }
    result["provider_name"]=descriptor["name"].clone();
    let login_type=result["login_type"].as_str().unwrap_or(&kind);
    result["login_copy"]=descriptor["login_copy"][login_type].clone();
    if result["status"] == "authenticated" {
        crate::playlist_sync::switching(&s,&id).await?;
        let health=s.plugin.call(&id,"health",json!({})).await?;
        crate::playlist_sync::record_account(&s,&id,&health,true).await?;
    } else if result["session_id"].is_string() {
        crate::playlist_sync::switching(&s,&id).await?;
    }
    Ok(Json(result))
}
pub async fn login_poll(
    State(s): State<AppState>,
    a: Auth,
    Path((id, session)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    a.require("admin")?;
    check_enabled(&s,&id).await?;
    let result=s.plugin.call(&id,"login_poll",json!({"session_id":session})).await?;
    finish_provider_login(&s, &id, &result).await?;
    Ok(Json(result))
}

fn has_login_challenge(manifest: &Value) -> bool {
    manifest["capabilities"].as_array()
        .is_some_and(|items| items.iter().any(|item| item == "login_challenge_v1"))
}

fn require_secure_provider_login(secure: Option<axum::Extension<crate::remote_access::SecureIngress>>) -> ApiResult<()> {
    if secure.is_some() {
        return Ok(());
    }
    Err(ApiError(axum::http::StatusCode::UPGRADE_REQUIRED, "encrypted_login_required".into(),
        "音源密码和验证码需要通过 HTTPS 或原生加密连接提交".into()))
}

async fn finish_provider_login(s: &AppState, id: &str, result: &Value) -> ApiResult<()> {
    if matches!(result["status"].as_str(), Some("authenticated" | "error" | "expired" | "refused" | "cancelled")) {
        let health = s.plugin.call(id, "health", json!({})).await?;
        if health["login_pending"] != true {
            crate::playlist_sync::record_account(s, id, &health, true).await?;
        }
    }
    Ok(())
}

#[derive(serde::Deserialize)]
pub struct ProviderLoginChallenge {
    code: String,
}

pub async fn login_challenge(
    State(s): State<AppState>,
    a: Auth,
    Path((id, session)): Path<(String, String)>,
    secure: Option<axum::Extension<crate::remote_access::SecureIngress>>,
    Json(challenge): Json<ProviderLoginChallenge>,
) -> ApiResult<Json<Value>> {
    a.require("admin")?;
    require_secure_provider_login(secure)?;
    if !challenge.code.is_empty()
        && (challenge.code.len() != 6 || !challenge.code.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return Err(ApiError::bad("请输入六位数字验证码"));
    }
    check_enabled(&s, &id).await?;
    if !has_login_challenge(&crate::connectors::manifest(&s, &id).await?) {
        return Err(ApiError::bad("此音源未提供验证码接口"));
    }
    let result = s.plugin.call(&id, "login_challenge", json!({"session_id": session, "code": challenge.code})).await?;
    finish_provider_login(&s, &id, &result).await?;
    Ok(Json(result))
}
pub async fn health(
    State(s): State<AppState>,
    a: Auth,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    a.require("admin")?;
    check_enabled(&s, &id).await?;
    let result=s.plugin.call(&id,"health",json!({})).await?;crate::playlist_sync::record_account(&s,&id,&result,false).await?;Ok(Json(result))
}
pub async fn logout(State(s):State<AppState>,a:Auth,Path(id):Path<String>)->ApiResult<Json<Value>> {
    a.require("admin")?;
    let manifest=crate::connectors::manifest(&s,&id).await?;
    if !manifest["capabilities"].as_array().is_some_and(|caps|caps.iter().any(|cap|cap=="logout")){return Err(ApiError::bad("此音源未提供退出登录接口"));}
    crate::playlist_sync::switching(&s,&id).await?;
    let result=s.plugin.call(&id,"logout",json!({})).await;
    let health=s.plugin.call(&id,"health",json!({})).await?;
    crate::playlist_sync::record_account(&s,&id,&health,true).await?;
    result?;
    s.plugin.stop(&id).await;
    Ok(Json(health))
}
pub async fn sync(
    State(s): State<AppState>,
    a: Auth,
    Path(id): Path<String>,
    Json(v): Json<Value>,
) -> ApiResult<Json<Value>> {
    a.require("library")?;
    check_enabled(&s, &id).await?;
    let result = s.plugin.call(&id, "sync", v).await?;
    import(&s, &id, &result).await?;
    Ok(Json(result))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test] async fn idle_processes_are_reaped_and_restart_from_saved_data(){
        let dir=tempfile::tempdir().unwrap();let state=fixture(dir.path()).await;
        std::fs::write(state.config.plugin_dir.join("example/response.json"),"{\"ok\":true}").unwrap();
        state.plugin.call("example","health",json!({})).await.unwrap();assert_eq!(state.plugin.process_count().await,1);
        assert_eq!(state.plugin.release_idle(std::time::Duration::ZERO).await,1);assert_eq!(state.plugin.process_count().await,0);
        assert_eq!(state.plugin.call("example","health",json!({})).await.unwrap()["ok"],true);state.plugin.stop_all().await;assert_eq!(state.plugin.process_count().await,0);
    }
    fn track(id: &str, source: &str) -> Value {
        json!({"id":id,"title":"真实歌单夹具","artist":"艺术家","album":"专辑","album_artist":"艺术家",
            "duration":30.0,"track_number":1,"disc_number":1,"source":source,"format":"unknown",
            "sample_rate":0,"bit_depth":0,"channels":0,"bitrate":0,"cover_url":null,
            "recording_id":id,"available":true,"created_at":0,"provider_data":{}})
    }
    fn auth(scopes: &[&str]) -> Auth {
        Auth { id:"test".into(),username:"test".into(),role:"member".into(),totp_enabled:false,
            interactive:false,scopes:scopes.iter().map(|v|v.to_string()).collect(),session_hash:String::new() }
    }
    async fn fixture(dir: &std::path::Path) -> AppState {
        let config = Config { data:dir.join("data"),web:dir.join("web"),base_path:String::new(),public_url:None,
            plugin_dir:dir.join("plugins"),python:std::env::var("RMUSIC_TEST_PYTHON").unwrap_or_else(|_|if cfg!(windows){"python".into()}else{"python3".into()}) };
        std::fs::create_dir_all(&config.data).unwrap();
        let plugin = config.plugin_dir.join("example");
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::write(plugin.join("provider.py"),
            "import json,sys,pathlib\nfor line in sys.stdin:\n r=json.loads(line)\n v=json.loads(pathlib.Path(__file__).with_name('response.json').read_text(encoding='utf-8'))\n print(json.dumps({'id':r['id'],'result':v}),flush=True)\n").unwrap();
        let db = crate::db::Db::open(&dir.join("db.sqlite")).unwrap();
        AppState::new(db, config, "test".into()).await.unwrap()
    }
    #[tokio::test]
    async fn closure_cancelled_rpc_cannot_deliver_an_old_response_to_the_next_request(){
        let temp=tempfile::tempdir().unwrap();let s=fixture(temp.path()).await;let dir=s.config.plugin_dir.join("example");
        std::fs::write(dir.join("provider.py"),"import json,sys,time,pathlib\nfor line in sys.stdin:\n r=json.loads(line)\n if r['method']=='blocked': pathlib.Path(__file__).with_name('started').write_text('yes');time.sleep(10)\n print(json.dumps({'id':r['id'],'result':{'method':r['method']}}),flush=True)\n").unwrap();
        let plugin=s.plugin.clone();let task=tokio::spawn(async move{plugin.call("example","blocked",json!({})).await});
        tokio::time::timeout(std::time::Duration::from_secs(3),async{while !dir.join("started").exists(){tokio::time::sleep(std::time::Duration::from_millis(10)).await;}}).await.unwrap();task.abort();let _=task.await;
        assert_eq!(s.plugin.call("example","health",json!({})).await.unwrap()["method"],"health");s.plugin.stop("example").await;
    }

    #[tokio::test]
    async fn cancelling_a_read_does_not_close_a_playback_source_owned_by_the_worker() {
        let temp = tempfile::tempdir().unwrap();
        let s = fixture(temp.path()).await;
        let dir = s.config.plugin_dir.join("example");
        std::fs::write(dir.join("manifest.json"),
            r#"{"id":"example","capabilities":["separate_playback_stream_v1"]}"#).unwrap();
        std::fs::write(dir.join("provider.py"), r#"
import json, os, pathlib, sys, time
for line in sys.stdin:
    request = json.loads(line)
    if request['params'].get('wait'):
        method = request['method']
        pathlib.Path(method + '-started').touch()
        while not pathlib.Path(method + '-release').exists():
            time.sleep(.01)
    print(json.dumps({'id':request['id'], 'result':{'pid':os.getpid()}}), flush=True)
"#).unwrap();
        let source = s.plugin.call("example", "resolve", json!({})).await.unwrap();
        for method in ["resolve", "search"] {
            let plugin = s.plugin.clone();
            let pending = tokio::spawn(async move {
                plugin.call("example", method, json!({"wait":true})).await
            });
            tokio::time::timeout(std::time::Duration::from_secs(3), async {
                while !dir.join(format!("{method}-started")).exists() {
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            }).await.unwrap();
            pending.abort();
            assert!(pending.await.unwrap_err().is_cancelled());
            std::fs::write(dir.join(format!("{method}-release")), "").unwrap();
            let next = s.plugin.call("example", "resolve", json!({})).await.unwrap();
            assert_eq!(source["pid"], next["pid"], "cancelling {method} closed the active playback server");
        }
        s.plugin.stop("example").await;
    }

    #[tokio::test]
    async fn account_catalog_work_does_not_block_realtime_rpc() {
        let temp = tempfile::tempdir().unwrap();
        let s = fixture(temp.path()).await;
        let dir = s.config.plugin_dir.join("example");
        std::fs::write(dir.join("manifest.json"), r#"{"id":"example","capabilities":["authenticated_catalog_v1","parallel_account_rpc_v1"]}"#).unwrap();
        std::fs::write(dir.join("provider.py"), r#"
import json, os, pathlib, sys, time
account = pathlib.Path(os.environ['RMUSIC_PROVIDER_DATA_DIR']) / 'account'
for line in sys.stdin:
    request = json.loads(line)
    method = request['method']
    if method == 'login_start':
        account.write_text('test-account')
    if method == 'playlist_snapshot':
        pathlib.Path('started').touch()
        while not pathlib.Path('release').exists():
            time.sleep(.01)
    print(json.dumps({'id': request['id'], 'result': {'method':method, 'account':account.read_text(),
          'anonymous':os.environ['RMUSIC_PROVIDER_ANONYMOUS'] == '1'}}), flush=True)
"#).unwrap();
        s.plugin.call("example", "login_start", json!({})).await.unwrap();
        let plugin = s.plugin.clone();
        let batch = tokio::spawn(async move { plugin.call("example", "playlist_snapshot", json!({})).await });
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while !dir.join("started").exists() { tokio::time::sleep(std::time::Duration::from_millis(10)).await; }
        }).await.unwrap();
        let unrelated = s.plugin.runtime_gate("other-provider");
        let _unrelated_update = unrelated.write().await;
        let realtime = tokio::time::timeout(std::time::Duration::from_secs(4), async {
            for method in ["resolve", "qualities", "lyrics"] {
                let result = s.plugin.call("example", method, json!({})).await.unwrap();
                assert_eq!(result, json!({"method":method,"account":"test-account","anonymous":false}));
            }
        }).await;
        assert!(!batch.is_finished());
        std::fs::write(dir.join("release"), "1").unwrap();
        assert_eq!(batch.await.unwrap().unwrap()["account"], "test-account");
        realtime.expect("catalog work must not hold the realtime RPC lane");
        s.plugin.stop("example").await;
    }

    #[tokio::test]
    async fn denied_audio_rechecks_authentication_during_regular_health_cooldown() {
        use axum::{http::{Method,StatusCode}, routing::get, Router};
        let temp = tempfile::tempdir().unwrap();
        let s = fixture(temp.path()).await;
        let dir = s.config.plugin_dir.join("example");
        let origin = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        std::fs::write(dir.join("audio-url"), format!("http://{}/audio", origin.local_addr().unwrap())).unwrap();
        let app = Router::new().route("/audio", get(|| async { StatusCode::FORBIDDEN }));
        let server = tokio::spawn(async move { axum::serve(origin, app).await.unwrap(); });
        std::fs::write(dir.join("manifest.json"), r#"{"id":"example","capabilities":["authenticated_catalog_v1"]}"#).unwrap();
        std::fs::write(dir.join("provider.py"), r#"
import json, pathlib, sys
for line in sys.stdin:
    request = json.loads(line)
    if request['method'] == 'health':
        assert request['params']['verify_authentication']
        result = {'authenticated':False,'auth_status':'expired','account_context':'account-42'}
    else:
        result = {'url':pathlib.Path('audio-url').read_text(),'cache_allowed':False,'format':'wav'}
    print(json.dumps({'id':request['id'],'result':result}),flush=True)
"#).unwrap();
        crate::playlist_sync::record_account(&s, "example", &json!({"authenticated":true,"account_context":"account-42"}), true).await.unwrap();
        s.plugin.health_probes.lock().await.insert("example".into(), std::time::Instant::now() + std::time::Duration::from_secs(60));
        let mut events = s.events.subscribe();
        let track: crate::models::Track = serde_json::from_value(track("example:song", "example")).unwrap();
        let source = crate::source_stream::open(&s, &track, "best", None).await.unwrap();
        let error = crate::media::remote_response(s.clone(), track, "best".into(), None, Method::GET, source).await.unwrap_err();
        assert_eq!(error.1, "upstream_denied");
        let event = tokio::time::timeout(std::time::Duration::from_secs(3), events.recv()).await.unwrap().unwrap();
        assert_eq!(event["type"], "plugins");
        let authenticated = s.db.read(|c| Ok(c.query_row("SELECT authenticated FROM provider_accounts WHERE provider='example'", [], |row| row.get::<_,bool>(0))?)).await.unwrap();
        assert!(!authenticated);
        s.plugin.stop("example").await;
        server.abort();
    }
    #[test]
    fn imported_tracks_must_belong_to_provider_before_any_write() {
        assert!(validated_tracks("qqmusic", &json!({"items":[track("qqmusic:Valid123", "qqmusic")]})).is_ok());
        for (id, source) in [("local:file", "qqmusic"), ("qqmusic:Valid123", "local"), ("qqmusic:", "qqmusic"), ("qqmusic:bad id", "qqmusic")] {
            let result=validated_tracks("qqmusic", &json!({"items":[track("qqmusic:Valid123", "qqmusic"),track(id,source)]}));
            assert_eq!(result.unwrap_err().0, axum::http::StatusCode::BAD_GATEWAY);
        }
    }
    #[tokio::test]
    async fn foreground_preemption_is_not_lost_during_background_startup() {
        let temp=tempfile::tempdir().unwrap();let s=fixture(temp.path()).await;
        let dir=s.config.plugin_dir.join("qqmusic");std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("provider.py"),"import json,sys,pathlib\nfor line in sys.stdin:\n r=json.loads(line);pathlib.Path('request-sent').write_text('yes')\n print(json.dumps({'id':r['id'],'result':{}}),flush=True)\n").unwrap();
        let gate=s.plugin.processes.lock().await;
        let mut background=Box::pin(s.plugin.background_metadata("qqmusic",json!({})));
        assert!(futures_util::poll!(background.as_mut()).is_pending());
        s.plugin.yield_background();
        let deferred=tokio::time::timeout(std::time::Duration::from_millis(500),background.as_mut()).await;
        drop(gate);
        assert_eq!(deferred.expect("后台等待启动锁时也必须让路").unwrap_err().1,"background_deferred");
        assert!(!dir.join("request-sent").exists());
        s.plugin.stop("qqmusic").await;
    }
    #[tokio::test]
    async fn authenticated_catalog_uses_account_process_but_public_requests_stay_anonymous() {
        let temp = tempfile::tempdir().unwrap();
        let s = fixture(temp.path()).await;
        let dir = s.config.plugin_dir.join("example");
        std::fs::write(dir.join("manifest.json"), r#"{"capabilities":["authenticated_catalog_v1"]}"#).unwrap();
        std::fs::write(dir.join("provider.py"), concat!(
            "import json,os,sys\n",
            "signed_in = False\n",
            "for line in sys.stdin:\n",
            " r=json.loads(line)\n",
            " if r['method']=='login_start': signed_in = True\n",
            " print(json.dumps({'id':r['id'],'result':{'signed_in':signed_in,",
            "'anonymous':os.environ['RMUSIC_PROVIDER_ANONYMOUS'] == '1'}}),flush=True)\n",
        )).unwrap();
        s.plugin.call("example", "login_start", json!({})).await.unwrap();
        for method in ["related_catalog", "artist_albums", "album_catalog", "metadata"] {
            let result = s.plugin.call("example", method, json!({})).await.unwrap();
            assert_eq!(result, json!({"signed_in":true,"anonymous":false}), "{method}");
        }
        let result = s.plugin.call("example", "public_metadata", json!({})).await.unwrap();
        assert_eq!(result, json!({"signed_in":false,"anonymous":true}));
        let external = Auth {role:"external".into(),..auth(&["read"])};
        let denied = crate::accounts::scope::REQUEST.scope(
            (external,Some(crate::accounts::Policy {local_library:true,..Default::default()})),
            s.plugin.call("example", "metadata", json!({})),
        ).await.unwrap();
        assert_eq!(denied, json!({"matched":false,"source":"example"}));
        s.plugin.stop("example").await;
    }
    #[tokio::test]
    async fn read_browse_uses_real_rpc_previews_tracks_and_rejects_foreign_data() {
        let temp=tempfile::tempdir().unwrap();
        let state=fixture(temp.path()).await;
        let file=state.config.plugin_dir.join("example/response.json");
        std::fs::write(&file,json!({"items":[track("example:track1","example")],"total":1,"playlist_id":"liked","next_page":null}).to_string()).unwrap();
        let response=playlist_tracks(State(state.clone()),auth(&["read"]),Path(("example".into(),"liked".into())),Query(PlaylistTracksQuery{page:Some(1)})).await.unwrap();
        assert_eq!(response.0["items"][0]["id"],"example:track1");
        std::fs::write(&file,json!({"items":[track("example:track1","example")],"total":1,"playlist_id":"liked","next_page":2}).to_string()).unwrap();
        let partial=playlist_tracks(State(state.clone()),auth(&["read"]),Path(("example".into(),"liked".into())),Query(PlaylistTracksQuery{page:Some(1)})).await.unwrap();
        assert_eq!(partial.0["total_known"],false);
        let preview = crate::catalog_preview::track(&state,"example:track1").await.unwrap().unwrap();
        assert_eq!(preview.source, "example");
        let manifest=state.config.plugin_dir.join("example/manifest.json");
        std::fs::write(manifest,r#"{"id":"example","capabilities":["metadata"]}"#).unwrap();
        std::fs::write(&file,json!({"source":"example","matched":true,
            "track":{"id":"example:track1"},"background":{"description":"Preview metadata"}}).to_string()).unwrap();
        let mut events=state.events.subscribe();
        let details=crate::catalog::background(State(state.clone()),auth(&["read"]),
            Path("example:track1".into()),Query(Default::default())).await.unwrap();
        assert_eq!(details.0["background"]["description"],"Preview metadata");
        while let Ok(event)=events.try_recv() {assert_ne!(event["type"],"library");}
        std::fs::write(&file,json!({"items":[track("local:foreign","local")],"total":1,"playlist_id":"liked","next_page":null}).to_string()).unwrap();
        let err=playlist_tracks(State(state.clone()),auth(&["read"]),Path(("example".into(),"liked".into())),Query(PlaylistTracksQuery{page:None})).await.unwrap_err();
        assert_eq!(err.1,"invalid_provider_response");
        let count=state.db.run(|c|Ok(c.query_row("SELECT COUNT(*) FROM tracks",[],|r|r.get::<_,u32>(0))?)).await.unwrap();
        assert_eq!(count,0);
        state.plugin.stop("example").await;
    }
    #[tokio::test]
    async fn playlist_scope_collection_and_page_are_checked_before_rpc() {
        let temp=tempfile::tempdir().unwrap();
        let state=fixture(temp.path()).await;
        let forbidden=playlists(State(state.clone()),auth(&["control"]),Path("example".into()),Query(PlaylistQuery{collection:None,page:None})).await.unwrap_err();
        assert_eq!(forbidden.0,axum::http::StatusCode::FORBIDDEN);
        for query in [PlaylistQuery{collection:Some("favorites".into()),page:None},PlaylistQuery{collection:None,page:Some(0)}] {
            assert_eq!(playlists(State(state.clone()),auth(&["read"]),Path("example".into()),Query(query)).await.unwrap_err().0,axum::http::StatusCode::BAD_REQUEST);
        }
        assert!(state.plugin.processes.lock().await.is_empty());
        std::fs::write(state.config.plugin_dir.join("example/response.json"),json!({"items":[{"id":"liked","name":"我喜欢","track_count":3,"cover_url":null,"source":"example","kind":"liked"}],"next_page":2}).to_string()).unwrap();
        let response=playlists(State(state.clone()),auth(&["read"]),Path("example".into()),Query(PlaylistQuery{collection:None,page:None})).await.unwrap();
        assert_eq!(response.0["items"][0]["kind"],"liked");
        assert!(validate_next_page(&json!({"next_page":1}),1).is_err());
        state.plugin.stop("example").await;
    }
}
