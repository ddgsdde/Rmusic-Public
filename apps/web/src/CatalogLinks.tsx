import {createContext,useContext,useEffect,useRef,useState,type ReactNode} from "react";
import type {RMusicClient,Track} from "@r-music/sdk";
import {albumArtwork,type AlbumArtwork} from "./studio/albumFlight";
import {Modal} from "./components";
export type CatalogTrack=Pick<Track,"artist"|"album">&Partial<Track>;
export function AlbumArtworkLink({track,children,coverMenu=false}:{track:CatalogTrack;children:ReactNode;coverMenu?:boolean}){
 const context=useContext(Context);
 return <button className="recommendation-cover" aria-label={`打开专辑 ${track.album}`} aria-haspopup={coverMenu?"menu":undefined} aria-description={coverMenu?"长按打开推荐操作":undefined} disabled={!context||!hasAlbum(track)} onClick={event=>context?.open(track,"album",0,undefined,albumArtwork(event.currentTarget,track.cover_url))}>{children}</button>;
}
type Kind="artist"|"album";
type Link={id:string;name?:string;title?:string;artist?:string;source?:string};
const Context=createContext<{browse:(kind:Kind,id:string,name?:string,art?:AlbumArtwork)=>void;open:(track:CatalogTrack,kind:Kind,index:number,name?:string,art?:AlbumArtwork)=>void;api:RMusicClient}|null>(null);
const BAND_EXCEPTIONS = new Set([
 "ac/dc","earth, wind & fire","simon & garfunkel","hall & oates","florence + the machine",
 "mumford & sons","of monsters and men","tears for fears","kool & the gang","peter, paul & mary",
 "crosby, stills, nash & young","the mamas & the papas","belle & sebastian","brooks & dunn",
 "iron & wine","tegan and sara","huey lewis & the news","bob marley & the wailers",
 "nick cave & the bad seeds","tom petty and the heartbreakers","hootie & the blowfish",
 "earth wind & fire","daryl hall & john oates","crosby, stills & nash","angus & julia stone",
 "matt & kim","she & him","tyler, the creator","emerson, lake & palmer",
]);

function splitDisplayCollaborators(raw:string):string[]{
 const trimmed=raw.trim();
 const separator=/\s+(?:\/|&|×|feat\.?|ft\.?|featuring|vs\.?|with)\s+|[,、；]|;\s*/i;
 let remaining=trimmed.replace(/\s*\((?:feat\.?|ft\.?|featuring)\s+([^)]+)\)/gi,(_,inner)=>` / ${inner}`);
 const parts:string[]=[];
 while(remaining&&parts.length<64){
  const lower=remaining.toLowerCase();
  let protectedLength=0;
  for(const name of BAND_EXCEPTIONS){
   if(name.length<=protectedLength||!lower.startsWith(name))continue;
   const tail=remaining.slice(name.length);
   if(!tail||separator.exec(tail)?.index===0)protectedLength=name.length;
  }
  const match=separator.exec(remaining.slice(protectedLength));
  const end=match?protectedLength+match.index:remaining.length;
  const name=remaining.slice(0,end).trim();
  if(name)parts.push(name);
  remaining=match?remaining.slice(end+match[0].length).trimStart():"";
 }
 return !remaining&&parts.length?parts:trimmed?[trimmed]:[];
}

