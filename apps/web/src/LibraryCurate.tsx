import {useEffect, useState} from 'react';
import type {RMusicClient, Track} from '@r-music/sdk';
import {errorMessage} from './errorRecovery';
import {formatBytes} from './formatBytes';

const filters = [['incomplete','资料不全'],['missing_cover','缺封面'],['unmatched','未匹配'],['conflict','资料冲突'],['all','全部']] as const;
const fields = [['title','歌名'],['artist','艺人'],['album','专辑'],['album_artist','专辑艺人'],['disc_number','碟号'],['track_number','曲号'],['start_track_number','连续曲号起点']] as const;
type Change = {id:string;before:Record<string,string|number>;after:Record<string,string|number>};
type Review = {items:Track[];total:number};
const summary = (row:Change['after']) => `${row.title} · ${row.artist} · ${row.album} · ${row.album_artist} · 碟 ${row.disc_number} / 曲 ${row.track_number}`;
const supportsTags = (format:string) => ['flac','mp3','m4a','mp4','alac'].includes(format.toLowerCase());

export function LibraryCurate({api}:{api:RMusicClient}){
  const [open,setOpen]=useState(false), [filter,setFilter]=useState<string>('incomplete'), [offset,setOffset]=useState(0);
  const [data,setData]=useState<Review>({items:[],total:0}), [selected,setSelected]=useState<string[]>([]);
  const [draft,setDraft]=useState<Record<string,string>>({}), [preview,setPreview]=useState<Change[]|null>(null);
  const [busy,setBusy]=useState(false), [notice,setNotice]=useState(''), [error,setError]=useState(''), [revision,setRevision]=useState(0);
  useEffect(()=>{
    if(!open)return;
    const controller=new AbortController();
    setData({items:[],total:0});setError('');
    api.request<Review>(`/library/metadata/review?filter=${filter}&offset=${offset}`,{signal:controller.signal})
      .then(setData).catch(e=>{if(!controller.signal.aborted)setError(errorMessage(e));});
    return ()=>controller.abort();
  },[open,filter,offset,revision,api]);

  function changePage(next:number) {
    setOffset(next);setSelected([]);setPreview(null);
  }

  async function save(previewOnly:boolean) {
    setBusy(true);setError('');setNotice('');
    try {
      const values = Object.fromEntries(Object.entries(draft).filter(([,value])=>value.trim()).map(([key,value])=>
        [key,key.endsWith('_number')?Number(value):value.trim()]));
      const {start_track_number,...tagFields}=values;
      const result=await api.request<{items:Change[]}>('/library/metadata/review',{
        method:'POST',body:JSON.stringify({ids:selected,fields:tagFields,start_track_number,preview:previewOnly})
      });
      if(previewOnly) setPreview(result.items);
      else {
        setPreview(null);setDraft({});setSelected([]);setOffset(0);setRevision(v=>v+1);
        setNotice(`已在 Core 保存 ${result.items.length} 首曲目的资料`);
      }
    } catch(e){setError(errorMessage(e));} finally {setBusy(false);}
  }

  async function writeTags(track:Track) {
    if(!window.confirm(`将《${track.title}》在 Core 的资料、封面和可用歌词写回音频文件？`))return;
    setBusy(true);setError('');setNotice('');
    try{
      await api.request(`/library/tracks/${encodeURIComponent(track.id)}/tags/write`,{method:'POST'});
      setNotice('已加入后台任务，可在日志中查看结果。');
    } catch(e){setError(errorMessage(e));} finally {setBusy(false);}
  }

  return <details className="settings-section" onToggle={e=>setOpen(e.currentTarget.open)}>
    <summary>曲目资料校对与标签写回</summary>
    <div className="group-actions">
      <label>筛选 <select value={filter} disabled={busy} onChange={e=>{setFilter(e.target.value);changePage(0);}}>{filters.map(([id,label])=><option key={id} value={id}>{label}</option>)}</select></label>
      <button disabled={busy||!data.items.length} onClick={()=>{setSelected(selected.length===data.items.length?[]:data.items.map(t=>t.id));setPreview(null);}}>
        {selected.length===data.items.length&&selected.length?'取消全选':'全选本页'}
      </button>
    </div>
    <div className="artwork-file-list">{data.items.map(track=><div key={track.id} className="artwork-file-row">
      <label><input type="checkbox" aria-label={`选择 ${track.title}`} checked={selected.includes(track.id)} disabled={busy} onChange={e=>{
        setSelected(e.target.checked?[...selected,track.id]:selected.filter(id=>id!==track.id));setPreview(null);
      }}/><strong>{track.title}</strong><small>{track.artist} · {track.album}</small></label>
      <span>碟 {track.disc_number||'—'} / 曲 {track.track_number||'—'}</span>
      {supportsTags(track.format)&&<button disabled={busy} onClick={()=>void writeTags(track)}>写回音频标签</button>}
    </div>)}</div>
    <div className="pagination-controls">
      <button disabled={busy||offset===0} onClick={()=>changePage(offset-50)}>上一页</button>
      <span>{data.total} 首 · 已选 {selected.length} 首</span>
      <button disabled={busy||offset+50>=data.total} onClick={()=>changePage(offset+50)}>下一页</button>
    </div>
    {selected.length>0&&<>
      <p className="fine-print">留空会保留原值。连续曲号按勾选顺序填入。</p>
      <div className="group-actions">{fields.map(([key,label])=><label key={key}>{label}
        <input aria-label={label} disabled={busy} type={key.endsWith('_number')?'number':'text'} min={1} value={draft[key]??''}
          onChange={e=>{setDraft({...draft,[key]:e.target.value});setPreview(null);}}/>
      </label>)}</div>
      <button disabled={busy||!Object.values(draft).some(v=>v.trim())} onClick={()=>void save(true)}>预览校对</button>
      {preview&&<div>
        {preview.map(change=><p key={change.id}>{summary(change.before)} → {summary(change.after)}</p>)}
        <button disabled={busy} onClick={()=>void save(false)}>应用到 Core 曲库</button>
      </div>}
    </>}
    {notice&&<p role="status">{notice}</p>}{error&&<p role="alert">{error}</p>}
  </details>;
}

