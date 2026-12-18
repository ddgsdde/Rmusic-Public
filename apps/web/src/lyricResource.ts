import {useCallback,useContext,useEffect,useState,useSyncExternalStore} from "react";
import type {LyricDocument,RMusicClient} from "@r-music/sdk";
import {cachedResource,forgetResource,loadResource} from "./resourceCache";
import {ExternalAccountContext} from "./AccountAccess";

export const originalLyricSource="@original";
const defaultEvent="rmusic-core-lyric-default";
const defaults=new WeakMap<RMusicClient,{source:string|null;revision:number}>();
const defaultRevision=(api:RMusicClient)=>defaults.get(api)?.revision??0;
const translationRevision=new WeakMap<RMusicClient,number>();
const selectionRevision=new WeakMap<RMusicClient,Map<string,number>>();
const key=(api:RMusicClient,id:string,source:string)=>`lyrics-v2:${id}:${source||"default"}:${source?0:defaultRevision(api)}:${translationRevision.get(api)??0}:${selectionRevision.get(api)?.get(id)??0}`;
const choiceKey=(api:RMusicClient,id:string)=>`rmusic.lyric-source:${api.baseUrl}:${id}`;
const choiceEvent="rmusic-lyric-source";

export function updateCoreLyricDefault(api:RMusicClient,source:string|null) {
 if(defaults.get(api)?.source===source)return;
 defaults.set(api,{source,revision:defaultRevision(api)+1});
 window.dispatchEvent(new CustomEvent(defaultEvent,{detail:api}));
}
export function invalidateCoreLyrics(api:RMusicClient) {
 translationRevision.set(api,(translationRevision.get(api)??0)+1);
 window.dispatchEvent(new CustomEvent(defaultEvent,{detail:api}));
}
export function invalidateTrackLyricSelection(api:RMusicClient,id:string) {
 if(savedChoice(api,id)){
  try{localStorage.removeItem(choiceKey(api,id));}catch{}
  window.dispatchEvent(new Event(choiceEvent));
 }
 const revisions=selectionRevision.get(api)??new Map<string,number>();
 if(revisions.size>=128&&!revisions.has(id))revisions.delete(revisions.keys().next().value!);
 revisions.set(id,(revisions.get(id)??0)+1);
 selectionRevision.set(api,revisions);
 window.dispatchEvent(new CustomEvent(defaultEvent,{detail:api}));
}

function savedChoice(api:RMusicClient,id:string){
 try{return id?localStorage.getItem(choiceKey(api,id))||"":"";}catch{return "";}
}
export function useLyricSource(api:RMusicClient,id:string) {
 const external=useContext(ExternalAccountContext);
 const [saved,setSaved]=useState(()=>({api,id,source:savedChoice(api,id)}));
 useEffect(()=>{
  const update=()=>setSaved({api,id,source:savedChoice(api,id)});
  update();
  window.addEventListener(choiceEvent,update);
  return()=>window.removeEventListener(choiceEvent,update);
 },[api,id]);
 const change=async (source:string, recording?:string)=>{
  if(!id)return;
  const stored=!external&&!!cachedLyrics(api,id,savedChoice(api,id))?.selection;
  if(stored) await api.setTrackLyricSelection(id,{source:source||null,recording:recording??null});
  try{
   if(source&&!stored)localStorage.setItem(choiceKey(api,id),source);
   else localStorage.removeItem(choiceKey(api,id));
  }catch{}
  window.dispatchEvent(new Event(choiceEvent));
  setSaved({api,id,source:stored?"":source});
  if(stored)invalidateTrackLyricSelection(api,id);
 };
 return [saved.api===api&&saved.id===id?saved.source:savedChoice(api,id),change] as const;
}
export function cachedLyrics(api:RMusicClient,id:string,source=""){return cachedResource<LyricDocument>(api,key(api,id,source));}
export function loadLyrics(api:RMusicClient,id:string,force=false,source=""){
 const resourceKey=key(api,id,source);
 if(force)forgetResource(api,resourceKey);
 return loadResource(api,resourceKey,async()=>{
  const controller=new AbortController(),timeout=setTimeout(()=>controller.abort(),20000);
  try{return await api.trackLyrics(id,source,controller.signal,force);}
  finally{clearTimeout(timeout);}
 },document=>{
  const fallback=document.fallback_reason||(document.preferred_source&&document.source!==document.preferred_source);
  return source||fallback||(!document.text.trim()&&!document.word_timing?.length)?60000:3600000;
 },force);
}


