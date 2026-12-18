import {useEffect,useRef,useState} from 'react';
import type {RMusicClient} from '@r-music/sdk';
import {errorMessage} from './errorRecovery';
export function CatalogScrapeSettings({api}:{api:RMusicClient}){
 const pending=useRef<AbortController|null>(null);useEffect(()=>()=>pending.current?.abort(),[api]);
 const[draft,setDraft]=useState<{catalog_scrape_enabled:boolean;catalog_scrape_concurrency:number}|null>(null),[busy,setBusy]=useState(false),[message,setMessage]=useState('');
 useEffect(()=>{const c=new AbortController();api.request<{catalog_scrape_enabled?:boolean;catalog_scrape_concurrency?:number}>('/settings',{signal:c.signal}).then(v=>{if(!c.signal.aborted)setDraft({catalog_scrape_enabled:v.catalog_scrape_enabled??false,catalog_scrape_concurrency:v.catalog_scrape_concurrency??1});}).catch(e=>{if(!c.signal.aborted)setMessage(errorMessage(e));});return()=>c.abort();},[api]);
 async function maintain(refresh: boolean){
  const abort=new AbortController();pending.current=abort;setBusy(true);
  try {
   if (refresh) {
    await api.request('/library/metadata/refresh-artists',{method:'POST',signal:abort.signal});
    if (!abort.signal.aborted) setMessage('已安排更新过期的歌手头像和简介，可在后台任务查看进度');
   } else {
    const result=await api.backfillLibraryMetadata(abort.signal);
    if (!abort.signal.aborted) setMessage(`已安排 ${result.albums_queued} 组缺失曲目资料，以及本地专辑和艺人资料检查`);
   }
  }
  catch(e){if(!abort.signal.aborted)setMessage(errorMessage(e));}
  finally{if(!abort.signal.aborted)setBusy(false);}
 }
 return <section className="settings-section"><h2>曲库资料刮削</h2><p className="fine-print">在空闲时补充本地曲目、专辑和艺术家资料。保留已有文件标签和手动设置。</p>{draft&&<form className="catalog-scrape-form" onSubmit={e=>{e.preventDefault();pending.current?.abort();const c=new AbortController();pending.current=c;setBusy(true);void api.request('/settings',{method:'PATCH',body:JSON.stringify(draft),signal:c.signal}).then(()=>{if(!c.signal.aborted)setMessage('设置已保存');}).catch(e=>{if(!c.signal.aborted)setMessage(errorMessage(e));}).finally(()=>{if(!c.signal.aborted)setBusy(false);});}}><label className="scrape-toggle"><input type="checkbox" checked={draft.catalog_scrape_enabled} onChange={e=>setDraft({...draft,catalog_scrape_enabled:e.target.checked})}/>定期检查专辑和艺术家</label><label className="scrape-concurrency">并发<input type="number" min="1" max="4" value={draft.catalog_scrape_concurrency} onChange={e=>setDraft({...draft,catalog_scrape_concurrency:Number(e.target.value)})}/></label><button disabled={busy}>保存刮削设置</button><button type="button" disabled={busy} onClick={()=>void maintain(false)}>补齐缺失资料</button><button type="button" disabled={busy} onClick={()=>void maintain(true)}>更新过期歌手资料</button></form>}{message&&<p role="status">{message}</p>}</section>;
}
