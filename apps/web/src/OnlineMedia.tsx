import {TrackBatchBar,TrackPick,useTrackBatch} from "./TrackBatch";
import {useEffect,useRef,useState} from "react";
import {SlidingTabs} from "./studio/SlidingTabs";
import {formatTime} from "./lyrics";
import {ArrowLeft,AudioLines,Play,RefreshCw,Search} from "lucide-react";
import type {PlatformRecommendations,ProviderManifest,ProviderPlaylist,RMusicClient,Track} from "@r-music/sdk";
import {Cover,Empty,IconButton} from "./components";
import {CatalogLink,hasAlbum} from "./CatalogLinks";
import {CacheTrackButton,TrackStorageBadge,useCacheTracks,useLibraryAvailability} from "./LibraryAvailability";
import {playlistPage,rememberPlaylistPage} from "./playlistPageCache";
import {collectPlaylistTracks,readQueue} from "./playlistPaging";
import "./LibraryWorkspace.css";

type Props={
  api:RMusicClient;plugins:ProviderManifest[];canPlay:boolean;external:boolean;revision:number;query:string;
  zoneID?:string;play:(track:Track,list:Track[],start?:number)=>Promise<void>;
  enqueueBatch?:(tracks:Track[])=>Promise<void>;
  showDetails:(track:Track)=>void;
  onError:(error:unknown)=>void;openSettings:()=>void;
};
type Tab="recommendations"|"daily"|"playlists"|"browse"|"search";
const captions:Record<Tab,string>={recommendations:"平台推荐",daily:"每日歌单",playlists:"平台歌单",browse:"在线浏览",search:"在线搜索"};
type View={tracks?:Track[];lists?:ProviderPlaylist[];feed?:PlatformRecommendations;next?:number|null;total?:number};

export function OnlineMedia(props:Props) {
  const providers=props.plugins.filter(p=>p.enabled&&p.kind!=="extension"&&p.authenticated!==false&&p.capabilities.some(cap=>["search","recommendations","resolve","playlists","browse_tracks_v1"].includes(cap)));
  const [selected,setSelected]=useState("");
  const provider=providers.find(item=>item.id===selected)??providers[0];
  if(!provider)return <Empty headline="暂无已登录的流媒体平台" description="请在设置与插件中启用并登录流媒体平台账号，已登录平台会展示在这里。" action={<button onClick={props.openSettings}>前往登录与设置</button>}/>;
  return <div className="online-media">
    <ProviderPage key={JSON.stringify([provider.id,provider.version,provider.account_context])} provider={provider} providers={providers} onSelectProvider={setSelected} {...props}/>
  </div>;
}