const refreshEvent="rmusic-lyric-refresh";
type LyricRefresh={api:RMusicClient;key:string;request:Promise<LyricDocument>};

export function useLyricDocument(api:RMusicClient,id:string,source:string){
 const subscribe=useCallback((listener:()=>void)=>{
  const update=(event:Event)=>{if((event as CustomEvent<RMusicClient>).detail===api)listener();};
  window.addEventListener(defaultEvent,update);
  return()=>window.removeEventListener(defaultEvent,update);
 },[api]);
 const snapshotKey=()=>key(api,id,source);
 const resourceKey=useSyncExternalStore(subscribe,snapshotKey,snapshotKey);
 const [reload,setReload]=useState<LyricRefresh>();
 const [loaded,setLoaded]=useState<{api:RMusicClient;key:string;document?:LyricDocument;loading:boolean;failed:boolean}>();
 useEffect(()=>{
  const update=(event:Event)=>{
   const refresh=(event as CustomEvent<LyricRefresh>).detail;
   if(refresh.api===api&&refresh.key===resourceKey)setReload(refresh);
  };
  setReload(previous=>previous?.api===api&&previous.key===resourceKey?previous:undefined);
  window.addEventListener(refreshEvent,update);
  return()=>window.removeEventListener(refreshEvent,update);
 },[api,resourceKey]);
 useEffect(()=>{
  if(!id)return;
  let active=true;
  const saved=cachedLyrics(api,id,source);
  const snapshot={api,key:resourceKey,document:saved,loading:!saved,failed:false};
  setLoaded(snapshot);
  const request=reload?.api===api&&reload.key===resourceKey
   ?reload.request:loadLyrics(api,id,false,source);
  void request.then(document=>{
   if(active)setLoaded({...snapshot,document,loading:false});
  }).catch(()=>{
   if(active)setLoaded({...snapshot,loading:false,failed:true});
  });
  return()=>{active=false;};
 },[api,id,source,reload,resourceKey]);
 const refresh=()=>{
  if(!id)return;
  const request=loadLyrics(api,id,true,source);
  void request.catch(()=>{});
  window.dispatchEvent(new CustomEvent<LyricRefresh>(refreshEvent,{detail:{api,key:resourceKey,request}}));
 };
 const current=loaded?.api===api&&loaded.key===resourceKey?loaded:undefined;
 return {document:current?.document??null,loading:current?.loading??!!id,failed:current?.failed??false,refresh};
}

const offsetEvent="rmusic-lyric-offset";
function savedOffset(key:string){
 try{const value=Number(localStorage.getItem(key));return Number.isFinite(value)?value:0;}catch{return 0;}
}
export function useLyricOffset(api:RMusicClient,id:string){
 const key=`rmusic.lyric-offset:${api.baseUrl}:${id}`;
 const [saved,setSaved]=useState(()=>({key,value:savedOffset(key)}));
 useEffect(()=>{
  const update=(event:Event)=>{
   const offset=(event as CustomEvent<{key:string;value:number}>).detail;
   if(offset.key===key)setSaved(offset);
  };
  window.addEventListener(offsetEvent,update);
  return()=>window.removeEventListener(offsetEvent,update);
 },[key]);
 const change=(value:number)=>{
  if(!id)return;
  try{
   if(value)localStorage.setItem(key,String(value));
   else localStorage.removeItem(key);
  }catch{}
  window.dispatchEvent(new CustomEvent(offsetEvent,{detail:{key,value}}));
 };
 return [id?(saved.key===key?saved.value:savedOffset(key)):0,change] as const;
}
