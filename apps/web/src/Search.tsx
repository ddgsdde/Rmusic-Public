import {TrackBatchBar,TrackPick,useTrackBatch} from "./TrackBatch";
import {useExternalAccount} from "./AccountAccess";
import {useTrackSort} from "./TrackSort";
import {useEffect,useState} from "react";
import {Music2,Play,UserRound,ArrowUpRight} from "lucide-react";
import {ApiError,type RMusicClient,type Track,type ProviderManifest,type LibrarySearchEntry,type SearchRecordingGroup} from "@r-music/sdk";
import {albumArtwork,type AlbumArtwork} from "./studio/albumFlight";
import {CacheTrackButton,TrackStorageBadge,useCacheTracks,useLibraryAvailability} from "./LibraryAvailability";
import {Cover} from "./components";
import {SongMenuButton} from "./SongCollection";
import {isAndroidClient} from "./native";
import {CatalogLink} from "./CatalogLinks";
type Results={items:Track[];artists:LibrarySearchEntry[];albums:LibrarySearchEntry[];notice?:string;recording_groups?:SearchRecordingGroup[]};
const empty:Results={items:[],artists:[],albums:[]};
type Props={api:RMusicClient;localOnly?:boolean;providers?:ProviderManifest[];revision?:number;onError?:(error:unknown)=>void;query:string;
 play:(track:Track,list?:Track[])=>Promise<void>;enqueueBatch?:(tracks:Track[])=>Promise<void>;browse:(kind:"album"|"artist",id:string,name?:string,owned?:boolean,art?:AlbumArtwork)=>void;details:(track:Track)=>void};
export function SearchPage(props:Props) {
 return props.localOnly?<EditorialSearch {...props}/>:<LegacySearch {...props}/>;
}

