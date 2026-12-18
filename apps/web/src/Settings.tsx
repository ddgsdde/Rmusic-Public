import {LoginArtwork} from "./LoginArtwork";
import {QuickSettings} from "./WorkspacePanels";
import {LibraryCurate} from "./LibraryCurate";
import {ArtworkMaintenance} from "./ArtworkMaintenance";
import {ProviderAccount} from "./ProviderAccount";
import "./ProviderLogin.css";
import {SkinStudio} from "./studio/SkinStudio";
import {mobileQuery} from "./MobileShell";
import {CatalogScrapeSettings} from "./CatalogScrapeSettings";
import {MetadataPriority} from "./MetadataPriority";
import {MergeSuggestionsPanel} from "./MergeSuggestionsPanel";
import {PluginWorkbench} from "./music/PluginWorkbench";
import { useEffect, useRef, useState } from "react";
import {
  Check,
  FolderPlus,
  KeyRound,
  LoaderCircle,
  Pin,
  PinOff,
  Plus,
  RefreshCw,
  Trash2,
} from "lucide-react";
import type {
  CacheEntry,
  CacheEvictionMode,
  CachePruneResult,
  CacheTiers,
  ConnectionProfile,
  Endpoint,
  ProviderAuthentication,
  ProviderManifest,
  ProviderLoginPoll,
  ProviderLoginType,
  RMusicClient,
  User,
  Zone,
} from "@r-music/sdk";
import type { Preferences } from "./App";
import { IconButton, Modal } from "./components";
import { formatBytes } from "./formatBytes";
import {DirectoryPicker} from "./DirectoryPicker";
import {BackupSettings} from "./BackupSettings";
import { ConnectionQuality } from "./ConnectionQuality";
import { CoreConnections } from "./CoreConnections";
import type { CoreAddress } from "@r-music/sdk";
import { isNative } from "./native";
import { NativeSettings } from "./NativeSettings";
import { NativeCacheSettings } from "./NativeCache";
import { AccountSecurity } from "./AccountSecurity";
import { AccountManagement } from "./AccountManagement";
import { ExternalAccounts } from "./ExternalAccounts";
import {CoreExtensions,PluginConfiguration} from "./CoreExtensions";
import { PluginImport } from "./PluginImport";
import {ProviderQuality} from "./ProviderQuality";
import {ProviderPlaybackPolicy} from "./ProviderPlaybackPolicy";
import {CoreLyricSettings} from "./CoreLyricSettings";
import {RemoteAccessSettings} from "./RemoteAccessSettings";
import {BackgroundTasks,CoreResourceSettings} from "./BackgroundTasks";
import {CacheRepair} from "./CacheRepair";
import { saveApiFile } from "./fileDownload";
import { errorMessage } from "./errorRecovery";
import {
  mergeProviderLoginPoll,
  providerLoginCopy,
  providerLoginFinished,
  providerLoginStatusLabel,
  providerLoginSucceeded,
  requestProviderLogin,
  type ActiveProviderLogin,
} from "./providerLogin";
interface Root {
  id: string;
  path: string;
}
interface Token {
  id: string;
  name: string;
  scopes: string[];
  created_at: string;
}
interface Cache {
  total?:number;
  limit_bytes: number;
  used_bytes: number;
  directory?: string;
  portable_directory?:string;
  eviction?: CacheEvictionMode;
  portable_bytes?: number;
  retired_bytes?:number;
  capacity_blocked?:boolean;
  tiers?:CacheTiers;
  entries: (Partial<CacheEntry> & {
    id: string;
    track_id: string;
    size: number;
    complete: boolean;
    pinned: boolean;
    playlist_protected?:boolean;
    canonical?:boolean;
    format: string;
    title?: string | null;
    artist?: string | null;
    play_count?: number;
    exports?: {
      status: string;
      path?: string | null;
      size?: number;
      error?: string | null;
    } | null;
  })[];
}

const PROTECTION_LABELS:Record<string,string>={
  pinned:"已置顶",
  manual:"手动下载",
  favorite:"我喜欢",
  playlist:"歌单保留",
  playing:"正在播放",
  queued:"队列中",
  active:"读取中",
};

