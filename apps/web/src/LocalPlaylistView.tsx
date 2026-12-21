import {TrackBatchBar,TrackPick,useTrackBatch} from "./TrackBatch";
import {CatalogSort} from "./CatalogControls";
import {trackSortOptions} from "./TrackSort";
import {moveOrder,useTrackReorder} from "./useTrackReorder";
import {useTrackContextMenu} from "./TrackContextMenu";
import {invalidatePlaylistPages} from "./playlistPageCache";
import {CatalogLink} from "./CatalogLinks";
import {PlaylistExport} from "./PlaylistExchange";
import {playlistPage,rememberPlaylistPage} from "./playlistPageCache";
import {CacheTrackButton,TrackStorageBadge,useCacheTracks,useLibraryAvailability} from "./LibraryAvailability";
import {useExternalAccount} from "./AccountAccess";
import {useEffect,useRef,useState,type ReactNode} from "react";
import {ArrowLeft,ListPlus,Play} from "lucide-react";
import type {Playlist,ProviderManifest,RMusicClient,Track} from "@r-music/sdk";
import {Cover,IconButton,quality} from "./components";
import {SongButtons} from "./SongCollection";
import {isAndroidClient} from "./native";
import {Pagination,usePaging} from "./Pagination";
import {formatTime} from "./lyrics";
import type {Picks} from "./PersonalRecommendations";
function PlaylistDetailHeader({api,title,summary,artwork,back,backLabel,playAll,canPlay,mainHeading=false,children}:{
 api:RMusicClient;title:string;summary:string;artwork?:Pick<Track,"cover_url"|"title"|"album">;
 back:()=>void;backLabel:string;playAll:()=>void;canPlay:boolean;mainHeading?:boolean;children?:ReactNode;
}){
 const Heading=mainHeading?"h1":"h2";
 return <>
  <div className="subpage-header">
   <div className="subpage-header-left">
    <button className="subpage-back-btn" onClick={back}><ArrowLeft size={16}/><span>{backLabel}</span></button>
   </div>
   <div className="subpage-header-actions">
    <button className="primary" disabled={!canPlay} onClick={playAll}><Play size={16} fill="currentColor"/>播放全部</button>
    {children}
   </div>
  </div>
  <div className="playlist-detail-heading">
   <Cover api={api} track={artwork}/>
   <div className="playlist-detail-copy"><Heading>{title}</Heading><p className="muted">{summary}</p>
   </div>
  </div>
 </>;
}