export function artistNames(track:CatalogTrack):string[]{
 const explicit=track.provider_data?.artist_credits as {name?:string}[]|undefined;
 if(Array.isArray(explicit)&&explicit.length>0&&explicit.length<=64&&explicit.every(x=>typeof x.name==="string"&&x.name.trim()))return explicit.map(x=>x.name!);
 const provider=track.source==="local"?(track.provider_data?.cached_from as {source?:string})?.source||track.source:track.source;
 const metadata=track.provider_data?.provider_metadata;
 const people=metadata?.artists;
 if(metadata?.matched&&metadata.source===provider&&metadata.track?.artist===track.artist&&Array.isArray(people)&&people.length>0&&people.length<=64&&people.every(person=>person.name)){
  const names=people.map(person=>person.name!);if(names.join(" / ")===track.artist)return names;
 }
 return splitDisplayCollaborators(track.artist);
}
export function CatalogNavigation({api,location,navigate,onError,children}:{api:RMusicClient;location:string;navigate:(kind:Kind,id:string,name?:string,art?:AlbumArtwork)=>void;onError:(error:unknown)=>void;children:ReactNode}){
 const pending=useRef<AbortController|null>(null),[choices,setChoices]=useState<{kind:Kind;items:Link[]}|null>(null);
 useEffect(()=>()=>{pending.current?.abort();},[api,location]);
 const open=async(track:CatalogTrack,kind:Kind,index:number,selectedName?:string,art?:AlbumArtwork)=>{
  pending.current?.abort();const controller=new AbortController();pending.current=controller;
  try{
   let items:Link[];
   {
    const links=await api.request<{resolved:boolean;artists:Link[];album:Link}>("/library/links",{method:"POST",body:JSON.stringify({resolve_credits:kind==="artist",track_id:track.id,artist:track.artist,album:track.album,album_artist:track.album_artist,source:track.source,provider_data:track.provider_data||{}}),signal:controller.signal});
    const names=artistNames(track);
    const matching=links.artists.filter(person=>person.name===(selectedName??names[index]));
    items=kind==="album"?[links.album]:matching.length||names.length!==1?matching:links.artists;
   if(!links.resolved){
    const name=kind==="album"?track.album:selectedName||artistNames(track)[index];
    const page=await api.request<{items:Link[]}>(`/library/${kind==="album"?"albums":"artists"}?q=${encodeURIComponent(name)}&limit=200`,{signal:controller.signal});
    items=page.items.filter(item=>kind==="album"?item.title===name&&(!track.album_artist||item.artist===track.album_artist):item.name===name);
   }
   }
   if(controller.signal.aborted)return;
   if(items.length===1){setChoices(null);const item=items[0],label=item.name||item.title;if(art)navigate(kind,item.id,label,art);else navigate(kind,item.id,label);}
   else if(items.length>1)setChoices({kind,items});
   else throw new Error("没有可确认身份的曲库资料，请先打开歌曲资料查看关联目录。");
  }catch(error){if(!controller.signal.aborted)onError(error);}
 };
 return <Context.Provider value={{api,browse:navigate,open:(track,kind,index,name,art)=>void open(track,kind,index,name,art)}}>{children}{choices&&<Modal title="选择对应资料" onClose={()=>setChoices(null)}>{choices.items.map(item=><button key={item.id} onClick={()=>{navigate(choices.kind,item.id,item.name||item.title);setChoices(null);}}>{item.name||item.title} · {item.artist||item.source||item.id.slice(0,8)}</button>)}</Modal>}</Context.Provider>;
}
export function hasAlbum(track:CatalogTrack):boolean {
 const name=track.album.trim().toLowerCase();return !!name&&(!['none','null','unknown','unknown album','未知专辑','未提供专辑信息'].includes(name)||!!track.provider_data?.release_id);
}
export function CatalogLink({track,album=false,separator=" / "}:{track:CatalogTrack;album?:boolean;separator?:string}){
 const context=useContext(Context),[resolved,setResolved]=useState<string[]>([]);
 const api=context?.api;
 const hasArtist=(name:string)=>!["","未知艺术家","unknown artist"].includes(name.trim().toLowerCase());
 useEffect(()=>{setResolved([]);if(!api||album||track.source==="local"||!track.id||artistNames(track).length!==1||hasArtist(track.artist)&&!track.artist.includes(" / ")&&(track.provider_data?.artist_ids?.length??0)<2)return;const abort=new AbortController();
  void api.request<{artists:Link[]}>("/library/links",{method:"POST",body:JSON.stringify({resolve_credits:true,track_id:track.id,artist:track.artist,album:track.album,source:track.source||"",provider_data:track.provider_data||{}}),signal:abort.signal}).then(v=>{const names=v.artists.map(p=>p.name||"");if(!abort.signal.aborted&&names.length>(hasArtist(track.artist)?1:0)&&names.every(hasArtist)&&new Set(names).size===names.length)setResolved(names);}).catch(()=>{});return()=>abort.abort();
 },[api,album,track.id,track.artist,track.source]);
 if(album&&!hasAlbum(track))return <span className="muted">未归属专辑</span>;
 const names=album?[track.album]:resolved.length?resolved:artistNames(track);
 if(!album&&!names.some(hasArtist))return <span className="muted">艺人未标注</span>;
 const displayName=(name:string)=>album||separator===" / "?name:name.replaceAll(" / ",separator);
 if(!context)return <>{names.map(displayName).join(separator)}</>;
 return <span className="catalog-links">{names.map((name,index)=><span key={`${index}:${name}`}>{index>0&&separator}<span className="catalog-link" role="link" tabIndex={0} title={`打开${album?"专辑":"歌手"} ${name}`} onClick={e=>{e.stopPropagation();context.open(track,album?"album":"artist",index,name);}} onDoubleClick={e=>e.stopPropagation()} onKeyUp={e=>{if(e.key==="Enter"||e.key===" ")e.stopPropagation();}} onKeyDown={e=>{if(e.key==="Enter"||e.key===" "){e.preventDefault();e.stopPropagation();context.open(track,album?"album":"artist",index,name);}}}>{displayName(name)}</span></span>)}</span>;
}

export function useCatalogNavigation(){return useContext(Context);}