export function OrphanArtwork({api,onClean}:{api:RMusicClient;onClean:()=>void}) {
  const [data,setData]=useState<{items:{id:string;bytes:number}[];bytes:number}|null>(null);
  const [busy,setBusy]=useState(false), [result,setResult]=useState(''), [error,setError]=useState('');
  async function run(clean:boolean) {
    setBusy(true);setError('');
    try{
      if(clean&&data){
        const reply=await api.request<{removed:number;bytes:number;skipped:number;failed:number}>('/artwork-cache/orphans',{
          method:'POST',body:JSON.stringify({ids:data.items.map(i=>i.id)})
        });
        setResult(`已清理 ${reply.removed} 张，释放 ${formatBytes(reply.bytes)}。跳过 ${reply.skipped} 张，失败 ${reply.failed} 张。`);
        setData(null);onClean();
      } else {
        setResult('');
        setData(await api.request('/artwork-cache/orphans'));
      }
    }catch(e){setError(errorMessage(e));}finally{setBusy(false);}
  }
  return <div>
    <button disabled={busy} onClick={()=>void run(false)}>预览可清理图片</button>
    {data&&<div>
      <p role="status">{data.items.length===0?'没有可清理的孤立图片':`可清理 ${data.items.length} 张已被替换的缓存图片 · ${formatBytes(data.bytes)}`}</p>
      {data.items.length>0&&<><details><summary>查看文件与大小</summary>{data.items.map(({id,bytes})=><p key={id}>{id} · {formatBytes(bytes)}</p>)}</details>
        <button disabled={busy} onClick={()=>{if(window.confirm('清理预览中的图片？'))void run(true);}}>确认清理</button></>}
    </div>}
    {result&&<p role="status">{result}</p>}{error&&<p role="alert">{error}</p>}
  </div>;
}
