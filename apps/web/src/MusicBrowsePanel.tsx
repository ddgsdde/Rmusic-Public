import {CatalogLink} from "./CatalogLinks";
import {useEffect,useState} from "react";
import type {CreditRole,LibraryCredit,LibraryWork,Page,RMusicClient,Track,WorkMovements} from "@r-music/sdk";
import {ArrowLeft,Play} from "lucide-react";
import {SlidingTabs} from "./studio/SlidingTabs";
import {Pagination} from "./Pagination";
import {errorMessage} from "./errorRecovery";

const roleNames:Record<CreditRole,string>={
  performer:"表演",album_artist:"专辑艺术家",composer:"作曲",conductor:"指挥",
  lyricist:"作词",producer:"制作",engineer:"录音工程",
};
type Mode="works"|"credits";
type Selection={kind:"works";item:LibraryWork}|{kind:"credits";item:LibraryCredit};
type Listing={kind:"works";data:Page<LibraryWork>}|{kind:"credits";data:Page<LibraryCredit>}|{kind:"tracks";data:Page<Track>};
const pageSize=30;

export function MusicBrowsePanel({api,query,personId,play,onError}:{
  api:RMusicClient;query:string;personId?:string;play:(track:Track,list?:Track[])=>Promise<void>;onError:(error:unknown)=>void;
}) {
  const [open,setOpen]=useState(false);
  const [mode,setMode]=useState<Mode>(personId?"credits":"works");
  const [role,setRole]=useState<CreditRole|"">("");
  const [selected,setSelected]=useState<Selection>();
  const [page,setPage]=useState(1);
  const [listing,setListing]=useState<Listing>();
  const [error,setError]=useState("");
  useEffect(()=>{
    if(!open)return;
    const controller=new AbortController();
    setListing(undefined);
    setError("");
    const params=new URLSearchParams(query);
    params.set("limit",String(pageSize));
    params.set("offset",String((page-1)*pageSize));
    if(personId&&mode==="credits") {
      params.delete("artist_id");
      params.set("credit_id",personId);
    }
    if(role&&mode==="credits")params.set("credit_role",role);
    const suffix=()=>"?" + params.toString();
    async function load():Promise<Listing> {
      if(selected?.kind==="works")return {kind:"tracks",data:await api.request<WorkMovements>("/library/works/"+encodeURIComponent(selected.item.id)+suffix(),{signal:controller.signal})};
      if(selected?.kind==="credits"){
        params.set("credit_id",selected.item.id);
        params.set("credit_role",selected.item.role);
        return {kind:"tracks",data:await api.request<Page<Track>>("/library/tracks"+suffix(),{signal:controller.signal})};
      }
      if(mode==="works")return {kind:"works",data:await api.request<Page<LibraryWork>>("/library/works"+suffix(),{signal:controller.signal})};
      return {kind:"credits",data:await api.request<Page<LibraryCredit>>("/library/credits"+suffix(),{signal:controller.signal})};
    }
    void load().then(data=>{if(!controller.signal.aborted)setListing(data);}).catch(failure=>{
      if(!controller.signal.aborted)setError(errorMessage(failure));
    });
    return()=>controller.abort();
  },[api,open,page,query,personId,mode,role,selected]);
  const change=(next?:Selection)=>{setSelected(next);setPage(1);};
  function creditRows(items:LibraryCredit[]) {
    return items.map(item=><button type="button" key={item.id+":"+item.role}
      onClick={()=>change({kind:"credits",item})}>
      <strong>{item.name}</strong><small>{roleNames[item.role]} · {item.track_count} 首</small>
    </button>);
  }
  return <details className="music-browse" onToggle={event=>setOpen(event.currentTarget.open)}>
    <summary>{personId?"表演与幕后创作":"作品与演职员"}</summary>
    {open&&<>
      {!selected&&<SlidingTabs<Mode> label="音乐关联" items={[{id:"works",label:"作品"},{id:"credits",label:"演职员"}]}
        selected={mode} select={next=>{setMode(next);setPage(1);}}/>}
      {selected?<div className="section-heading">
        <button className="text-button" onClick={()=>change()}><ArrowLeft size={15}/> 返回{mode==="works"?"作品":"演职员"}</button>
        <strong>{selected.kind==="works"?selected.item.title:selected.item.name}</strong>
      </div>:mode==="credits"&&<label>参与角色 <select value={role} onChange={e=>{setRole(e.target.value as CreditRole|"");setPage(1);}}>
        <option value="">全部</option>{Object.entries(roleNames).map(([key,label])=><option key={key} value={key}>{label}</option>)}
      </select></label>}
      {error&&<p role="status">{error}</p>}
      {!listing&&!error&&<p className="muted">正在读取…</p>}
      {listing&&<>
        {!listing.data.items.length&&<p className="muted">{mode==="works"?"当前范围没有已标记的作品。":"当前范围没有匹配的演职员记录。"}</p>}
        {listing.kind==="works"&&<div className="music-browse-rows">{listing.data.items.map(item=>
          <button type="button" key={item.id} onClick={()=>change({kind:"works",item})}>
            <strong>{item.title}</strong><small>{item.track_count} 首</small>
          </button>)}</div>}
        {listing.kind==="credits"&&<div className="music-browse-rows">
          {(["performance","production"] as const).map(group=>{
            const credits=listing.data.items.filter(item=>item.group===group);
            return credits.length>0&&<div key={group}><h4>{group==="performance"?"表演与专辑署名":"幕后创作与制作"}</h4>{creditRows(credits)}</div>;
          })}
        </div>}
        {listing.kind==="tracks"&&<div className="music-browse-rows">{listing.data.items.map(track=>
          <button type="button" key={track.id} onClick={()=>void play(track,listing.data.items).catch(onError)}>
            <Play size={14}/><strong>{track.provider_data?.work?.movement||track.title}</strong><small><CatalogLink track={track}/></small>
          </button>)}</div>}
        <Pagination page={page} size={pageSize} total={listing.data.total} busy={false} onChange={setPage}/>
      </>}
    </>}
  </details>;
}
