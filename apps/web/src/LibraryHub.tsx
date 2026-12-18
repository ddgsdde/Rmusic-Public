import {useEffect,useState,type ReactNode} from "react";
import {SlidingTabs} from "./studio/SlidingTabs";
import {ArrowLeft,Folder} from "lucide-react";
import type {LibraryFolder,LibraryStorage,RMusicClient,Track} from "@r-music/sdk";
import {FileManager,FileBin} from "./FileManager";
import {Pagination,usePaging} from "./Pagination";
import {BackgroundTasks} from "./BackgroundTasks";
import {CacheRepair} from "./CacheRepair";
import {Empty} from "./components";

export function LibraryFolders({api,storage,revision,openTracks,onError}:{
 api:RMusicClient;storage:LibraryStorage;revision:number;openTracks:(folder:string)=>ReactNode;onError:(error:unknown)=>void;
}){
 const [history,setHistory]=useState<string[]>([]),[items,setItems]=useState<LibraryFolder[]>([]);
 const folder=history.at(-1)??"";
 const paging=usePaging("rmusic.folder.page:"+JSON.stringify([api.baseUrl,storage,folder]));
 const [total,setTotal]=useState(0),[busy,setBusy]=useState(false);
 useEffect(()=>{
  const controller=new AbortController(),{signal}=controller;
  setBusy(true);
  api.libraryFolders({storage,folder,limit:paging.size,offset:(paging.page-1)*paging.size},signal)
   .then(value=>{if(!signal.aborted){setItems(value.items);setTotal(value.total);}})
   .catch(error=>{if(!signal.aborted)onError(error);})
   .finally(()=>{if(!signal.aborted)setBusy(false);});
  return()=>controller.abort();
 },[api,storage,folder,revision,paging.page,paging.size,onError]);
 return <section className="library-folders-workspace">
  {folder&&<div className="subpage-header library-location"><div className="subpage-header-left"><button className="subpage-back-btn" onClick={()=>setHistory(old=>old.slice(0,-1))}><ArrowLeft size={16}/><span>返回上一级</span></button><span className="subpage-path">{folder}</span></div></div>}
  <div className="library-folders" aria-busy={busy}>{items.map(item=><button key={item.path}
   onClick={()=>setHistory(old=>[...old,item.path])}><Folder size={22}/><span>{item.name}<small>{item.track_count} 首</small></span></button>)}</div>
  {!items.length&&!folder&&!busy&&<p className="muted">暂无本地文件夹。</p>}
  {total>paging.size&&<Pagination page={paging.page} size={paging.size} total={total} busy={busy} onChange={paging.change}/>}
  {folder&&openTracks(folder)}
 </section>;
}

export function LibraryManagement({external=false,api,revision,play,enqueue,onError,showDetails,openOffline,openCache,goSettings,canManage=true}:{
 external?:boolean;api:RMusicClient;revision:number;play:(track:Track,list?:Track[])=>Promise<void>;
 enqueue:(track:Track)=>Promise<void>;onError:(error:unknown)=>void;showDetails:(track:Track)=>void;
 openOffline?:()=>void;openCache?:()=>void;goSettings:()=>void;canManage?:boolean;
}){
 const [storage,setStorage]=useState<"local"|"cache">("local"),[view,setView]=useState("files"),[query,setQuery]=useState("");
 if(external)return <Empty headline="此账号可浏览曲库" description="文件整理、扫描和缓存修复由 Core 管理员操作。"/>;
 return <div className="library-management">
  <SlidingTabs label="库管理栏目" selected={view} select={setView} items={[{id:"files",label:"文件整理"},{id:"maintenance",label:"扫描与缓存"},{id:"bin",label:"回收站"}]}/>
  {view==="files"&&<>
   <div className="source-tabs">{(["local","cache"] as const).map(id=><button key={id} className={storage===id?"selected":""}
    onClick={()=>{setStorage(id);setQuery("");}}>{id==="local"?"本地目录":"流媒体缓存"}</button>)}</div>
   <label className="library-manage-search">搜索文件<input value={query} onChange={event=>setQuery(event.target.value)} placeholder="歌曲或艺术家"/></label>
   <FileManager api={api} play={play} enqueue={enqueue} query={query} storage={storage} folder="" album="" artist="" revision={revision} onError={onError} showDetails={showDetails}/>
  </>}
  {view==="maintenance"&&<>
   <LibraryMaintenance api={api} revision={revision} canManage={canManage} onError={onError} goSettings={goSettings}/>
   <div className="list-actions">{openOffline&&<button className="text-button" onClick={openOffline}>本机离线文件</button>}{canManage&&openCache&&<button className="text-button" onClick={openCache}>管理服务端缓存</button>}</div>
   <CacheRepair api={api} onError={onError}/><BackgroundTasks api={api} onError={onError}/>
  </>}
  {view==="bin"&&<FileBin api={api} onError={onError} revision={revision}/>}
 </div>;
}


function LibraryMaintenance({api,revision,canManage,onError,goSettings}:{api:RMusicClient;revision:number;canManage:boolean;onError:(error:unknown)=>void;goSettings:()=>void}) {
 const [roots,setRoots]=useState<{id:string;path:string}[]>([]),[space,setSpace]=useState<{used_bytes:number;limit_bytes:number}>();
 const [limit,setLimit]=useState(""),[notice,setNotice]=useState(""),[busy,setBusy]=useState(false),[reload,setReload]=useState(0);
 useEffect(()=>{
  const controller=new AbortController(),{signal}=controller;
  void Promise.all([api.request<{items:{id:string;path:string}[]}>("/library/roots",{signal}),api.request<{used_bytes:number;limit_bytes:number}>("/cache?limit=1",{signal})])
   .then(([dirs,cache])=>{if(!signal.aborted){setRoots(dirs.items);setSpace(cache);}})
   .catch(error=>{if(!signal.aborted)onError(error);});
  return()=>controller.abort();
 },[api,revision,reload,onError]);
 const gib=1024**3;
 async function perform(request:()=>Promise<unknown>,message:string) {
  setBusy(true);
  try{await request();setNotice(message);setReload(count=>count+1);}
  catch(error){onError(error);}
  finally{setBusy(false);}
 }
 return <div className="library-maintenance-grid">
  <section><h2>扫描目录</h2>{roots.map(root=><p className="library-root-path" key={root.id}>{root.path}</p>)}
   {!roots.length&&<p className="muted">尚未配置目录</p>}
   {canManage&&<div className="editorial-album-actions"><button className="primary" disabled={busy||!roots.length} onClick={()=>void perform(()=>api.post("/library/scan",{}),"已提交扫描")}>立即扫描</button><button onClick={goSettings}>编辑目录</button></div>}
  </section>
  <section><h2>缓存容量</h2>{space&&<><p>{(space.used_bytes/gib).toFixed(2)} / {(space.limit_bytes/gib).toFixed(2)} GiB</p>
   <progress aria-label="缓存容量" max={Math.max(1,space.limit_bytes)} value={space.used_bytes}/>
   {canManage&&<form onSubmit={event=>{event.preventDefault();void perform(()=>api.patch("/cache",{limit_bytes:Math.round(Number(limit)*gib)}),"缓存容量已保存").then(()=>setLimit(""));}}>
     <label>上限（GiB）<input type="number" min="0" step="0.1" required placeholder={String(space.limit_bytes/gib)} value={limit} onChange={event=>setLimit(event.target.value)}/></label>
     <button disabled={busy||limit===""}>保存</button>
   </form>}
  </>}</section>
  {notice&&<p role="status">{notice}</p>}
 </div>;
}