export function LocalPlaylistView({api,playlist,back,play,enqueue,showError,playAll,onChanged,providers=[],libraryRevision=0}:{providers?:ProviderManifest[];libraryRevision?:number;api:RMusicClient;playlist:Playlist;back:()=>void;play:(track:Track,list?:Track[],index?:number)=>Promise<void>;enqueue:(track:Track)=>Promise<void>;showError:(error:unknown)=>void;playAll:()=>void;onChanged:(playlist:Playlist)=>void}){
 const trackIds=playlist.track_ids??[];
 const contextMenu=useTrackContextMenu();
 const [order,setOrder]=useState("default"),favorite=playlist.id.startsWith("favorites-");
 const paging=usePaging(`rmusic.playlist-page:${api.baseUrl}:${playlist.id}:${order}`),[items,setItems]=useState<Track[]>([]),[total,setTotal]=useState(trackIds.length),[busy,setBusy]=useState(false);
 const [sorting,setSorting]=useState(false);
 const playbackRequest=useRef<AbortController|null>(null);
 useEffect(()=>()=>playbackRequest.current?.abort(),[api,playlist.id,order]);
 const batch=useTrackBatch(items,`${playlist.id}:${order}:${paging.page}:${paging.size}`);
 const reorder=useTrackReorder({version:JSON.stringify([playlist.id,trackIds]),count:trackIds.length,disabled:batch.selecting||favorite||order!=="default"||sorting||busy||!!playlist.smart_query||items.length!==Math.min(paging.size,Math.max(0,trackIds.length-(paging.page-1)*paging.size)),onMove:(from,to)=>{setSorting(true);const nextOrder=moveOrder(trackIds.length,from,to);void api.put<Playlist>(`/playlists/${encodeURIComponent(playlist.id)}`,{track_ids:nextOrder.map(i=>trackIds[i]),expected:{name:playlist.name,track_ids:trackIds}}).then(saved=>{invalidatePlaylistPages(api);const savedIds=saved.track_ids??[];const byId=new Map(items.map(track=>[track.id,track]));const ids=savedIds.slice((paging.page-1)*paging.size,paging.page*paging.size);const reordered=ids.map(id=>byId.get(id)).filter((track):track is Track=>!!track);if(reordered.length===ids.length){setItems(reordered);rememberPlaylistPage(api,JSON.stringify([saved.id,savedIds.join("|"),paging.page,paging.size]),{items:reordered,total:savedIds.length});}onChanged(saved);window.dispatchEvent(new CustomEvent("rmusic-playlists-changed",{detail:api}));}).catch(showError).finally(()=>setSorting(false));}});
 const version=playlist.smart_query?JSON.stringify(playlist.smart_query):trackIds.join("|");
 useEffect(()=>{let active=true;const key=JSON.stringify([playlist.id,version,paging.page,paging.size,order]);const controller=new AbortController();const cached=playlistPage<{items:Track[];total:number}>(api,key);if(cached){setItems(cached.value.items);setTotal(cached.value.total);}setBusy(!cached);if(cached?.fresh)return;api.request<{items:Track[];total:number}>(`/playlists/${encodeURIComponent(playlist.id)}/tracks?limit=${paging.size}&offset=${(paging.page-1)*paging.size}&sort=${encodeURIComponent(order)}&view=compact`,{signal:controller.signal}).then(value=>{if(active){rememberPlaylistPage(api,key,value);setItems(value.items);setTotal(value.total);}}).catch(error=>{if(active)showError(error);}).finally(()=>{if(active)setBusy(false);});return()=>{active=false;controller.abort();};},[api,playlist.id,version,paging.page,paging.size,order]);
 const availability=useLibraryAvailability(api,items,libraryRevision);
 const cache=useCacheTracks(api,showError,libraryRevision),external=useExternalAccount();
 const cacheable=(track:Track)=>track.available&&availability[track.id]==="online"&&providers.some(provider=>provider.id===track.source&&provider.enabled&&provider.capabilities.includes("original_cache"));
 const online=items.filter(track=>cacheable(track)&&!cache.pending.includes(track.id));
 async function removeTrack(track:Track){await api.post(`/playlists/${encodeURIComponent(playlist.id)}/tracks`,{track_id:track.id,remove:true});invalidatePlaylistPages(api);setItems(old=>old.filter(t=>t.id!==track.id));setTotal(n=>Math.max(0,n-1));window.dispatchEvent(new CustomEvent("rmusic-playlists-changed",{detail:api}));}
 async function playFrom(track?:Track,row=0){
   playbackRequest.current?.abort();
   const controller=new AbortController();
   playbackRequest.current=controller;
   const queue:Track[]=[];
   const anchor=(paging.page-1)*paging.size;
   const base=`/playlists/${encodeURIComponent(playlist.id)}/tracks?limit=${paging.size}&sort=${encodeURIComponent(order)}&view=compact`;
   let total:number|undefined,index=track?undefined:0;
   try{
     for(let offset=0;total===undefined||offset<total;offset+=paging.size){
       const page=await api.request<{items:Track[];total:number}>(`${base}&offset=${offset}`,{signal:controller.signal});
       if(controller.signal.aborted)return;
       if(page.total>10000)throw new Error("歌单超过一万首，请先筛选。");
       if(total!==undefined&&total!==page.total)throw new Error("歌单已变化，请刷新后再播放。");
       total=page.total;
       if(track&&offset===anchor){
         if(page.items[row]?.id!==track.id)throw new Error("歌曲位置已变化，请刷新后再播放。");
         index=queue.length+row;
       }
       queue.push(...page.items);
     }
     if(index===undefined||!queue[index])throw new Error("歌单中没有可播放的歌曲。");
     if(!controller.signal.aborted)await play(queue[index],queue,index);
   }catch(error){if(!controller.signal.aborted)showError(error);}
   finally{if(playbackRequest.current===controller)playbackRequest.current=null;}
 }
 return <div className="local-playlist-view">
  <PlaylistDetailHeader api={api} title={playlist.name} summary={`${total} 首歌曲 · ${playlist.sync?"云端同步":"本地歌单"}`}
    artwork={{cover_url:playlist.cover_url,title:playlist.name,album:playlist.name}}
    back={back} backLabel="全部歌单" playAll={order==="default"?playAll:()=>void playFrom()} canPlay={!!total}>
    <PlaylistExport api={api} playlist={playlist}/>
    {!external&&online.length>1&&<button disabled={cache.busy} onClick={()=>void cache.cache(online)}>缓存本页在线曲目</button>}
    <span className="playlist-detail-sort"><CatalogSort label="排序" value={order} change={setOrder} options={trackSortOptions} defaultLabel={favorite?"最近加入我喜欢":undefined}/></span>
  </PlaylistDetailHeader>
  {cache.notice&&<p className="muted" role="status">{cache.notice}</p>}
  <TrackBatchBar batch={batch} play={tracks=>play(tracks[0],tracks)} enqueue={async tracks=>{for(const track of tracks)await enqueue(track);}} cache={external?undefined:tracks=>cache.cache(tracks.filter(cacheable))} remove={playlist.smart_query?undefined:async tracks=>{for(const track of tracks)await removeTrack(track);}} onError={showError}/>
  <div className="discovery-track-list" ref={reorder.container} aria-busy={sorting}>{items.map((track,index)=>{const remove=playlist.smart_query?undefined:()=>removeTrack(track);return <div className={`discovery-track ${batch.selecting?"track-batch-row":""} ${favorite||playlist.smart_query||order!=="default"?"":"reorderable-track"}`} {...reorder.rowProps((paging.page-1)*paging.size+index)} key={`${track.id}-${index}`} onContextMenu={e=>contextMenu?.(e,track,remove)}><TrackPick batch={batch} track={track}/>{!favorite&&!playlist.smart_query&&order==="default"&&reorder.handle((paging.page-1)*paging.size+index,track.title)}<button className="discovery-track-title" onClick={()=>void playFrom(track,index)}><Cover api={api} track={track}/><span className="discovery-track-name"><strong title={track.title}>{track.title}</strong></span></button><span className="discovery-artist"><CatalogLink track={track}/></span><span className="source-label playlist-source"><span className="playlist-source-name">{track.source==="local"?"本地":providers.find(provider=>provider.id===track.source)?.name??track.source}</span><TrackStorageBadge track={track} storage={availability[track.id]}/></span><span className="discovery-quality">{quality(track)}</span><time>{formatTime(track.duration)}</time><div className="row-actions">{!external&&cacheable(track)&&<CacheTrackButton title={track.title} busy={cache.busy} queued={cache.pending.includes(track.id)} onClick={()=>void cache.cache([track])}/>}<SongButtons track={track} remove={isAndroidClient?undefined:remove}/><IconButton label={`追加 ${track.title}`} onClick={()=>void enqueue(track)}><ListPlus size={17}/></IconButton></div></div>;})}</div>
  <Pagination page={paging.page} size={paging.size} total={total} busy={busy} onChange={paging.change}/>
 </div>;
}