const PRUNE_PRESETS=[
  {days:30,label:"超过 1 个月未听"},
  {days:90,label:"超过 3 个月未听"},
  {days:180,label:"超过 6 个月未听"},
  {days:365,label:"超过 12 个月未听"},
  {days:730,label:"超过 24 个月以上未听"},
];
export function SettingsView({
  api,
  preferences,
  savePreferences,
  plugins,
  user,
  notify,
  onError,
  refreshLibrary,
  profiles,
  connect,
  openZones,onUserChange,openCache=false,openLibraryFiles,
}: {
  api: RMusicClient;
  preferences: Preferences;
  savePreferences: (patch: Partial<Preferences>) => Promise<void>;
  plugins: ProviderManifest[];
  user: User;
  onUserChange?:(user:User)=>void;
  notify: (message: string) => void;
  onError: (error: unknown) => void;
  refreshLibrary: () => void;
  profiles: ConnectionProfile[];
  connect: (url: string, fingerprint?: string, alternatives?:CoreAddress[]) => void;
  zone?:Zone;endpoint?:Endpoint;refreshZones:()=>Promise<unknown>;
  openZones?:()=>void;
  openCache?:boolean;
  openLibraryFiles?:()=>void;
  logout?:()=>Promise<void>;
}) {
  const mobileLayout=window.matchMedia?.(mobileQuery).matches;
  const [pluginConfig,setPluginConfig]=useState<string|null>(null);
  const [scope,setScope]=useState<"core"|"client">(()=>!openCache&&window.matchMedia?.(mobileQuery).matches?"client":"core");
  const [tab, setTab] = useState(()=>openCache?"cache":window.matchMedia?.(mobileQuery).matches?"appearance":"sources");
  const [deviceAlias,setDeviceAlias]=useState(()=>localStorage.getItem("rmusic.device-name")||localStorage.getItem("rmusic.detected-device-name")||"");
  const [roots, setRoots] = useState<Root[]>([]);
  const [path, setPath] = useState("");
  const [cache, setCache] = useState<Cache | null>(null);
  const [cacheOffset,setCacheOffset]=useState(0);
  const [cacheScope,setCacheScope]=useState<"temporary"|"archive">("temporary");
  const [logs,setLogs]=useState(false);
  const [advancedProviders,setAdvancedProviders]=useState(false);
  const cacheGeneration=useRef(0);
  const cacheReading=useRef<number|null>(null);
  const cacheLifetime=useRef<AbortController|null>(null);
  const cacheContext=useRef({api,scope,tab,cacheOffset,cacheScope});
  const [cacheLimit, setCacheLimit] = useState(2);
  const [cacheDirectory, setCacheDirectory] = useState("");
  const [portableDirectory,setPortableDirectory]=useState("");
  const [memoryLimit,setMemoryLimit]=useState(128);
  const [archiveLimit,setArchiveLimit]=useState("");
  const [cacheEviction,setCacheEviction]=useState<CacheEvictionMode>("least_played");
  const [pruneDays,setPruneDays]=useState<number>(90);
  const [prunePreview,setPrunePreview]=useState<Extract<CachePruneResult,{dry_run:true}>|null>(null);
  const [tokens, setTokens] = useState<Token[]>([]);
  const [tokenName, setTokenName] = useState("Home Assistant");
  const [newToken, setNewToken] = useState("");
  const [tokenScopes, setTokenScopes] = useState(["read", "control"]);
  const [login, setLogin] = useState<ActiveProviderLogin | null>(null);
  const [loginForm, setLoginForm] = useState<{provider:string;option:ProviderAuthentication} | null>(null);
  const [loginFormError, setLoginFormError] = useState("");
  const loginGeneration = useRef(0);
  const [submittingCode, setSubmittingCode] = useState(false);
  const startingLogin = login?.status === "starting";
  const [working, setWorking] = useState("");

  const loadRoots = () =>
    api.get<{ items: Root[] }>("/library/roots").then((r) => setRoots(r.items));
  const loadTokens = () =>
    api
      .get<Token[] | { items: Token[] }>("/auth/tokens")
      .then((r) => setTokens(Array.isArray(r) ? r : r.items));
  const loadCache = async (drafts=false) => {
    const current=()=>{const context=cacheContext.current;return context.api===api&&context.scope===scope&&context.tab===tab&&context.cacheOffset===cacheOffset&&context.cacheScope===cacheScope;};
    if(!current())return;
    const generation=++cacheGeneration.current;cacheReading.current=generation;
    try {
      const result=await api.request<Cache>(`/cache?limit=50&offset=${cacheOffset}&scope=${cacheScope}`,{signal:cacheLifetime.current?.signal});
      if(!current()||generation!==cacheGeneration.current)return;
      setCache(result);
      if(drafts){
        setCacheLimit(result.limit_bytes/1024**3);setCacheDirectory(result.directory||"");setPortableDirectory(result.portable_directory||"");
        setMemoryLimit((result.tiers?.memory.limit_bytes ?? 128*1024**2)/1024**2);
        const limit=result.tiers?.archive.limit_bytes;
        setArchiveLimit(limit==null?"":String(limit/1024**3));
        setCacheEviction(result.eviction??"least_played");
      }
    } finally {if(cacheReading.current===generation)cacheReading.current=null;}

  };
  useEffect(()=>{
    const controller=new AbortController();cacheLifetime.current=controller;cacheContext.current={api,scope,tab,cacheOffset,cacheScope};
    return()=>{controller.abort();cacheGeneration.current++;cacheReading.current=null;};
  },[api,scope,tab,cacheOffset,cacheScope]);
  useEffect(()=>{const lifetime=cacheLifetime.current;if(scope==="core"&&user.role==="admin"&&tab==="cache")void loadCache(cacheOffset===0).catch(error=>{if(!lifetime?.signal.aborted)onError(error);});},[api,scope,tab,cacheOffset,cacheScope]);
  useEffect(() => {
    if(scope==="core"&&user.role==="admin"){if(tab==="library")loadRoots().catch(onError);if(tab==="account")loadTokens().catch(onError);}
  }, [api,scope,tab]);
  useEffect(() => {
    if (scope !== "core" || user.role !== "admin" || tab !== "cache") return;
    const timer = setInterval(() => {
      if (!document.hidden && cacheReading.current===null) void loadCache(false).catch(() => {});
    }, 3000);
    return () => clearInterval(timer);
  }, [api, tab,scope,cacheOffset,user.role]);
  useEffect(() => {
    if (!login?.session_id || providerLoginFinished(login.status) || submittingCode) return;
    const sessionId = login.session_id;
    let active = true;
    let inFlight = false;
    const generation = loginGeneration.current;
    const poll = () => {
      if (!active || inFlight || generation !== loginGeneration.current) return;
      inFlight = true;
      api
        .get<ProviderLoginPoll>(
          `/providers/${encodeURIComponent(login.provider)}/login/${encodeURIComponent(sessionId)}`,
        )
        .then((r) => {
          if (active && generation === loginGeneration.current) {
            if (login.status === "verification_required" && r.status === "verification_required") return;
            setLogin((old) =>
              mergeProviderLoginPoll(old, login.provider, sessionId, r),
            );
            if (providerLoginSucceeded(r.status))
              notify("音源账号登录成功");
          }
        })
        .catch((error) => {
          if (login.status === "verification_required") return;
          if (active && generation === loginGeneration.current)
            setLogin((old) =>
              mergeProviderLoginPoll(old, login.provider, sessionId, {
                status: "error",
                error: errorMessage(error),
              }),
            );
        })
        .finally(() => {
          inFlight = false;
        });
    };
    const timer = setInterval(poll, login.status === "verification_required" ? 5000 : 1800);
    return () => {
      active = false;
      clearInterval(timer);
    };
  }, [api, login?.provider, login?.session_id, login?.status, notify, submittingCode]);
  async function act(id: string, task: () => Promise<unknown>) {
    setWorking(id);
    try {
      await task();
    } catch (error) {
      onError(error);
    } finally {
      setWorking("");
    }
  }
  async function startLogin(provider: string, type?: ProviderLoginType, credentials?: Record<string, string>) {
    const generation = ++loginGeneration.current;
    const providerName = plugins.find(plugin => plugin.id === provider)?.name;
    setLoginFormError("");
    setLogin({provider, provider_name:providerName, status:"starting", login_type:type});
    try {
      const result = await requestProviderLogin(api, provider, type, credentials);
      if (generation !== loginGeneration.current) return;
      setLogin({provider, provider_name:providerName, ...result, login_type:result.login_type || type});
      if (providerLoginSucceeded(result.status)) notify("音源账号登录成功");
    } catch (error) {
      if (generation !== loginGeneration.current) return;
      setLogin(null);
      if (credentials) setLoginFormError(errorMessage(error));
      else onError(error);
    }
  }
  function closeLogin() {
    if (login?.status === "verification_required") {
      void submitLoginCode("");
      return;
    }
    loginGeneration.current++;
    setLogin(null);
    setLoginForm(null);
    setLoginFormError("");
  }
  async function submitLoginCode(code: string) {
    if (!login?.session_id || submittingCode) return;
    const {provider, session_id: session} = login;
    const generation = ++loginGeneration.current;
    setSubmittingCode(true);
    setLogin(old => old && {...old, error:null});
    try {
      const result = await api.providerLoginChallenge(provider, session, code);
      if (generation !== loginGeneration.current) return;
      if (providerLoginSucceeded(result.status)) notify("音源账号登录成功");
      if (result.status === "cancelled") {
        setLogin(null);
        setLoginForm(null);
      }
      else setLogin(old => mergeProviderLoginPoll(old, provider, session, result));
    } catch (error) {
      if (generation === loginGeneration.current)
        setLogin(old => old && {...old, error:errorMessage(error)});
    } finally {
      setSubmittingCode(false);
    }
  }
  const sections = scope === "core" ? (user.role === "admin" ? [
    ["sources","音源与插件"],["library","曲库与资料"],["cache","音频存储"],["account","连接与访问"],["backup","系统与恢复"],
  ] : [["sources","可用音源"],["account","账号与安全"]]) : [
    ["appearance","外观与行为"],...(isNative?[["cache","本机缓存"]]:[]),["connection",isNative?"核心连接与输出":"核心连接"],
  ];
  return (
    <div className="settings-view studio-settings"><aside className="studio-settings-index">
      <div className="settings-scope" aria-label="设置范围">
        {([['core','核心设置'],['client','客户端设置']] as const).map(([id,label])=><button key={id} aria-pressed={scope===id} onClick={()=>{if(scope!==id){setScope(id);setTab(id==='core'?'sources':'appearance');}}}>{label}<small>{id==='core'?'曲库、音源与共享资源':'外观、连接与本机行为'}</small></button>)}
      </div>
      <p className="scope-description">{scope==='core'?`当前核心 · ${api.baseUrl} · 影响连接此核心的设备`:`当前客户端 · ${deviceAlias||'此设备'} · 仅影响本机`}</p>
      <div className="settings-tabs" role="navigation" aria-label={scope==='core'?'核心设置分类':'客户端设置分类'}>
        {mobileLayout?<label className="studio-category-select">设置分类<select aria-label="设置分类" value={tab} onChange={e=>setTab(e.target.value)}>{sections.map(([id,label])=><option key={id} value={id}>{label}</option>)}</select></label>:sections.map(([id, label]) => (
          <button
            className={tab === id ? "selected" : ""}
            aria-current={tab === id ? "page" : undefined}
            onClick={() => setTab(id)}
            key={id}
          >
            {label}
          </button>
        ))}
      </div>
      </aside><div className="studio-settings-page" key={scope+":"+tab}>
      {scope==='client'&&tab==='appearance'&&<section className="settings-section client-identity"><label>客户端名称<input value={deviceAlias} maxLength={80} onChange={event=>setDeviceAlias(event.target.value)}/></label><button onClick={()=>{const value=deviceAlias.trim();if(!value){notify('请输入客户端名称');return;}localStorage.setItem('rmusic.device-name',value);window.dispatchEvent(new Event('rmusic-device-name'));notify('客户端名称已保存');}}>保存名称</button></section>}
      {scope==="core"&&tab==="backup"&&user.role==="admin"&&<>
        <nav className="group-actions" aria-label="系统与恢复">
          <button type="button" aria-pressed={!logs} onClick={()=>setLogs(false)}>恢复与健康</button>
          <button type="button" aria-pressed={logs} onClick={()=>setLogs(true)}>任务与日志</button>
        </nav>
        {logs ? <BackgroundTasks api={api} onError={onError}/> : <BackupSettings api={api} admin onError={onError}/>}
      </>}
      {scope==="core"&&tab==="sources"&&user.role==="admin"&&<>
        <details className="settings-section" onToggle={event=>setAdvancedProviders(event.currentTarget.open)}><summary>插件扩展与高级请求设置</summary>
          {advancedProviders&&<><CoreExtensions key={api.baseUrl} api={api}/><PluginWorkbench api={api} plugins={plugins}/>
          <CoreResourceSettings api={api} onError={onError} notify={notify}/></>}
        </details>
      </>}
      {scope==="core"&&tab==="account"&&user.role==="admin"&&<>
        <LoginArtwork api={api}/>
        <RemoteAccessSettings api={api} user={user} notify={notify} onError={onError}/>
      </>}
      {pluginConfig&&<PluginConfiguration key={pluginConfig} api={api} id={pluginConfig} close={()=>setPluginConfig(null)}/>}
      {scope==="core"&&(tab === "sources" || tab === "library") && (
        <>
          {tab==="library"&&user.role === "admin" && <section className="settings-section">
            <div className="section-heading">
              <div>
                <h2>本地音乐目录</h2>
                <p>目录路径相对于核心；Docker 内请使用已挂载的路径。</p>
              </div>
              <button
                disabled={working === "scan" || !roots.length}
                onClick={() =>
                  act("scan", async () => {
                    await api.post("/library/scan");
                    notify("已启动增量扫描");
                    refreshLibrary();
                  })
                }
              >
                <RefreshCw
                  size={16}
                  className={working === "scan" ? "spin" : ""}
                />
                扫描曲库
              </button>
            </div>
            <form
              className="inline-form"
              onSubmit={(e) => {
                e.preventDefault();
                act("root", async () => {
                  await api.post("/library/roots", { path });
                  setPath("");
                  await loadRoots();
                });
              }}
            >
              <FolderPlus size={20} />
              <DirectoryPicker api={api} value={path} onChange={setPath} label="选择音乐目录"/>
              <button className="primary" disabled={working === "root"||!path}>
                添加目录
              </button>
            </form>
            <div className="settings-list">
              {roots.map((root) => (
                <div key={root.id}>
                  <span>{root.path}</span>
                  <IconButton
                    label={`移除目录 ${root.path}`}
                    onClick={() =>
                      act(root.id, async () => {
                        await api.delete(`/library/roots/${root.id}`);
                        await loadRoots();
                      })
                    }
                  >
                    <Trash2 size={17} />
                  </IconButton>
                </div>
              ))}
            </div>
          </section>}
          {tab==="library"&&user.role==="admin"&&<>
            {openLibraryFiles&&<section className="settings-section"><button onClick={openLibraryFiles}>打开曲库文件与回收站</button></section>}
            <CoreLyricSettings key={api.baseUrl} api={api} plugins={plugins} onError={onError} notify={notify}/>
            <details className="settings-section"><summary>自动补齐与资料来源</summary>
              <CatalogScrapeSettings api={api}/><MetadataPriority api={api} artist/><MetadataPriority api={api}/>
              <MergeSuggestionsPanel api={api} onError={onError}/>
            </details>
            <LibraryCurate api={api}/>
            <ArtworkMaintenance api={api}/>
          </>}
          {tab==="sources"&&          <section className="settings-section">
            <div className="section-heading">
              <h2>音源插件</h2>
              {user.role === "admin" && (
                <PluginImport api={api} notify={notify} onError={onError} />
              )}
            </div>
            {plugins.map((plugin) => (
              <div className="plugin-row" key={plugin.id}>
                <div className="plugin-logo">
                  {Array.from(plugin.name.trim() || plugin.id)[0]?.toLocaleUpperCase()}
                </div>
                <div className="plugin-info">
                  <strong>{plugin.name}</strong>
                  <span>
                    {plugin.enabled?'已启用':'已停用'} · v{plugin.version}
                    {plugin.error ? ` · ${plugin.error}` : ""}
                  </span>
                  <details className="plugin-capabilities"><summary>插件信息</summary><small>{plugin.status} · {plugin.capabilities.join(" · ")}</small></details>
                  {user.role==="admin"&&<ProviderAccount api={api} plugin={plugin} notify={notify}/>}
                  {user.role==="admin"&&<ProviderQuality api={api} provider={plugin} onError={onError}/>}
                  {user.role==="admin"&&!!plugin.playback_policies?.length&&<ProviderPlaybackPolicy api={api} provider={plugin} onError={onError}/>}
                  {(plugin.login_types?.length||0)>1 && (
                    <small>请选择对应音源账号的登录方式。</small>
                  )}
                </div>
                {user.role === "admin" && <div className="plugin-actions">
                  {plugin.configuration_v1&&<button onClick={()=>setPluginConfig(plugin.id)}>插件配置</button>}
                  <button
                    onClick={() =>
                      act(`rollback-${plugin.id}`, () =>
                        api
                          .post(`/plugins/${plugin.id}/rollback`)
                          .then(() => notify("插件已回滚到上一版本")),
                      )
                    }
                  >
                    回滚
                  </button>
                  <button
                    onClick={() =>
                      act(`enable-${plugin.id}`, () =>
                        api
                          .patch(`/plugins/${plugin.id}`, {
                            enabled: !plugin.enabled,
                          })
                          .then(() => notify("插件状态已更新")),
                      )
                    }
                  >
                    {plugin.enabled ? "停用" : "启用"}
                  </button>
                  {plugin.enabled && (plugin.authentication?.length
                    ? plugin.authentication.map((option) => <button key={option.id} disabled={startingLogin}
                        onClick={() => {
                          if (option.fields?.length) {
                            setLoginFormError("");
                            setLoginForm({provider:plugin.id, option});
                          } else void startLogin(plugin.id, option.id);
                        }}>{option.label}</button>)
                    : plugin.capabilities.some((c) => ["login", "qr_login", "auth"].includes(c))
                      && (plugin.login_types?.length ? plugin.login_types : [undefined]).map((type, index) => <button
                        key={type || "default"} className={index === 0 ? "primary" : undefined}
                        disabled={startingLogin} onClick={() => startLogin(plugin.id, type)}>
                        {type ? (plugin.login_labels?.[type] || type) : "扫码登录"}</button>))}
                  {plugin.enabled &&
                    plugin.capabilities.some((c) =>
                      ["sync", "library", "playlists"].includes(c),
                    ) && (
                      <button
                        onClick={() =>
                          act(`sync-${plugin.id}`, () =>
                            api
                              .post(`/providers/${plugin.id}/sync`)
                              .then(() => notify("音源同步已开始")),
                          )
                        }
                      >
                        同步曲库
                      </button>
                    )}
                </div>}
              </div>
            ))}
          </section>}
        </>
      )}
      {tab === "appearance" && (
        <>
          <SkinStudio preferences={preferences} save={savePreferences} notify={notify}/>
          <section className="settings-section">
            <label className="setting-row">
              <span>
                <strong>显示模式</strong>
                <small>跟随系统会自动响应深色模式切换</small>
              </span>
              <select
                aria-label="显示模式"
                value={preferences.mode}
                onChange={(e) =>
                  savePreferences({
                    mode: e.target.value as Preferences["mode"],
                  })
                }
              >
                <option value="system">跟随系统</option>
                <option value="dark">深色</option>
                <option value="light">浅色</option>
              </select>
            </label>
            <label className="setting-row">
              <span><strong>{mobileLayout?"背景动态":"封面旋转"}</strong><small>{mobileLayout?"封面氛围随播放缓慢流动，暂停时停留":"播放时缓慢旋转，暂停时保留角度"}</small></span>
              <input className="toggle" type="checkbox" checked={preferences.player_rotate!==false} onChange={e=>savePreferences({player_rotate:e.target.checked})}/>
            </label>
            <label className="setting-row">
              <span><strong>播放页封面氛围</strong><small>关闭后保留主题纯色背景</small></span>
              <input className="toggle" type="checkbox" checked={preferences.player_atmosphere!==false} onChange={e=>savePreferences({player_atmosphere:e.target.checked})}/>
            </label>
            {isNative&&/Android/i.test(navigator.userAgent)&&<>
              <label className="setting-row">
                <span><strong>底部播放栏标题</strong><small>优先显示当前歌词，缺译文时显示原文</small></span>
                <select aria-label="底部播放栏标题" value={preferences.mini_player_title||"translation"}
                  onChange={e=>savePreferences({mini_player_title:e.target.value as Preferences["mini_player_title"]})}>
                  <option value="translation">译文优先</option><option value="original">歌词原文</option><option value="song">歌名</option>
                </select>
              </label>
              {preferences.mini_player_title!=="song"&&<label className="setting-row">
                <span><strong>底部歌词逐字跟随</strong><small>有逐字时间轴时高亮，长句随播放位置滚动</small></span>
                <input className="toggle" type="checkbox" checked={preferences.mini_player_word_follow!==false}
                  onChange={e=>savePreferences({mini_player_word_follow:e.target.checked})}/>
              </label>}
            </>}
            <label className="setting-row">
              <span>
                <strong>低性能模式</strong>
                <small>{mobileLayout?"关闭背景动态和模糊，降低歌词刷新率":"关闭封面旋转和背景模糊，降低可视化刷新率"}</small>
              </span>
              <input
                className="toggle"
                type="checkbox"
                checked={preferences.low_performance}
                onChange={(e) =>
                  savePreferences({ low_performance: e.target.checked })
                }
              />
            </label>
            <p className="fine-print">动画会自动遵循系统“减少动态效果”设置。</p>
          </section>
        </>
      )}
      {tab === "cache" && (
        <>
          {scope==="client"&&isNative && (
            <NativeCacheSettings api={api} notify={notify} onError={onError} />
          )}
          {scope==="core"&&user.role === "admin" && <section className="settings-section">
            <h2>服务端音频缓存</h2>
            {cache?.tiers&&<dl className="detail-facts resource-fields">
              {([["memory","内存 · 完整下载"],["ssd","SSD · 活动缓存"],["archive","机械盘 · 长期入库"]] as const).map(([key,label])=>{
                const tier=cache.tiers![key];
                return <div key={key}>
                  <dt>{label}</dt>
                  <dd>{formatBytes(tier.used_bytes)} / {tier.limit_bytes==null?"未配置":formatBytes(tier.limit_bytes)}</dd>
                  {tier.free_bytes!=null&&<dd className="muted">{key==="memory"?"内存盘可用":"磁盘可用"} {formatBytes(tier.free_bytes)}</dd>}
                  {tier.available===false&&<dd className="muted">{key==="memory"?"内存文件系统不可用，使用活动缓存":tier.limit_bytes==null?"与活动缓存共用预算":"入库目录未挂载，暂缓写入"}</dd>}
                  {tier.limit_bytes!=null&&tier.available!==false&&<dd className="muted">预留 {formatBytes(tier.reserved_bytes??0)} · 受保护 {formatBytes(tier.protected_bytes??0)} · 可回收 {formatBytes(tier.reclaimable_bytes??0)}</dd>}
                </div>;
              })}
            </dl>}
            <form onSubmit={e=>{
              e.preventDefault();
              if(working||!cache)return;
              void act("cache",async()=>{
                await api.patch("/cache",{
                  limit_bytes:Math.round(cacheLimit*1024**3),
                  eviction:cacheEviction,
                  ...(cache.tiers?{memory_limit_bytes:Math.round(memoryLimit*1024**2)}:{}),
                  ...(archiveLimit.trim()?{archive_limit_bytes:Math.round(Number(archiveLimit)*1024**3)}:{}),
                  ...(portableDirectory.trim()&&portableDirectory.trim()!==cache.portable_directory?{portable_directory:portableDirectory.trim()}:{}),
                  ...(cacheDirectory.trim()&&cacheDirectory.trim()!==cache.directory?{directory:cacheDirectory.trim()}:{}),
                });
                await loadCache(true);
                notify("服务端缓存设置已保存");
              });
            }}>
              <div className="resource-fields">
                <label>SSD 活动缓存上限 (GiB)<input type="number" min={1/1024**3} step="any" max={1048576} required value={cacheLimit} onChange={e=>setCacheLimit(Number(e.target.value))}/></label>
                {cache?.tiers&&<>
                  <label>完整音频内存上限 (MiB)<input type="number" min={0} max={16384} step="any" required value={memoryLimit} onChange={e=>setMemoryLimit(Number(e.target.value))}/></label>
                  <label>机械盘入库容量 (GiB)<input type="number" min={1/1024**3} max={1048576} step="any" value={archiveLimit} placeholder="按可用空间填写" onChange={e=>setArchiveLimit(e.target.value)}/></label>
                </>}
              </div>
              <div className="resource-fields">
                <label>持久缓存回收
                  <select value={cacheEviction} onChange={e=>setCacheEviction(e.target.value as CacheEvictionMode)}>
                    <option value="least_played">自动清理低频歌曲</option>
                    <option value="age_then_least_played">单盘模式下优先清理 90 天未听</option>
                    <option value="manual_only">仅手动清理</option>
                  </select>
                </label>
                <label className="field cache-directory-field"><span>SSD 活动缓存目录</span>
                  <DirectoryPicker api={api} value={cacheDirectory} disabled={!cache?.directory} onChange={setCacheDirectory} label="选择核心缓存目录"/>
                </label>
                <label className="field cache-directory-field"><span>机械盘长期入库目录</span>
                  <DirectoryPicker api={api} value={portableDirectory} disabled={!cache} onChange={setPortableDirectory} label="选择长期入库目录"/>
                </label>
              </div>
              <p className="fine-print">预算不能低于所在层的已用空间。完整缓存可在下方手动长期入库，也可按音源的长期保留策略自动入库。已入库的置顶、收藏和歌单歌曲受自动回收保护。</p>
              <button className="primary" type="submit" disabled={!cache||!!working}>{working==="cache"?"正在保存…":"保存缓存设置"}</button>
            </form>
            {cache?.capacity_blocked&&<p className="notice">当前无可淘汰项或空间已满，新增自动缓存暂停；受保护歌曲保留。</p>}
            {!!cache?.retired_bytes&&<p className="fine-print">待释放文件仍计入占用：{formatBytes(cache.retired_bytes)}。</p>}
            <CacheRepair api={api} onError={onError}/>
            <div className="cache-prune-box">
              <strong>临时缓存维护</strong>
              <div className="file-actions">
                <button disabled={!!working} onClick={()=>void act("cache-reclaim",async()=>{await api.maintainCache("reclaim");await loadCache(false);notify("已检查并回收中断任务残留");})}>回收中断任务残留</button>
                <button disabled={!!working} onClick={()=>void act("cache-check",async()=>{const result=await api.maintainCache("check");await loadCache(false);notify(`已检查 ${result.checked??0} 项，标记异常 ${result.missing??0} 项，目录不可用 ${result.unavailable??0} 项`);})}>检查入库文件</button>
              </div>
            </div>
            <div className="group-actions" aria-label="音频文件范围">
              <button type="button" aria-pressed={cacheScope==="temporary"} disabled={!!working} onClick={()=>{setCacheScope("temporary");setCacheOffset(0);setPrunePreview(null);}}>RAM／SSD 临时缓存</button>
              <button type="button" aria-pressed={cacheScope==="archive"} disabled={!!working} onClick={()=>{setCacheScope("archive");setCacheOffset(0);setPrunePreview(null);}}>HDD 长期入库</button>
            </div>
            <div className="cache-prune-box">
              <div className="cache-prune-head">
                <strong>{cacheScope==="archive"?"清理长期未听的入库歌曲":"清理长期未听的临时缓存"}</strong>
                <small className="muted">自动豁免已置顶、手动下载、我喜欢、歌单及播放队列歌曲</small>
              </div>
              <div className="cache-prune-pills">
                {PRUNE_PRESETS.map(preset=><button key={preset.days} type="button" className={pruneDays===preset.days?"selected":""} disabled={!!working} onClick={()=>{setPrunePreview(null);setPruneDays(preset.days);void act("prune-preview",async()=>{const result=await api.pruneCache(preset.days,true,cacheScope);if(result.dry_run)setPrunePreview(result);});}}>{preset.label}</button>)}
              </div>
              <div className="cache-prune-actions">
                <button type="button" disabled={working==="prune-preview"||working==="prune"} onClick={()=>void act("prune-preview",async()=>{const result=await api.pruneCache(pruneDays,true,cacheScope);if(result.dry_run)setPrunePreview(result);})}>统计可清理曲目</button>
                <button type="button" className="danger-outline" disabled={!!working||!prunePreview?.eligible_count} onClick={()=>void act("prune",async()=>{const res=await api.pruneCache(pruneDays,false,cacheScope);if(!res.dry_run){setPrunePreview(null);await loadCache();notify(`已清理 ${res.deleted_count} 首长期未听缓存，释放 ${formatBytes(res.freed_bytes)}（豁免 ${res.protected_count} 首）`);}})}>一键删除超过 {pruneDays>=730?"24 个月以上":`${Math.round(pruneDays/30)} 个月`} 未听缓存</button>
              </div>
              {prunePreview&&<p className="muted cache-prune-preview">预览：可删除 <strong>{prunePreview.eligible_count}</strong> 首（释放 {formatBytes(prunePreview.reclaimable_bytes)}），另有 {prunePreview.protected_count} 首受保护歌曲已自动豁免。</p>}
            </div>
            <div className="pagination-controls" aria-label="核心缓存分页">
              <button disabled={cacheOffset===0} onClick={()=>setCacheOffset(Math.max(0,cacheOffset-50))}>上一页</button>
              <span>第 {Math.floor(cacheOffset/50)+1} / {Math.max(1,Math.ceil((cache?.total??0)/50))} 页 · {cache?.total??0} 首</span>
              <button disabled={cacheOffset+50>=(cache?.total??0)} onClick={()=>setCacheOffset(cacheOffset+50)}>下一页</button>
            </div>
            <div className="cache-list">
              {cache?.entries.map((entry) => {
                const reasons=(entry.protected_reasons??[]).map(r=>PROTECTION_LABELS[r]||r);
                const lastPlayed=entry.last_played_at?new Date(entry.last_played_at*1000).toLocaleDateString():"暂无播完记录";
                const split=cache.tiers?.archive.limit_bytes!=null;
                return <div key={entry.id}>
                  <span>{entry.title || entry.track_id}</span>
                  <small title={entry.exports?.path??undefined}>
                    {entry.complete ? "完整" : "部分"} · {entry.format} ·{" "}
                    {formatBytes(entry.size)}
                    {entry.play_count != null ? ` · 播放 ${entry.play_count} 次` : ""}
                    {entry.last_played_at!==undefined ? ` · 最近听 ${lastPlayed}` : ""}
                    {reasons.length ? ` · 豁免：${reasons.join(" / ")}` : (entry.playlist_protected?" · 歌单保留":"")}
                    {split?(entry.canonical?" · 已长期入库":" · 活动缓存"):entry.canonical?" · 已整理":""}
                    {entry.exports
                      ? ` · ${{pending:split?"等待入库":"等待整理",writing:split?"正在入库":"正在整理",ready:"可导出",failed:split?"入库失败":"整理失败"}[entry.exports.status]||entry.exports.status}${entry.exports.error ? `：${entry.exports.error}` : ""}`
                      : ""}
                  </small>
                  <IconButton
                    label={entry.pinned?"取消置顶保护":"固定置顶（豁免自动淘汰）"}
                    className={`icon-button ${entry.pinned?"selected":""}`}
                    disabled={working===`pin-${entry.id}`}
                    onClick={()=>void act(`pin-${entry.id}`,async()=>{await api.pinCacheEntry(entry.id,!entry.pinned);await loadCache(false);notify(entry.pinned?"已取消置顶":"已固定置顶，不会自动淘汰");})}
                  >
                    {entry.pinned?<PinOff size={15}/>:<Pin size={15}/>}
                  </IconButton>
                  {entry.exports?.status!=="ready"&&<button
                    disabled={
                      !entry.complete ||
                      ["pending", "writing"].includes(
                        entry.exports?.status || "",
                      )
                    }
                    onClick={() =>
                      act(`export-${entry.id}`, async () => {
                        await api.post(`/cache/${entry.id}/export`);
                        await loadCache();
                        notify(split?"已加入长期入库队列":"已加入缓存资料整理队列");
                      })
                    }
                  >
                    {split?"长期入库":"完善缓存资料"}
                  </button>}
                  <button
                    disabled={
                      !["ready", "complete", "completed"].includes(
                        entry.exports?.status || "",
                      )
                    }
                    title="封面、歌词与元数据已写入或随文件保留"
                    onClick={() =>
                      saveApiFile(
                        api,
                        `/cache/${entry.id}/file`,
                        entry.title || entry.track_id,
                      )
                        .then(() => notify("音乐文件已导出"))
                        .catch(onError)
                    }
                  >
                    导出音乐文件
                  </button>
                  <IconButton
                    label="删除缓存"
                    disabled={entry.pinned}
                    onClick={() =>
                      api
                        .delete(`/cache/${entry.id}`)
                        .then(()=>loadCache())
                        .catch(onError)
                    }
                  >
                    <Trash2 size={16} />
                  </IconButton>
                </div>;
              })}
            </div>
          </section>}
        </>
      )}
      {tab === "account" && (
        <>
          <AccountSecurity api={api} user={user} onUserChange={onUserChange} notify={notify} onError={onError}/>
          {user.role==="admin"&&<ExternalAccounts key={user.id} api={api} plugins={plugins} notify={notify} onError={onError}/>}
          <AccountManagement
            api={api}
            user={user}
            notify={notify}
            onError={onError}
          />
          {user.role === "admin" && <section className="settings-section">
            <h2>Home Assistant</h2>
            <p className="muted">将 ZIP 解压到 Home Assistant 配置根目录，保留 <code>custom_components/rmusic</code>，然后重启 Home Assistant。</p>
            <button type="button" disabled={working === "ha-download"} onClick={() => act("ha-download", async () => {
              await saveApiFile(api, "/integrations/home-assistant/download", "rmusic-home-assistant.zip");
            })}>下载 Home Assistant 集成</button>
            <p>在「设置 → 设备与服务」中添加 R-Music，填写 Home Assistant 能访问的 Core 地址和下方生成的凭证。</p>
            {!isNative && <p className="muted">当前地址 <code>{api.baseUrl || window.location.origin}</code> · 本机回环地址需替换为 Core 局域网地址。</p>}
            <button type="button" className="text-button" onClick={() => {
              setTokenName("Home Assistant");
              setTokenScopes(["read", "control"]);
            }}>填入 Home Assistant 推荐权限</button>
          </section>}
          {user.role === "admin" && <section className="settings-section">
            <h2>外部控制凭证</h2>
            <p className="muted">
              为 Home Assistant 或其他控制器创建独立凭证，随时撤销。
            </p>
            <form
              onSubmit={(e) => {
                e.preventDefault();
                act("token", async () => {
                  const result = await api.post<{ token: string }>(
                    "/auth/tokens",
                    { name: tokenName, scopes: tokenScopes },
                  );
                  setNewToken(result.token);
                  await loadTokens();
                });
              }}
            >
              <label>
                凭证名称
                <input
                  required
                  value={tokenName}
                  onChange={(e) => setTokenName(e.target.value)}
                />
              </label>
              <div className="scope-options">
                {[
                  ["read", "读取状态与曲库"],
                  ["control", "控制播放"],
                  ["library", "管理曲库"],
                  ["admin", "管理核心"],
                ].map(([id, label]) => (
                  <label key={id}>
                    <input
                      type="checkbox"
                      checked={tokenScopes.includes(id)}
                      onChange={(e) =>
                        setTokenScopes((old) =>
                          e.target.checked
                            ? [...old, id]
                            : old.filter((s) => s !== id),
                        )
                      }
                    />
                    {label}
                  </label>
                ))}
              </div>
              <button disabled={!tokenScopes.length || working === "token"}>
                <Plus size={16} />
                创建凭证
              </button>
            </form>
            <div className="settings-list">
              {tokens.map((item) => (
                <div key={item.id}>
                  <div>
                    <strong>{item.name}</strong>
                    <small>{item.scopes?.join(" · ")}</small>
                  </div>
                  <IconButton
                    label={`撤销 ${item.name}`}
                    onClick={() =>
                      api
                        .delete(`/auth/tokens/${item.id}`)
                        .then(loadTokens)
                        .catch(onError)
                    }
                  >
                    <Trash2 size={17} />
                  </IconButton>
                </div>
              ))}
            </div>
            <button
              className="text-button"
              onClick={() =>
                act("openapi", async () => {
                  const data = await api.get("/openapi.json");
                  const url = URL.createObjectURL(
                    new Blob([JSON.stringify(data, null, 2)], {
                      type: "application/json",
                    }),
                  );
                  const anchor = document.createElement("a");
                  anchor.href = url;
                  anchor.download = "r-music-openapi.json";
                  anchor.click();
                  setTimeout(() => URL.revokeObjectURL(url), 1000);
                })
              }
            >
              下载 OpenAPI 文档
            </button>
          </section>}
        </>
      )}
      {tab === "connection" && (
        <>
          {isNative&&(/Android/i.test(navigator.userAgent)?<NativeSettings api={api} onError={onError} notify={notify}/>:<section className="settings-section"><h2>本机音频输出</h2><p className="muted">在「播放设备」展开当前电脑，为每个 WASAPI／ASIO 输出分别设置。</p>{openZones&&<button onClick={openZones}>打开播放设备</button>}</section>)}
          <section className="settings-section">
            <h2>核心连接</h2>
            <ConnectionQuality api={api}/>
            {isNative && <CoreConnections api={api} profiles={profiles} onConnect={connect}/>}
          </section>
        </>
      )}
      {newToken && (
        <Modal title="API 凭证已创建" onClose={() => setNewToken("")}>
          <p>凭证只显示一次。将它填入 Home Assistant 的 R-Music 集成。</p>
          <code className="secret">{newToken}</code>
          <button
            onClick={() =>
              navigator.clipboard
                .writeText(newToken)
                .then(() => notify("API 凭证已复制"))
                .catch(onError)
            }
          >
            <KeyRound size={17} />
            复制凭证
          </button>
        </Modal>
      )}
      {(loginForm || login) && (
        <QuickSettings
          title={loginForm?.option.label ?? (login ? providerLoginCopy(login).title : "连接账号")}
          onClose={closeLogin}
          closeDisabled={startingLogin || submittingCode}
        >
          <div className="provider-login-flow">
            {loginForm && <form className="provider-login-credentials"
              inert={!!login} aria-hidden={login ? true : undefined}
              onSubmit={event => {
                event.preventDefault();
                if (login) return;
                const form = event.currentTarget;
                const credentials = Object.fromEntries(
                  Array.from(new FormData(form), ([key, value]) => [key, String(value)]),
                );
                for (const input of form.querySelectorAll<HTMLInputElement>('input[type="password"]'))
                  input.value = "";
                void startLogin(loginForm.provider, loginForm.option.id, credentials);
              }}>
              {loginForm.option.fields?.map(field => <label key={field.id}>
                {field.label}
                <input name={field.id} type={field.kind === "secret" ? "password" : field.kind === "url" ? "url" : "text"}
                  required={field.required !== false} autoComplete={field.kind === "secret" ? "off" : undefined} />
              </label>)}
              {loginFormError && <p className="provider-login-error" role="alert">{loginFormError}</p>}
              <button className="primary" type="submit">连接账号</button>
            </form>}
            {startingLogin ? <div className="provider-login-stage provider-login-wait" role="status">
              <LoaderCircle size={36} className="spin" aria-hidden="true" />
              <strong>正在连接账号…</strong>
            </div> : login?.status === "verification_required" ? <form className="provider-login-stage provider-login-verification" onSubmit={event => {
              event.preventDefault();
              const code = new FormData(event.currentTarget).get("code");
              if (typeof code !== "string" || !/^[0-9]{6}$/.test(code)) return;
              event.currentTarget.reset();
              void submitLoginCode(code);
            }}>
              <label>{providerLoginStatusLabel(login)}
                <input name="code" inputMode="numeric" autoComplete="one-time-code" pattern="[0-9]{6}" maxLength={6} required disabled={submittingCode} autoFocus />
              </label>
              {login.error && <p className="provider-login-error" role="alert">{login.error}</p>}
              <button className="primary" type="submit" disabled={submittingCode}>
                {submittingCode && <LoaderCircle size={16} className="spin" aria-hidden="true" />}
                {submittingCode ? "正在验证…" : "验证并连接"}
              </button>
            </form> : login && <div className="provider-login-stage qr-login">
              {login.qr_data_url ? <img src={login.qr_data_url} alt={providerLoginCopy(login).qrLabel} />
                : providerLoginSucceeded(login.status) ? <Check size={48} aria-hidden="true" />
                : providerLoginFinished(login.status) ? <RefreshCw size={42} aria-hidden="true" />
                : <LoaderCircle className="spin" aria-hidden="true" />}
              <strong role="status">{loginForm && providerLoginFinished(login.status) && !providerLoginSucceeded(login.status)
                ? login.error || "登录未完成，请重新登录"
                : providerLoginStatusLabel(login)}</strong>
              {login.authorization_url && !providerLoginFinished(login.status) &&
                <a href={login.authorization_url} target="_blank" rel="noopener noreferrer">打开授权页面</a>}
              {loginForm && providerLoginFinished(login.status) && !providerLoginSucceeded(login.status)
                ? <button onClick={() => setLogin(null)}>重新登录</button>
                : !login.verificationCode && login.error && <span role="alert">{login.error}</span>}
            </div>}
          </div>
        </QuickSettings>
      )}
    </div>
    </div>
  );
}
