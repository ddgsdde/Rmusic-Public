import {CatalogLink} from "./CatalogLinks";
import {useEffect,useLayoutEffect,useRef,useState,type CSSProperties,type ReactNode} from "react";
import {ArrowDown,ArrowUp,Grip,Play,Settings2} from "lucide-react";
import type {HomeLayout,LibraryHomeData,LibraryHomeSection,ListeningHistory,ListeningStats,ProviderManifest,RMusicClient,Track} from "@r-music/sdk";
import {albumArtwork,type AlbumArtwork} from "./studio/albumFlight";
import {CacheTrackButton,TrackStorageBadge,useCacheTracks,useLibraryAvailability} from "./LibraryAvailability";
import {formatTime} from "./lyrics";
import {Cover,IconButton,quality} from "./components";
import {DailySpotlight} from "./DailySpotlight";
import {DailyShelf,ExplorationShelf,useDailyPlaylist,type Picks} from "./PersonalRecommendations";
import "./LibraryWorkspace.css";

const titles = {
  albums:"最新入库专辑",recent_tracks:"最近播放",summary:"聆听摘要",artists:"常听艺术家",
  recent_albums:"最近听过的专辑",daily:"每日歌单",tracks:"常听曲目",
  rediscover_albums:"久未重听",featured:"在线媒体精选",
};
type Module = keyof typeof titles;
const modules = Object.keys(titles) as Module[];
const defaults:HomeLayout = {order:modules,hidden:["featured","rediscover_albums","tracks","daily"],columns:{},layouts:{}};

export function normalizeHomeLayout(value?:Partial<HomeLayout>):HomeLayout {
  const known=(id:string):id is Module=>modules.includes(id as Module);
  return {
    order:[...new Set([...(Array.isArray(value?.order)?value.order.filter(known):[]),...modules])],
    hidden:Array.isArray(value?.hidden)?value.hidden.filter(known):defaults.hidden,
    columns:Object.fromEntries(Object.entries(value?.columns??{}).filter(([id,cols])=>known(id)&&[2,3,4,5,6].includes(cols))),
    layouts:Object.fromEntries(Object.entries(value?.layouts??{}).filter(([id,layout])=>known(id)&&(layout==="grid"||layout==="list"))),
  };
}

type Props = {
  api:RMusicClient;revision:number;playbackId?:string|null;canPlay:boolean;
  currentTrack?:Track|null;playing?:boolean;openStage?:()=>void;plugins?:ProviderManifest[];openOnline?:()=>void;openLibrary?:()=>void;
  play:(track:Track,list:Track[])=>Promise<void>;
  browse:(kind:"album"|"artist",id:string,title?:string,owned?:boolean,art?:AlbumArtwork)=>void;
  openDaily:(picks:Picks)=>void;
  onError:(error:unknown)=>void;
};