export function DailyPlaylistPage({api,picks,canPlay,play,enqueueBatch,back,backLabel,onError}:{
  api:RMusicClient; picks:Picks; canPlay:boolean; play:(track:Track,tracks:Track[])=>Promise<void>; enqueueBatch?:(tracks:Track[])=>Promise<void>; back:()=>void; backLabel:string;
  onError:(error:unknown)=>void;
}) {
  const menu=useTrackContextMenu();
  const tracks=picks.items;
  const batch=useTrackBatch(tracks,picks.date??"");
  const start=(track:Track)=>void play(track,tracks).catch(onError);
  const summary=[picks.date,`${tracks.length} 首歌曲`].filter(Boolean).join(" · ");
  const showScores=tracks.some(track=>picks.scores?.[track.id]!==undefined);
  return <section className="local-playlist-view daily-playlist-page" aria-labelledby="daily-tracks">
    <PlaylistDetailHeader api={api} title={picks.exploration?"歌曲探索":"每日歌单"} mainHeading summary={summary}
      artwork={tracks.find(track=>track.cover_url)??tracks[0]} canPlay={canPlay&&tracks.length>0}
      playAll={()=>{if(tracks[0])start(tracks[0]);}} back={back} backLabel={backLabel}/>
    <TrackBatchBar batch={batch} play={canPlay?items=>play(items[0],items):undefined} enqueue={enqueueBatch} onError={onError}/>
    <div className="daily-page-columns">
      <h2 id="daily-tracks">曲目</h2>
      {showScores&&<span>偏好分</span>}
    </div>
    <ol className="discovery-track-list">
      {tracks.map(track=>{
        const score=picks.scores?.[track.id];
        return <li className={batch.selecting?"discovery-track track-batch-row":"discovery-track"} key={track.id} onContextMenu={event=>menu?.(event,track)}>
          <TrackPick batch={batch} track={track}/>
          <button className="discovery-track-title" onClick={()=>start(track)} disabled={!canPlay||!track.available}
            aria-label={`播放 ${track.title}`}>
            <Cover api={api} track={track}/>
            <span className="daily-track-label"><strong title={track.title}>{track.title}</strong>
              <small title={track.artist}><CatalogLink track={track}/></small></span>
          </button>
          <span className="daily-preference-score" aria-label={score===undefined?undefined:`偏好分 ${score}`}>{score}</span>
          <time>{formatTime(track.duration)}</time>
          <div className="row-actions"><SongButtons track={track}/></div>
        </li>;
      })}
    </ol>
  </section>;
}