function EditorialSearch({api,query,play,enqueueBatch,browse,providers=[],revision=0,onError=()=>{}}:Props) {
 const [local,setLocal]=useState<Results>(),[cloud,setCloud]=useState<{id:string;items:Track[];error?:string}[]>([]);
 const [loading,setLoading]=useState(true),[localError,setLocalError]=useState("");
 const term=query.trim();
 const enabled=JSON.stringify(providers.filter(provider=>provider.enabled&&provider.capabilities.includes("search")).map(provider=>provider.id));
 useEffect(()=>{
  setLocal(undefined);setLocalError("");setCloud([]);setLoading(!!term);
  if(!term)return;
  const controller=new AbortController(),{signal}=controller;
  const timer=setTimeout(()=>{
   const jobs=[api.librarySearch(term,"owned",signal).then(value=>{if(!signal.aborted)setLocal(value);})
     .catch(error=>{if(!signal.aborted)setLocalError(error.message||"曲库搜索暂时不可用");}),
    ...(JSON.parse(enabled) as string[]).map(async id=>{
     let value:{id:string;items:Track[];error?:string};
     try{value={id,items:(await api.providerSearch(id,term,signal)).items};}
     catch(error){value={id,items:[],error:error instanceof Error?error.message:"音源暂时不可用"};}
     if(!signal.aborted)setCloud(old=>[...old,value]);
   })];
   void Promise.all(jobs).finally(()=>{if(!signal.aborted)setLoading(false);});
  },260);
  return()=>{clearTimeout(timer);controller.abort();};
 },[api,term,enabled]);
 const items=[...(local?.items??[]),...cloud.flatMap(row=>row.items)];
 const storage=useLibraryAvailability(api,items,revision),cache=useCacheTracks(api,onError,revision);
 const batch=useTrackBatch([...(local?.items.slice(0,24)??[]),...cloud.flatMap(group=>group.items.slice(0,24))],term);
 const external=useExternalAccount();
 const rows=(list:Track[],provider?:ProviderManifest)=><ul className="online-track-list">
  {list.map(track=><li key={track.id} className={batch.selecting?"track-batch-row":undefined}><TrackPick batch={batch} track={track}/><button className="online-track-play" aria-label={`播放 ${track.title}`} disabled={!track.available} onClick={()=>void play(track,list.filter(item=>item.available)).catch(onError)}>
    <Cover api={api} track={track}/><span><strong>{track.title}</strong><small><CatalogLink track={track}/>{track.album&&<> · <CatalogLink track={track} album/></>}</small></span>
   </button><TrackStorageBadge track={track} storage={storage[track.id]}/>
   {provider?.capabilities.includes("original_cache")&&storage[track.id]==="online"&&track.available&&<CacheTrackButton title={track.title} busy={cache.busy} queued={cache.pending.includes(track.id)} onClick={()=>void cache.cache([track])}/>}
  </li>)}
 </ul>;
 return <div className="editorial-search">
  <h1>{term?`“${term}”`:"搜索音乐"}</h1>
  {term&&<TrackBatchBar batch={batch} play={tracks=>play(tracks[0],tracks)} enqueue={enqueueBatch} cache={external?undefined:tracks=>cache.cache(tracks.filter(track=>storage[track.id]==="online"&&providers.some(provider=>provider.id===track.source&&provider.capabilities.includes("original_cache"))))} onError={onError}/>}
  {term&&<div className="editorial-search-columns">
   <section aria-label="我的曲库（含已缓存）"><h2>我的曲库（含已缓存）</h2>
    {localError&&<p role="alert">{localError}</p>}
    {local&&<>{rows(local.items.slice(0,24))}
     {(["albums","artists"] as const).map(key=>{
      const album=key==="albums", label=album?"专辑":"艺术家";
      return local[key].length>0&&<section key={key} aria-label={label}>
       <h3>{label}</h3>
       <div className="editorial-search-entities">
        {local[key].slice(0,6).map(item=>{
         const name=item.title||item.name||"";
         const cover=item.image_url||(album?(item.cover_url||item.track.cover_url):undefined);
         return <button type="button" className="editorial-search-entity" key={item.id} aria-label={name}
          onClick={event=>browse(album?"album":"artist",item.id,name,true,album?albumArtwork(event.currentTarget,cover):undefined)}>
          {album||cover?<Cover api={api} track={{title:name,album:album?name:"",cover_url:cover}} className={album?"":"search-portrait"}/>
           :<span className="cover search-portrait"><UserRound aria-hidden="true"/></span>}
          <span className="editorial-search-entity-name" title={name}>{name}</span>
         </button>;
        })}
       </div>
      </section>;
     })}
     {!local.items.length&&!local.albums.length&&!local.artists.length&&<p className="muted">曲库中暂无匹配</p>}
    </>}
   </section>
   <section aria-label="在线媒体"><h2>在线媒体</h2>
    {providers.filter(provider=>provider.enabled&&provider.capabilities.includes("search")).map(provider=>{
     const group=cloud.find(item=>item.id===provider.id);
     return group&&(group.items.length>0||group.error)&&<div key={provider.id}><h3>{provider.name}</h3>{group.error?<p className="muted">{group.error}</p>:rows(group.items.slice(0,24),provider)}</div>;
    })}
    {!loading&&cloud.every(group=>!group.error&&!group.items.length)&&<p className="muted">在线媒体暂无匹配</p>}
    {cache.notice&&<p role="status">{cache.notice}</p>}
   </section>
  </div>}
  {term&&loading&&<p role="status" className="muted">正在搜索…</p>}
 </div>;
}
function LegacySearch({api,query,play,enqueueBatch,browse,details,providers=[],onError=()=>{}}:Props){
 const [scope,setScope]=useState<"all"|"local">("all");
 const [local,setLocal]=useState<Results>(),[combined,setCombined]=useState<Results>();
 const [localBusy,setLocalBusy]=useState(false),[cloudBusy,setCloudBusy]=useState(false);
 const [localError,setLocalError]=useState(""),[cloudError,setCloudError]=useState("");
 const [category,setCategory]=useState("all"),[limit,setLimit]=useState(24),[retry,setRetry]=useState(0);
 const term=query.trim();
 useEffect(()=>{
  setLocal(undefined);setLocalError("");setLimit(24);setLocalBusy(!!term);
  if(!term)return;
  const controller=new AbortController();
  const timer=setTimeout(()=>{
   const q=encodeURIComponent(term),options={signal:controller.signal};
   void api.librarySearch(term,undefined,controller.signal).catch(async error=>{
    if(!(error instanceof ApiError)||error.status!==404||controller.signal.aborted)throw error;
    const {items}=await api.request<{items:Track[]}>(`/library/tracks?source=local&limit=100&q=${q}`,options);
    return {...empty,items};
   })
    .then(value=>{if(!controller.signal.aborted)setLocal({...empty,...value});})
    .catch(error=>{if(!controller.signal.aborted)setLocalError(error.message||"本地搜索失败");})
    .finally(()=>{if(!controller.signal.aborted)setLocalBusy(false);});
  },120);
  return()=>{clearTimeout(timer);controller.abort();};
 },[api,term,retry]);
 useEffect(()=>{
  setCombined(undefined);setCloudError("");setCloudBusy(!!term&&scope==="all");
  if(!term||scope!=="all")return;
  const controller=new AbortController();
  const timer=setTimeout(()=>{
   void api.request<Results>(`/search?q=${encodeURIComponent(term)}`,{signal:controller.signal})
    .then(value=>{if(!controller.signal.aborted)setCombined({...empty,...value});})
    .catch(error=>{if(!controller.signal.aborted)setCloudError(error.message||"云端搜索失败");})
    .finally(()=>{if(!controller.signal.aborted)setCloudBusy(false);});
  },300);
  return()=>{clearTimeout(timer);controller.abort();};
 },[api,term,retry,scope]);
 const results=(scope==="all"?combined??local:local)??empty;
 const busy=scope==="local"?localBusy:localBusy&&!combined||cloudBusy;
 const error=scope==="local"?localError:cloudError||(!cloudBusy&&!combined?localError:"");
 const sorted=useTrackSort(results.items);
 const visibleSongs=sorted.tracks.slice(0,category==="all"?8:limit);
 const batch=useTrackBatch(visibleSongs,`${term}:${scope}:${category}`);
 const versionCounts=new Map(results.recording_groups?.map(group=>[group.preferred_track_id,group.track_ids.length]));
 const source=(id:string)=>id==="local"?"本地曲库":providers.find(provider=>provider.id===id)?.name??id;
 const heading=(label:string,key:string)=><div className="section-heading"><h2>{label}</h2>{category==="all"&&<button onClick={()=>{setCategory(key);setLimit(24);}}>查看全部 <ArrowUpRight size={14}/></button>}</div>;
 const catalog=(key:"albums"|"artists",label:string)=>results[key].length>0&&<section>{heading(label,key)}<div className="search-catalog">{results[key].filter(item=>category!=="artists"||(item.relevance??1)>0).slice(0,category==="all"?6:limit).map(item=><article key={item.id}><button className="search-identity" onClick={()=>browse(key==="albums"?"album":"artist",item.id,item.title||item.name)}>{key==="albums"?<Cover api={api} track={item.track}/>:item.image_url?<Cover api={api} track={{title:item.name||"",album:"",cover_url:item.image_url}} className="search-portrait"/>:<span className="search-portrait"><UserRound size={56}/></span>}<strong>{item.title||item.name}</strong></button>{key==="albums"&&<small><CatalogLink track={item.track}/></small>}<small className="muted">{(item.sources?.length ? item.sources : [item.source]).map(source).join(" · ")}</small></article>)}</div></section>;
 const bestArtist=results.artists.find(a=>a.name?.toLocaleLowerCase()===query.trim().toLocaleLowerCase());
 const showBest=category==="all"&&results.items.length>0&&(!isAndroidClient||!!bestArtist||results.items.length>1);
 const count=category==="songs"?results.items.length:category==="albums"?results.albums.length:results.artists.filter(a=>(a.relevance??1)>0).length;
 const songs=(category==="all"||category==="songs")&&results.items.length>0&&<section>
  {heading("歌曲","songs")}{sorted.control}<TrackBatchBar batch={batch} play={tracks=>play(tracks[0],tracks)} enqueue={enqueueBatch} onError={onError}/>
  <div className="search-songs">{visibleSongs.map(track=><article key={track.id} className={batch.selecting?"track-batch-row":undefined}><TrackPick batch={batch} track={track}/>
   <button aria-label={`播放 ${track.title}`} onClick={()=>void play(track,sorted.tracks)}><Play size={18}/></button>
   <Cover api={api} track={track}/>
   <div><button className="search-song-title" title={track.title} onClick={()=>isAndroidClient?void play(track,sorted.tracks):details(track)}>{track.title}</button><small><CatalogLink track={track}/></small></div>
   <span className="search-song-album"><CatalogLink track={track} album/></span>
   {!isAndroidClient&&<small className="muted">{source(track.source||"")}{versionCounts.has(track.id)&&` · ${versionCounts.get(track.id)} 个版本`}</small>}
   <SongMenuButton track={track}/>
  </article>)}</div>
 </section>;
 return <div className="search-results" data-category={category}>
  <h1>{query?`“${query}”`:"搜索音乐"}</h1>
  <nav className="source-tabs" aria-label="搜索分类">{[["all","综合"],["songs","歌曲"],["albums","专辑"],["artists","艺术家"]].map(([key,label])=><button key={key} aria-current={category===key?"page":undefined} className={category===key?"selected":""} onClick={()=>{setCategory(key);setLimit(24);}}>{label}</button>)}</nav>
  {<nav className="source-tabs" aria-label="搜索范围">{([["all","全部音源"],["local","本地音源"]] as const).map(([key,label])=><button key={key} aria-pressed={scope===key} className={scope===key?"selected":""} onClick={()=>{setScope(key);setLimit(24);}}>{label}</button>)}</nav>}
  {busy&&<p role="status">{scope==="all"&&local?"正在补充云端结果…":"正在搜索…"}</p>}
  {error&&<div role="alert">{error} <button onClick={()=>setRetry(x=>x+1)}>重试</button></div>}
  {results.notice&&<p className="muted">{results.notice}</p>}
  {!busy&&!error&&query&&!results.items.length&&<div className="search-empty"><Music2/><h2>没有找到相关音乐</h2><p>换一个歌曲、专辑或歌手名称试试。</p></div>}
  {showBest&&<section className="search-best">
   {bestArtist?<button onClick={()=>browse("artist",bestArtist.id,bestArtist.name)}><Cover api={api} track={{title:bestArtist.name||"",album:"",cover_url:bestArtist.image_url}} className="search-portrait"/><span><small>最相关 · 艺术家</small><strong>{bestArtist.name}</strong></span><ArrowUpRight/></button>:
    <button onClick={()=>isAndroidClient?void play(results.items[0],sorted.tracks):details(results.items[0])}><Cover api={api} track={results.items[0]}/><span><small>最相关 · 歌曲</small><strong>{results.items[0].title}</strong></span>{isAndroidClient?<Play/>:<ArrowUpRight/>}</button>}
  </section>}
  {isAndroidClient&&songs}
  {(category==="all"||category==="artists")&&catalog("artists","艺术家")}
  {(category==="all"||category==="albums")&&catalog("albums","专辑")}
  {!isAndroidClient&&songs}
  {category==="artists"&&!busy&&results.items.length>0&&count===0&&<p className="muted">没有名称匹配的艺术家</p>}
  {category!=="all"&&count>limit&&<button onClick={()=>setLimit(n=>n+24)}>显示更多</button>}
 </div>;
}
