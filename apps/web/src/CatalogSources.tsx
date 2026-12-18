import {useEffect,useRef,useState} from 'react';
import type {RMusicClient} from '@r-music/sdk';
import {errorMessage} from './errorRecovery';
type Person={id:string;name:string;source:string;direct?:boolean;matching_recordings?:number;basis?:string;artist?:string};
type Links={revision:number;items:Person[];candidates:Person[]};
type OnlineMatches={artists:{id:string;name:string;source:string}[];albums:{id:string;title:string;artist:string;source:string}[]};
type Sources=Record<string,{source:string;value:string;truncated?:boolean}[]>;
const labels:Record<string,string>={description:'简介',image_url:'图片',genre:'风格',language:'语言',release_date:'发行时间',label:'唱片公司',alias:'别名',country:'地区',company:'公司',foreign_name:'外文名'};
export function CatalogSources({api,kind,id,sources={},provenance={},canEdit,changed}:{api:RMusicClient;kind:string;id:string;sources?:Sources;provenance?:Record<string,string>;canEdit:boolean;changed:()=>void}){
 const[open,setOpen]=useState(false),[query,setQuery]=useState(''),[data,setData]=useState<Links>(),[error,setError]=useState(''),[preview,setPreview]=useState<{person:Person;linked:boolean;revision:number}>(),[busy,setBusy]=useState(false),[revision,setRevision]=useState(0);const pending=useRef<AbortController|null>(null);
 const [online, setOnline] = useState<Person[]>(), [searching, setSearching] = useState(false);
 const onlineRequest = useRef<AbortController | null>(null);
 const path=`/library/catalog/${kind}/${encodeURIComponent(id)}/links`;
 useEffect(()=>{if(!open)return;const c=new AbortController();const timer=setTimeout(()=>void api.request<Links>(`${path}?q=${encodeURIComponent(query)}`,{signal:c.signal}).then(v=>{if(!c.signal.aborted){setData(v);setError('');setPreview(undefined);}}).catch(e=>{if(!c.signal.aborted)setError(errorMessage(e));}),250);return()=>{clearTimeout(timer);c.abort();};},[api,path,open,query,revision]);
 useEffect(()=>{setData(undefined);setPreview(undefined);setQuery('');setError('');setBusy(false);return()=>pending.current?.abort();},[api,path]);
 useEffect(() => {
   setOnline(undefined);
   setSearching(false);
   return () => onlineRequest.current?.abort();
 }, [api, path, query, open]);
 async function searchOnline() {
   const term = query.trim();
   if (!term) return;
   onlineRequest.current?.abort();
   const controller = new AbortController();
   onlineRequest.current = controller;
   setSearching(true);
   setError('');
   try {
     const result = await api.request<OnlineMatches>(`/search?online_only=true&q=${encodeURIComponent(term)}`, {signal: controller.signal});
     if (!controller.signal.aborted) setOnline(kind === 'artist' ? result.artists
       : result.albums.map(album => ({...album, name: album.title})));
   } catch (error) {
     if (!controller.signal.aborted) setError(errorMessage(error));
   } finally {
     if (!controller.signal.aborted) setSearching(false);
   }
 }
 const known = new Set([id, ...(data?.items ?? []).map(person => person.id), ...(data?.candidates ?? []).map(person => person.id)]);
 const onlineCandidates = online?.filter(person => !known.has(person.id)).slice(0, 20);
 async function submit(person:Person,linked:boolean,confirm=false){if(!data)return;pending.current?.abort();const c=new AbortController();pending.current=c;setBusy(true);setError('');try{await api.request(path,{method:'PUT',body:JSON.stringify({other_id:person.id,linked,expected_revision:confirm?preview!.revision:data.revision,preview_only:!confirm}),signal:c.signal});if(c.signal.aborted)return;if(confirm){setPreview(undefined);setRevision(v=>v+1);changed();}else setPreview({person,linked,revision:data.revision});}catch(e){if(!c.signal.aborted)setError(errorMessage(e));}finally{if(!c.signal.aborted)setBusy(false);}}
 return <details className="catalog-sources" onToggle={e=>setOpen(e.currentTarget.open)}><summary>资料来源与已确认关联</summary>{open&&<>
 {Object.entries(sources).map(([field,rows])=><details key={field}><summary>{labels[field]||field} · 当前采用 {provenance[field]==='manual'?'人工资料':provenance[field]||'已保存资料'}{new Set(rows.map(v=>v.value)).size>1?' · 有差异':''}</summary>{rows.map(row=><div className="source-evidence" key={row.source}><strong>{row.source}</strong>{field==='image_url'?<span>该平台提供图片</span>:<p>{row.value}{row.truncated?'…':''}</p>}</div>)}</details>)}
 {error&&<p role="alert">{error}</p>}{data?.items.map(p=><div className="catalog-link-row" key={p.id}><span>{p.name}<small> · {p.source}{p.id===id?' · 当前实体':p.basis==='shared_recordings'?' · 录音标识匹配':p.direct?' · 人工确认':' · 经已确认关联'}</small></span>{canEdit&&p.direct&&<button disabled={busy} onClick={()=>void submit(p,false)}>预览解除</button>}</div>)}
 {canEdit&&<><label>手动匹配{kind==='artist'?'歌手':'专辑'}<input value={query} maxLength={200} onChange={e=>{setQuery(e.target.value);setPreview(undefined);}} placeholder="按名称查找曲库"/></label>
 <button type="button" disabled={!query.trim() || searching || busy} onClick={() => void searchOnline()}>{searching ? '正在搜索…' : '搜索在线音源'}</button>
 {onlineCandidates?.length === 0 && <p role="status">没有新的在线候选</p>}
 {[...(data?.candidates ?? []), ...(onlineCandidates ?? [])].map(p=><div className="catalog-link-row" key={p.id}><span>{p.name}<small> · {p.source}{p.artist ? ` · ${p.artist}` : ''}{p.matching_recordings ? ` · ${p.matching_recordings} 首录音匹配` : ""}</small></span><button disabled={busy || !data} onClick={()=>void submit(p,true)}>预览关联</button></div>)}{preview&&<div className="identity-preview"><p>{preview.linked?'确认是同一'+(kind==='artist'?'艺术家':'专辑发行'):'解除关联'}：{preview.person.name} · {preview.person.source}</p><p className="fine-print">确认后合并资料展示，保留歌曲、播放列表和聆听历史。</p><button disabled={busy} onClick={()=>void submit(preview.person,preview.linked,true)}>确认{preview.linked?'关联':'解除'}</button><button disabled={busy} onClick={()=>setPreview(undefined)}>取消</button></div>}</>}
 </>}</details>;
}