function ProviderPage({provider,providers,onSelectProvider,api,zoneID,canPlay,external,revision,query,play,enqueueBatch,showDetails,onError}:Props&{provider:ProviderManifest;providers:ProviderManifest[];onSelectProvider:(id:string)=>void}) {
  const caps=provider.capabilities;
  const tabs:Tab[]=[
    ...(caps.includes(external?"public_recommendations_v1":"recommendations")?["recommendations" as const]:[]),
    ...(!external&&caps.includes("recommendations")&&caps.includes("daily_recommendations_v1")?["daily" as const]:[]),
    ...(!external&&caps.includes("playlists")&&caps.includes("playlist_tracks")?["playlists" as const]:[]),
    "browse",...(caps.includes("search")?["search" as const]:[]),
  ];
  const [tab,setTab]=useState<Tab>(query&&tabs.includes("search")?"search":tabs[0]);
  const [input,setInput]=useState(query),[term,setTerm]=useState(query);
  const [collection,setCollection]=useState<"created"|"collected">("created");
  const [playlist,setPlaylist]=useState<ProviderPlaylist>();
  const [page,setPage]=useState(1),[reload,setReload]=useState(0),[updated,setUpdated]=useState(0);
  const [loading,setLoading]=useState(false),[error,setError]=useState(""),[saved,setSaved]=useState(""),[saving,setSaving]=useState(false);
  const key=JSON.stringify(["online",provider.id,provider.version,provider.account_context,external,tab,tab==="search"?term:"",tab==="playlists"&&!playlist?collection:"",playlist?.id,page]);
  const lastLoad=useRef(0);
  const snapshotCapable=caps.includes("recommendation_snapshot_v1")&&!external;
  const cached=playlistPage<View>(api,key)?.value;
  const tracks=cached?.tracks??[],lists=cached?.lists??[],feed=cached?.feed,next=cached?.next;
  const pendingCounts=tab==="playlists"&&!playlist&&lists.some(item=>item.track_count_known===false);

  useEffect(()=>{
    if(!query||!caps.includes("search"))return;
    setInput(query);setTerm(query);setTab("search");setPage(1);setPlaylist(undefined);
  },[query,provider.id]);

  useEffect(()=>{
    setError("");
    if(!playlist&&tab==="search"&&!term){setLoading(false);return;}
    const forced=lastLoad.current!==reload;
    lastLoad.current=reload;
    if(!forced&&playlistPage<View>(api,key)?.fresh){setLoading(false);return;}
    const token=api.token;
    const controller=new AbortController(),{signal}=controller;
    setLoading(true);
    function apply(value:View){
      if(signal.aborted||api.token!==token)return;
      rememberPlaylistPage(api,key,value);
      setUpdated(n=>n+1);
    }
    async function load():Promise<View>{
      if(playlist){
        const result=await api.providerPlaylistTracks(provider.id,playlist.id,page,signal);
        return {tracks:result.items,next:result.next_page,total:result.total};
      }else if(tab==="recommendations"){
        if(snapshotCapable){
          const present=(result:PlatformRecommendations):View=>({
            feed:{source:result.source,page:result.page,next_page:result.next_page,sections:result.sections},
            next:result.next_page,
          });
          if(!forced){
            const snapshot=await api.providerRecommendations(provider.id,page,signal,{cached:true});
            if(!snapshot.cached||snapshot.refresh_due===false||signal.aborted)return present(snapshot);
            apply(present(snapshot));
          }
          const result=await api.providerRecommendations(provider.id,page,signal,{refresh:true});
          if(result.notice&&!signal.aborted)setError(result.notice);
          return present(result);
        }
        const result=await api.providerRecommendations(provider.id,page,signal);
        return {feed:result,next:result.next_page};
      }else if(tab==="daily"){
        const result=await api.providerRecommendations(provider.id,1,signal);
        const sections=result.sections.filter(section=>section.items.length>0);
        const daily=sections.find(section=>section.id===provider.daily_track_section)??sections[0];
        return {tracks:daily?.items??[]};
      }else if(tab==="playlists"){
        const result=await api.providerPlaylists(provider.id,collection,page,signal);
        return {lists:result.items,next:result.next_page};
      }else if(tab==="search"){
        const result=await api.providerSearch(provider.id,term,signal);
        return {tracks:result.items};
      }else if(caps.includes("browse_tracks_v1")&&!external){
        const result=await api.providerBrowse(provider.id,page,signal);
        return {tracks:result.items,next:result.next_page};
      }else{
        const result=await api.libraryTracks({source:provider.id,online:true,limit:30,offset:(page-1)*30},signal);
        return {tracks:result.items,next:page*30<result.total?page+1:null};
      }
    }
    void load().then(apply)
      .catch(cause=>{if(!signal.aborted)setError(cause instanceof Error?cause.message:"暂时无法读取此音源");})
      .finally(()=>{if(!signal.aborted)setLoading(false);});
    return()=>controller.abort();
  },[api,api.token,key,reload,snapshotCapable]);

  useEffect(()=>{
    if(!pendingCounts||loading||error)return;
    const timer=setTimeout(()=>setReload(n=>n+1),4000);
    return()=>clearTimeout(timer);
  },[key,pendingCounts,loading,error,updated]);

  const allTracks=feed?.sections.flatMap(section=>section.items)??tracks;
  const batch=useTrackBatch(allTracks,key);
  const storage=useLibraryAvailability(api,allTracks,revision);
  const cache=useCacheTracks(api,onError,revision);
  const canCache=!external&&caps.includes("original_cache");
  const candidates=allTracks.filter(track=>track.available&&storage[track.id]==="online"&&!cache.pending.includes(track.id));
  const queueRequest=useRef<AbortController|null>(null);
  const [progress,setProgress]=useState("");
  useEffect(()=>{setProgress("");return ()=>queueRequest.current?.abort();},[api,api.token,key,zoneID]);
  async function playList(append:boolean,choice?:{page:number;row:number;id:string}){
    if(!playlist||progress)return;
    const controller=new AbortController();
    queueRequest.current=controller;
    setProgress("读取歌单…");
    try{
      const {items,start}=await readQueue((page,signal)=>api.providerPlaylistTracks(provider.id,playlist.id,page,signal),
        controller.signal,playlist.id,(count,total)=>setProgress("已读取 "+count+(total?" / "+total:"")+" 首"),choice);
      controller.signal.throwIfAborted();
      if(append)await enqueueBatch?.(items);
      else await play(items[start],items,start);
    }catch(e){if(!controller.signal.aborted)onError(e);}
    finally{if(queueRequest.current===controller)setProgress("");}
  }
  function openList(item:ProviderPlaylist){setPlaylist(item);setPage(1);setSaved("");}
  async function savePlaylist(sync:boolean){
    if(!playlist||saving)return;
    setSaving(true);
    try{
      if(sync){
        await api.post("/playlists/bind",{provider:provider.id,playlist_id:playlist.id,account_context:playlist.account_context??provider.account_context});
        setSaved("已添加同步歌单");
      }else{
        const result=await collectPlaylistTracks((page,signal)=>api.providerPlaylistTracks(provider.id,playlist.id,page,signal),new AbortController().signal,()=>{});
        if(result.truncated)throw new Error("歌单曲目超过本地导入上限");
        await api.post("/playlists",{name:playlist.name.slice(0,100),track_ids:result.tracks.map(track=>track.id)});
        setSaved("已添加到本地歌单");
      }
      window.dispatchEvent(new CustomEvent("rmusic-playlists-changed",{detail:api}));
    }catch(cause){onError(cause);}finally{setSaving(false);}
  }
  function renderTracks(items:Track[]){return <ul className="online-track-list">
    {items.map((track,index)=><li key={track.id+"-"+index} className={batch.selecting?"track-batch-row":undefined}>
      <TrackPick batch={batch} track={track}/>
      <span className="online-index" aria-hidden="true">{String(index+1).padStart(2,"0")}</span>
      <div className="online-track-info">
        <Cover api={api} track={track}/>
        <div className="online-track-copy">
          <button className="online-track-play" disabled={!canPlay||!track.available} aria-label={`播放 ${track.title}`}
            onClick={()=>playlist?void playList(false,{page,row:index,id:track.id}):void play(track,items.filter(item=>item.available)).catch(onError)}><strong>{track.title}</strong><Play className="online-play-mark" size={16}/></button>
          <small><CatalogLink track={track}/>{hasAlbum(track)&&<> · <CatalogLink track={track} album/></>}</small>
        </div>
      </div>
      <span className="online-track-artist"><CatalogLink track={track}/></span><time>{formatTime(track.duration)}</time>
      <TrackStorageBadge track={track} storage={storage[track.id]}/>
      <div className="online-track-actions">
        {track.source===provider.id&&caps.includes("qualities")&&<IconButton label={`查看 ${track.title} 的音质`} onClick={()=>showDetails(track)}><AudioLines size={17}/></IconButton>}
        {canCache&&track.available&&storage[track.id]==="online"&&<CacheTrackButton title={track.title} busy={cache.busy}
          queued={cache.pending.includes(track.id)} onClick={()=>void cache.cache([track])}/>}
      </div>
    </li>)}
  </ul>;}
  function renderLists(items:ProviderPlaylist[]){return <div className="online-playlists">{items.map(item=><button key={item.id}
    className="dashboard-card" onClick={()=>openList(item)}><Cover api={api} track={{title:item.name,album:"",cover_url:item.cover_url}}/>
    <span><strong>{item.name}</strong>{item.track_count_known!==false&&<small>{item.track_count} 首</small>}</span></button>)}</div>;}

  return <>
    <div className="online-topbar">
      <SlidingTabs label="在线媒体栏目" items={tabs.map(id=>({id,label:captions[id]}))} selected={tab}
        select={id=>{if(id!==tab||playlist){setPlaylist(undefined);setTab(id);setPage(1);}}}/>
      <div className="online-topbar-end">
        <button className="online-refresh" disabled={loading||tab==="search"&&!term} onClick={()=>setReload(n=>n+1)}><RefreshCw size={15}/>刷新</button>
        {providers.length>1&&<div className="source-tabs online-providers" aria-label="流媒体平台">{providers.map(item=><button key={item.id}
          className={item.id===provider.id?"selected":""} aria-pressed={item.id===provider.id}
          onClick={()=>onSelectProvider(item.id)}>{item.name}</button>)}</div>}
        {tab==="playlists"&&!playlist&&<div className="source-tabs" aria-label="平台歌单分类">
          {(["created","collected"] as const).map(key=><button className={key===collection?"selected":""} key={key}
            onClick={()=>{setCollection(key);setPage(1);}}>{key==="created"?"我创建的":"我收藏的"}</button>)}
        </div>}
        {canCache&&candidates.length>1&&<button disabled={cache.busy} onClick={()=>void cache.cache(candidates)}>缓存本页在线曲目</button>}
      </div>
    </div>
    {tab==="search"&&!playlist&&<form className="online-search" onSubmit={event=>{event.preventDefault();setTerm(input.trim());setPage(1);setReload(n=>n+1);}}>
      <input aria-label="搜索此平台" value={input} onChange={event=>setInput(event.target.value)} placeholder={`在${provider.name}搜索`} required/>
      <button type="submit"><Search size={17}/>搜索</button>
    </form>}
    {playlist&&<div className="subpage-header">
      <div className="subpage-header-left">
        <button className="subpage-back-btn" onClick={()=>{setPlaylist(undefined);setPage(1);}}><ArrowLeft size={16}/><span>返回</span></button>
        <h2 className="subpage-title">{playlist.name}{playlist.track_count_known!==false&&` · ${playlist.track_count} 首`}</h2>
      </div>
      {canPlay&&!external&&<div className="subpage-header-actions">
        <button disabled={saving} onClick={()=>void savePlaylist(false)}>添加到本地</button>
        {playlist.account_context&&<button className="primary" disabled={saving} onClick={()=>void savePlaylist(true)}>{playlist.writable?"添加并双向同步":"添加并跟随云端"}</button>}
      </div>}
    </div>}
    {playlist&&canPlay&&<div className="source-tabs coast-playlist-actions">
      <button className="primary" disabled={!!progress} onClick={()=>void playList(false)}><Play size={15}/>播放全部</button>
      {enqueueBatch&&<button disabled={!!progress} onClick={()=>void playList(true)}>全部入队</button>}
      {progress&&<><span role="status">{progress}</span><button onClick={()=>queueRequest.current?.abort()}>取消</button></>}
    </div>}
    {playlist&&saved&&<p className="muted" role="status">{saved}</p>}
    {cache.notice&&<p className="muted" role="status">{cache.notice}</p>}
    {!cached&&!error&&(playlist||tab!=="search"||term)&&<div className="coast-loading" role="status">正在读取{provider.name}…<i/><i/><i/><i/></div>}
    {error&&<p className="dashboard-status" role="status">{error} <button onClick={()=>setReload(n=>n+1)}>重试</button></p>}
    <TrackBatchBar batch={batch} play={canPlay?tracks=>play(tracks[0],tracks):undefined} enqueue={enqueueBatch} cache={canCache?tracks=>cache.cache(tracks.filter(track=>storage[track.id]==="online")):undefined} onError={onError}/>
    {feed?.sections.map(section=><section key={section.id}><div className="section-heading"><h2>{section.title}</h2>{section.track_count!==undefined&&<small>{section.track_count} 首</small>}</div>
      {section.items.length>0&&renderTracks(section.items)}{caps.includes("playlist_tracks")&&section.playlists?.length?renderLists(section.playlists):null}</section>)}
    {tracks.length>0&&renderTracks(tracks)}
    {lists.length>0&&renderLists(lists)}
    {cached&&!loading&&!error&&(playlist||tab!=="search"||term)&&!tracks.length&&!lists.length&&!feed?.sections.length&&<p className="muted">暂无内容</p>}
    {(page>1||next)&&<div className="source-tabs"><button disabled={page===1||loading&&!cached} onClick={()=>setPage(page-1)}>上一页</button>
      <button disabled={!next||loading&&!cached} onClick={()=>next&&setPage(next)}>下一页</button></div>}
  </>;
}