export function HomeDashboard({api,revision,playbackId,canPlay,currentTrack,playing,openStage,plugins=[],openOnline,openLibrary,play,browse,openDaily,onError}:Props) {
  const daily = useDailyPlaylist(api);
  const [layout,setLayout]=useState<HomeLayout|null>(null);
  const [editing,setEditing]=useState(false),[saving,setSaving]=useState(false);
  const [data,setData]=useState<LibraryHomeData>({});
  const [history,setHistory]=useState<ListeningHistory>(),[stats,setStats]=useState<ListeningStats>();
  const [recentAlbums,setRecentAlbums]=useState<LibraryHomeData["recent_albums"]>();
  const [featured,setFeatured]=useState<Track[]>([]);
  const featuredProvider=plugins.find(provider=>provider.enabled&&provider.kind!=="extension"&&provider.capabilities.includes("recommendations"));
  const onlineStorage=useLibraryAvailability(api,featured.slice(0,1),revision),cache=useCacheTracks(api,onError,revision);
  const [unavailable,setUnavailable]=useState<string[]>([]);
  const dragged=useRef<Module|undefined>(undefined);
  const flow=useRef<HTMLDivElement>(null);
  const before=useRef<Map<string,DOMRect>|undefined>(undefined);
  const [reload,setReload]=useState(0);
  const report=useRef(onError);
  report.current=onError;

  useEffect(()=>{
    const controller=new AbortController();
    api.request<{home_layout?:HomeLayout}>("/preferences",{signal:controller.signal})
      .then(value=>{if(!controller.signal.aborted)setLayout(normalizeHomeLayout(value.home_layout));})
      .catch(error=>{if(!controller.signal.aborted){setLayout(normalizeHomeLayout());report.current(error);}});
    return()=>controller.abort();
  },[api]);

  const active=layout?.order.filter(id=>!layout.hidden.includes(id)) as Module[]|undefined;
  const sections=active?.filter(id=>!["daily","featured","recent_tracks","recent_albums"].includes(id)).sort().join(",")??"";
  const showHistory=active?.includes("recent_tracks"),showStats=active?.includes("summary"),showFeatured=active?.includes("featured");
  const showRecentAlbums=active?.includes("recent_albums");

  useEffect(()=>{
    if(!sections)return;
    const controller=new AbortController();
    api.libraryHome({storage:"owned",sections:sections.split(",") as LibraryHomeSection[]},controller.signal)
      .then(value=>{if(!controller.signal.aborted){setData(value);setUnavailable(old=>old.filter(key=>key!=="library"));}})
      .catch(()=>{if(!controller.signal.aborted)setUnavailable(old=>[...new Set([...old,"library"])]);});
    return()=>controller.abort();
  },[api,sections,revision,reload]);

  useEffect(()=>{
    if(!showHistory&&!showRecentAlbums&&!showStats&&!showFeatured)return;
    const controller=new AbortController();
    const {signal}=controller;
    const apply=<T,>(key:string,query:Promise<T>,set:(value:T)=>void)=>void query.then(value=>{
      if(!signal.aborted){set(value);setUnavailable(old=>old.filter(item=>item!==key));}
    }).catch(()=>{if(!signal.aborted)setUnavailable(old=>[...new Set([...old,key])]);});
    if(showHistory)apply("recent_tracks",api.listeningHistory(60,signal),setHistory);
    if(showRecentAlbums)apply("recent_albums",api.libraryHome({sections:["recent_albums"]},signal).then(value=>value.recent_albums),setRecentAlbums);
    if(showStats)apply("stats",api.request<ListeningStats>("/stats?period_days=30",{signal}),setStats);
    if(showFeatured&&featuredProvider)apply("featured",api.providerRecommendations(featuredProvider.id,1,signal).then(result=>result.sections.flatMap(section=>section.items)),setFeatured);
    return()=>controller.abort();
  },[api,showHistory,showRecentAlbums,showStats,showFeatured,featuredProvider?.id,revision,playbackId,reload]);

  useLayoutEffect(()=>{
    const previous=before.current;
    before.current=undefined;
    if(!previous||matchMedia("(prefers-reduced-motion: reduce)").matches||document.documentElement.dataset.performance==="low")return;
    for(const element of flow.current?.querySelectorAll<HTMLElement>("[data-flip]")??[]){
      const from=previous.get(element.dataset.flip!);
      if(!from||!element.animate)continue;
      const to=element.getBoundingClientRect(),x=from.left-to.left,y=from.top-to.top;
      if(Math.abs(x)+Math.abs(y)>1)element.animate([{transform:`translate(${x}px, ${y}px)`},{transform:"none"}],{duration:420,easing:"cubic-bezier(.22,1,.36,1)"});
    }
  },[layout?.order]);

  async function save(next:HomeLayout) {
    if(saving || !layout)return;
    const previous=layout;
    setSaving(true);
    setLayout(next);
    try {await api.saveHomeLayout(next);}
    catch(error) {setLayout(previous);report.current(error);}
    finally {setSaving(false);}
  }
  function move(from:Module,to:Module) {
    if(!layout||saving||from===to)return;
    before.current=new Map(Array.from(flow.current?.querySelectorAll<HTMLElement>("[data-flip]")??[],element=>[element.dataset.flip!,element.getBoundingClientRect()]));
    const next=layout.order.filter(id=>id!==from);
    next.splice(layout.order.indexOf(to),0,from);
    void save({...layout,order:next});
  }

  if(!layout)return <p className="muted" role="status">正在读取首页偏好…</p>;
  const order=(editing?layout.order:active??[]) as Module[];
  const seen=new Set<string>();
  const recent:Track[]=(history?.items??[]).filter(row=>!seen.has(row.track_id)&&seen.add(row.track_id)).slice(0,12).map(row=>({
    id:row.track_id,title:row.title,artist:row.artist,album:row.album,album_artist:row.album_artist,cover_url:row.cover_url,
    duration:row.duration,source:row.source,available:true,format:"unknown",sample_rate:0,channels:0,bit_depth:0,bitrate:0,recording_id:"",
  }));
  const playCard=(track:Track,list:Track[])=>void play(track,list).catch(onError);
  const renderTracks=(items:Track[])=>items.map(track=><button key={track.id} type="button" className="dashboard-card"
    onClick={()=>playCard(track,items)} disabled={!canPlay||!track.available} aria-label={`播放 ${track.title}`}>
    <Cover api={api} track={track}/><span><strong>{track.title}</strong><small><CatalogLink track={track}/></small></span><time>{formatTime(track.duration)}</time>
  </button>);
  function render(id:Module):ReactNode {
    if(id==="daily") return <><DailyShelf daily={daily} api={api} canPlay={canPlay} play={play} onError={onError} onOpen={openDaily}/>{exploration}</>;
    if(id==="summary"){
      const now=currentTrack??recent[0];
      const today=stats?.days?.find(day=>day.day===stats.end_day);
      const minutes=Math.floor((today?.listened_seconds??0)/60);
      const trend=stats?.days?.slice(-7)??[],peak=Math.max(1,...trend.map(day=>day.listened_seconds));
      return <div className="dashboard-lead">
        <div className="dashboard-focus">
          <button className="dashboard-focus-cover" onClick={openStage} aria-label="展开舞台"><Cover api={api} track={now}/></button>
          <div><small>{currentTrack&&playing?"此刻正在聆听":now?"继续聆听":"聆听空间"}{now&&now.format!=="unknown"?` · ${quality(now)}`:""}</small>
            <h2>{now?.title||"开始聆听"}</h2><p>{now?<><CatalogLink track={now}/>{now.album&&` · ${now.album}`}</>:"从曲库选择音乐"}</p>
            {(now||openLibrary)&&<div className="dashboard-focus-commands">
              {now&&<button className="primary" onClick={()=>currentTrack?openStage?.():playCard(now,recent)} disabled={!currentTrack&&!canPlay}>{currentTrack?"展开舞台":"继续播放"}</button>}
              {openLibrary&&<button className="text-button" onClick={openLibrary}>浏览曲库 →</button>}
            </div>}
          </div>
        </div>
        <div className="dashboard-metrics">
          <div><small>今日听音</small><strong>{stats?<>{minutes>=60&&<><span className="dashboard-duration-unit">{Math.floor(minutes/60)} 小时</span>{" "}</>}<span className="dashboard-duration-unit">{minutes%60} 分钟</span></>:"—"}</strong></div>
          <div><small>本地实体</small><strong>{data.summary?.total?.toLocaleString()??"—"}</strong><small>含 {data.summary?.cache??"—"} 首缓存</small></div>
          <div><small>近 7 日听音</small><div className="dashboard-trend" role="img" aria-label={trend.length?trend.map(day=>`${day.day} ${Math.floor(day.listened_seconds/60)} 分钟`).join("，"):"暂无近七日数据"}>
            {trend.map(day=><i key={day.day} style={{height:`${Math.max(5,100*day.listened_seconds/peak)}%`}} title={`${day.day} · ${Math.floor(day.listened_seconds/60)} 分钟`}/>)}
          </div></div>
        </div>
      </div>;
    }
    if(id==="recent_tracks")return renderTracks(recent);
    if(id==="tracks")return renderTracks(data.tracks??[]);
    if(id==="featured"){
      const track=featured[0];
      return track?<div className="dashboard-spotlight"><button onClick={()=>playCard(track,featured)} disabled={!canPlay} aria-label={`播放 ${track.title}`}><Play size={15}/><Cover api={api} track={track}/></button>
        <div><strong>{track.title}</strong><small><CatalogLink track={track}/> · {featuredProvider?.name}</small></div>
        <TrackStorageBadge track={track} storage={onlineStorage[track.id]}/>
        {onlineStorage[track.id]==="online"&&featuredProvider?.capabilities.includes("original_cache")&&<CacheTrackButton title={track.title} busy={cache.busy} queued={cache.pending.includes(track.id)} onClick={()=>void cache.cache([track])}/>}
        <button className="text-button" onClick={openOnline}>进入在线媒体 →</button>
        {cache.notice&&<span role="status">{cache.notice}</span>}
      </div>:null;
    }
    if(id==="artists")return data.artists?.map(person=><button key={person.id} className="dashboard-card" onClick={()=>browse("artist",person.id,person.name)}>
      <Cover api={api} track={{cover_url:person.cover_url,title:person.name,album:""}}/><span><strong>{person.name}</strong><small>{Math.floor((person.listened_seconds??0)/60)} 分钟</small></span></button>);
    return (id==="recent_albums"?recentAlbums:data[id])?.map(album=><button key={album.id} className="dashboard-card" onClick={event=>browse("album",album.id,album.title,id!=="recent_albums",albumArtwork(event.currentTarget,album.cover_url))}>
      <Cover api={api} track={{...album,album:album.title}}/><span><strong>{album.title}</strong><small><CatalogLink track={{artist:album.artist,album:album.title}}/></small></span></button>);
  }
  const exploration = !editing && <ExplorationShelf api={api} canPlay={canPlay} play={play} onError={onError} onOpen={openDaily}/>;
  return <div className="library-home dashboard" data-editing={editing}>
    <header className="dashboard-heading"><h1>首页</h1><div className="library-home-tools"><button aria-pressed={editing} onClick={()=>setEditing(!editing)}><Settings2 size={17}/>{editing?"完成编排":"编排首页"}</button></div></header>
    {!editing&&<DailySpotlight api={api} daily={daily} play={play} canPlay={canPlay} onOpen={openDaily}
      onError={onError} current={currentTrack} playing={playing} openStage={openStage}/>}
    {layout.hidden.includes("daily")&&exploration}
    {unavailable.length>0&&<div className="dashboard-status" role="status">部分首页资料暂时无法读取 <button onClick={()=>setReload(value=>value+1)}>重试</button></div>}
    {!order.length&&<p className="muted">首页模块已全部隐藏。</p>}
    <div className="dashboard-flow" ref={flow}>{order.map((id,index)=>{
      const hidden=layout.hidden.includes(id),contents=hidden?null:render(id);
      return <section key={id} className="library-home-section dashboard-module" data-module={id} data-flip={id} data-hidden={hidden||undefined}
        draggable={editing&&!saving} onDragStart={event=>{dragged.current=id;event.dataTransfer.setData("text/plain",id);}}
        onDragOver={event=>{if(editing)event.preventDefault();}}
        onDrop={event=>{event.preventDefault();if(dragged.current)move(dragged.current,id);dragged.current=undefined;}}
        onDragEnd={()=>{dragged.current=undefined;}}>
        {(!["daily","summary"].includes(id)||editing)&&<div className="section-heading">
          <h2>{editing&&<Grip size={17}/>} {titles[id]}</h2>
          {id==="albums"&&!editing&&openLibrary&&<button className="text-button" onClick={openLibrary}>全部曲库 →</button>}
          {editing&&<div className="library-arrange-controls">
            <label><input aria-label={`显示 ${titles[id]}`} type="checkbox" checked={!hidden} disabled={saving}
              onChange={event=>void save({...layout,hidden:event.target.checked?layout.hidden.filter(value=>value!==id):[...layout.hidden,id]})}/> 显示</label>
            {!["daily","summary","featured"].includes(id)&&<>
              <select aria-label={`${titles[id]}布局`} disabled={saving} value={layout.layouts[id]??(["recent_tracks","artists"].includes(id)?"list":"grid")} onChange={event=>void save({...layout,layouts:{...layout.layouts,[id]:event.target.value as "grid"|"list"}})}>
                <option value="grid">网格</option><option value="list">列表</option>
              </select>
              <select aria-label={`${titles[id]}列数`} disabled={saving||layout.layouts[id]==="list"} value={layout.columns[id]??6}
                onChange={event=>void save({...layout,columns:{...layout.columns,[id]:Number(event.target.value)}})}>
                {[2,3,4,5,6].map(cols=><option key={cols} value={cols}>{cols} 列</option>)}
              </select>
            </>}
            <IconButton label={`上移${titles[id]}`} disabled={saving||index===0} onClick={()=>move(id,order[index-1])}><ArrowUp size={16}/></IconButton>
            <IconButton label={`下移${titles[id]}`} disabled={saving||index===order.length-1} onClick={()=>move(id,order[index+1])}><ArrowDown size={16}/></IconButton>
          </div>}
        </div>}
        {!hidden&&(["daily","summary","featured"].includes(id)?contents??<p className="muted">暂无在线精选</p>:<div className="dashboard-grid" data-layout={layout.layouts[id]??(["recent_tracks","artists"].includes(id)?"list":"grid")}
          style={{"--dashboard-columns":layout.columns[id]??6} as CSSProperties}>
          {Array.isArray(contents)&&contents.length===0||contents==null?<p className="muted">暂无内容</p>:contents}
        </div>)}
      </section>;
    })}</div>
  </div>;
}
