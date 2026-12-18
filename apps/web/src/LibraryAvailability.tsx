import {useEffect,useState} from "react";
import {Download} from "lucide-react";
import type {LibraryAvailability,RMusicClient,Track} from "@r-music/sdk";

export function useLibraryAvailability(api:RMusicClient,tracks:Track[],revision=0) {
  const ids=JSON.stringify([...new Set(tracks.map(track=>track.id))]);
  const [value,setValue]=useState<{api:RMusicClient;items:Record<string,LibraryAvailability>}>();
  useEffect(()=>{
    const controller=new AbortController();
    const list=JSON.parse(ids) as string[];
    if(!list.length)return;
    void Promise.all(Array.from({length:Math.ceil(list.length/200)},(_,n)=>api.libraryAvailability(list.slice(n*200,(n+1)*200),controller.signal)))
      .then(pages=>{if(!controller.signal.aborted)setValue({api,items:Object.assign({},...pages.map(page=>page.items))});})
      .catch(()=>{});
    return()=>controller.abort();
  },[api,ids,revision]);
  return value?.api===api?value.items:{};
}

export function TrackStorageBadge({track,storage}:{track:Track;storage?:LibraryAvailability}) {
  const state=storage??(track.source==="local"?(track.provider_data?.cached_from?"cache":"local"):undefined);
  const label=state==="online"?"仅在线":state==="cache"?"已在本地曲库 · 缓存":state==="local"?"已在本地曲库 · 目录":undefined;
  return label?<span className="track-storage" data-storage={state}>{label}</span>:null;
}

export function useCacheTracks(api:RMusicClient,onError:(error:unknown)=>void,revision:number) {
  const [pending,setPending]=useState<string[]>([]),[busy,setBusy]=useState(false),[notice,setNotice]=useState("");
  useEffect(()=>{
    if(!pending.length)return;
    const controller=new AbortController(),{signal}=controller;
    void Promise.all(pending.map(async id=>({id,status:(await api.trackCacheStatus(id,signal).catch(()=>undefined))?.status}))).then(states=>{
      if(signal.aborted)return;
      const ready=states.filter(item=>["ready","tagging"].includes(item.status??""));
      const failed=states.filter(item=>["failed","unable","cancelled","missing","completed"].includes(item.status??""));
      const settled=new Set([...ready,...failed].map(item=>item.id));
      if(settled.size)setPending(current=>current.filter(id=>!settled.has(id)));
      if(failed.length)setNotice(`${failed.length} 首缓存未完成，可以重试`);
      else if(ready.length)setNotice(`${ready.length} 首已缓存`);
    });
    return()=>controller.abort();
  },[api,pending,revision]);
  async function cache(tracks:Track[]) {
    if(busy)return;
    const ids=[...new Set(tracks.map(track=>track.id))].filter(id=>!pending.includes(id));
    if(!ids.length)return;
    setBusy(true);
    const added:string[]=[];
    let failed=0;
    for(const id of ids) {
      try {await api.cacheTrack(id);added.push(id);}
      catch(error) {failed++;if(ids.length===1)onError(error);}
    }
    setPending(old=>[...old,...added]);
    setNotice(`${added.length} 首已提交缓存${failed?`，${failed} 首提交失败`:""}`);
    setBusy(false);
  }
  return {pending,busy,notice,cache};
}

export function CacheTrackButton({title,busy,queued,onClick}:{title:string;busy:boolean;queued:boolean;onClick:()=>void}) {
  return <button className="cache-track-button" aria-label={`缓存入库 ${title}`} disabled={busy||queued} onClick={onClick}>
    <Download size={15}/>{queued?"已提交":"缓存入库"}
  </button>;
}
