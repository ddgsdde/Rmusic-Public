import {useEffect,useState} from 'react';
import {createPortal} from 'react-dom';
import {SlidersHorizontal,X} from 'lucide-react';
import type {LibraryFacets,LibraryFocus,LibraryFocusDimension,RMusicClient,Track} from '@r-music/sdk';
import {errorMessage} from './errorRecovery';

export const sortNames:Record<string,string>={default:'默认顺序',title:'名称 A–Z',title_desc:'名称 Z–A',artist:'艺术家',album:'专辑曲序',added:'最近收录',release_new:'发行日期：新到旧',release_old:'发行日期：旧到新',duration:'时长：短到长',duration_desc:'时长：长到短',plays:'聆听次数',hot:'平台热度'};
export function CatalogSort({value,change,options,label='排序',defaultLabel}:{value:string;change:(value:string)=>void;options:string[];label?:string;defaultLabel?:string}) {
 return <label className="catalog-sort"><span>{label}</span><select aria-label={label} value={value} onChange={e=>change(e.target.value)}>{options.map(key=><option key={key} value={key}>{(key==="default"?defaultLabel:undefined)||sortNames[key]||key}</option>)}</select></label>;
}
export function releaseDate(t:Track):string {
 const p=t.provider_data as Record<string,any>|undefined;
 return p?.catalog_display?.release_date||p?.release_date||p?.provider_metadata?.background?.release_date||'';
}
export function isNewRelease(date:string,now:number):boolean {
 if(!/^\d{4}-\d{2}-\d{2}$/.test(date))return false;
 const release=Date.parse(date+'T00:00:00Z'),day=Math.floor(now/86400000)*86400000;
 return Number.isFinite(release)&&new Date(release).toISOString().slice(0,10)===date&&release<=day&&day-release<30*86400000;
}
// One hourly clock per visible page, released when navigating away. No per-row timers.
export function useReleaseClock(){const[now,setNow]=useState(Date.now);useEffect(()=>{const id=setInterval(()=>setNow(Date.now()),3600000);return()=>clearInterval(id);},[]);return now;}
export function NewMusic({date,now,album=false}:{date:string;now:number;album?:boolean}){return isNewRelease(date,now)?<span className="new-music" title={`发行于 ${date}，30天内新发行`}>{album?"新专":"新歌"}</span>:null;}
export type LibraryFilters=Record<string,string>;
export function filterQuery(value:LibraryFilters){return new URLSearchParams(Object.entries(value).filter(([,v])=>v!=='')).toString();}

const focusDimensions:Record<LibraryFocusDimension,string>={
 format:'音频格式',sample_rate:'采样率',bit_depth:'位深',year:'发行年',decade:'年代',
 platform:'来源平台',storage:'存储状态',genre:'曲风',role:'演职员角色',
};
const focusLabels:Partial<Record<LibraryFocusDimension,Record<string,string>>>={
 sample_rate:{unknown:'未知',standard:'48 kHz 及以下',double:'48–96 kHz',quad:'96–192 kHz',ultra:'192–768 kHz',dsd:'DSD'},
 bit_depth:{unknown:'未知','1':'1 bit','16':'16 bit','24':'24 bit','32':'32 bit',other:'其他'},
 platform:{local:'本地'},
 storage:{local:'目录扫描',cache:'完整缓存',online:'仅在线'},
 role:{performer:'表演',album_artist:'专辑艺术家',composer:'作曲',conductor:'指挥',lyricist:'作词',producer:'制作',engineer:'录音工程'},
};
function focusCaption(dimension:LibraryFocusDimension,value:string){
 return focusLabels[dimension]?.[value]??(dimension==='format'?value.toUpperCase():dimension==='decade'?value+' 年代':value);
}

export type UnifiedFocusConfig={
 api:RMusicClient;query:string;revision:number;value:LibraryFocus;change:(value:LibraryFocus)=>void;
};

export function LibraryFilterBar({
 value,change,grouped=false,toolbarTarget,drawerTarget,focus,
}:{
 value:LibraryFilters;change:(value:LibraryFilters)=>void;grouped?:boolean;
 toolbarTarget?:HTMLElement|null;drawerTarget?:HTMLElement|null;focus?:UnifiedFocusConfig;
}){
 const [open,setOpen]=useState(false);
 const [counts,setCounts]=useState<LibraryFacets>();
 const [focusErr,setFocusErr]=useState('');
 const [focusPending,setFocusPending]=useState(false);
 const activeFocusEntries=focus?(Object.entries(focus.value) as [LibraryFocusDimension,string][]):[];
 const activePropCount=Object.entries(value).filter(([k,v])=>k!=='sort'&&k!=='focus'&&v).length;
 const totalActiveCount=activePropCount+activeFocusEntries.length;

 useEffect(()=>{
  if(!open||!focus)return;
  const controller=new AbortController();
  const timer=setTimeout(()=>{
   setFocusPending(true);setFocusErr('');
   void focus.api.request<LibraryFacets>('/library/facets?'+focus.query,{signal:controller.signal})
    .then(result=>{if(!controller.signal.aborted)setCounts(result);})
    .catch(failure=>{if(!controller.signal.aborted){setCounts(undefined);setFocusErr(errorMessage(failure));}})
    .finally(()=>{if(!controller.signal.aborted)setFocusPending(false);});
  },120);
  return()=>{clearTimeout(timer);controller.abort();};
 },[focus?.api,focus?.query,focus?.revision,open]);

 const set=(key:string,v:string)=>change({...value,[key]:v});
 const selectFocus=(dimension:LibraryFocusDimension,option:string)=>{
  if(!focus)return;
  const next={...focus.value};
  if(option)next[dimension]=option;else delete next[dimension];
  focus.change(next);
 };
 const select=(key:string,label:string,options:string[][])=><label>{label}<select aria-label={label} value={value[key]||''} onChange={e=>set(key,e.target.value)}>{options.map(([id,name])=><option key={id} value={id}>{name}</option>)}</select></label>;
 const sortControl=<CatalogSort value={value.sort||'default'} change={v=>set('sort',v)} options={grouped?['default','title','title_desc','added','release_new','release_old','plays']:['default','title','title_desc','artist','album','added','release_new','release_old','duration','duration_desc','plays']}/>;
 const drawerContent=<div className="library-unified-drawer">
  <div className="library-filter-grid">
   {grouped&&<label>搜索曲库<input aria-label="搜索曲库" value={value.q||''} onChange={e=>set('q',e.target.value)} placeholder="关键词"/></label>}
   {!grouped&&select('album_status','专辑资料',[['','全部'],['known','已确认专辑'],['unassigned','未归属专辑']])}
   {select('format','音频格式',[['','全部格式'],...['flac','mp3','aac','alac','wav','aiff','ogg','opus','dsf','dff','unknown'].map(v=>[v,v==='unknown'?'未解析':v.toUpperCase()])])}
   {select('listening','聆听记录',[['','全部'],['unplayed','未听过'],['played','已听过']])}
   {select('playlist','播放列表',[['','全部'],['in','在我的播放列表中'],['out','不在我的播放列表中']])}
   {select('artwork','封面资料',[['','全部'],['with','已有封面地址'],['without','未提供封面']])}
   {select('min_rate','最低采样率',[['','不限'],['44100','44.1 kHz'],['48000','48 kHz'],['96000','96 kHz'],['192000','192 kHz']])}
   {select('min_depth','最低位深',[['','不限'],['16','16 bit'],['24','24 bit'],['32','32 bit']])}
   {['released_after','released_before'].map((key,i)=><label key={key}>{i?'发行截止':'发行起始'}<input aria-label={i?'发行截止':'发行起始'} type="date" value={value[key]||''} onChange={e=>set(key,e.target.value)}/></label>)}
   {['min_seconds','max_seconds'].map((key,i)=><label key={key}>{i?'最长时长（秒）':'最短时长（秒）'}<input aria-label={i?'最长时长（秒）':'最短时长（秒）'} type="number" min="0" max="86400" value={value[key]||''} onChange={e=>set(key,e.target.value)}/></label>)}
   {focus&&(Object.keys(focusDimensions) as LibraryFocusDimension[]).map(dimension=>{
    const options=counts?.facets?.[dimension]??[];
    const chosen=focus.value[dimension]??'';
    if(!options.length&&!chosen)return null;
    return <label key={`focus-${dimension}`}>{focusDimensions[dimension]}
     <select aria-label={focusDimensions[dimension]} value={chosen} onChange={e=>selectFocus(dimension,e.target.value)}>
      <option value="">全部</option>
      {chosen&&!options.some(option=>option.value===chosen)&&<option value={chosen}>{focusCaption(dimension,chosen)}</option>}
      {options.map(option=><option key={option.value} value={option.value}>{focusCaption(dimension,option.value)} · {option.count.toLocaleString()}</option>)}
     </select>
    </label>;
   })}
  </div>
  <div className="unified-filter-footer">
   {focusPending&&<small className="muted">正在读取维度分布…</small>}
   {focus&&counts?.total!==undefined&&!focusPending&&<small className="muted">当前命中 {counts.total.toLocaleString()} 首</small>}
   {focusErr&&<small role="status">{focusErr}</small>}
   <button type="button" onClick={()=>{change({});focus?.change({});}}>重置全部筛选与排序</button>
  </div>
 </div>;

 if(toolbarTarget){
  const inlineControls=<>
   {sortControl}
   <button type="button" className={`toolbar-filter-btn ${open||totalActiveCount>0?'active':''}`} aria-expanded={open} onClick={()=>setOpen(v=>!v)}>
    <SlidersHorizontal size={14}/><span>筛选{totalActiveCount?` · ${totalActiveCount}`:''}</span>
   </button>
  </>;
  const drawerBody=(open||activeFocusEntries.length>0)?<>
   {activeFocusEntries.length>0&&<div className="library-focus-chips" aria-label="生效的筛选">
    {activeFocusEntries.map(([dimension,option])=><button type="button" key={dimension} onClick={()=>selectFocus(dimension,'')} aria-label={'移除'+focusDimensions[dimension]}>{focusCaption(dimension,option)}<X size={13}/></button>)}
    <button type="button" className="text-button" onClick={()=>{change(value.sort?{sort:value.sort}:{});focus?.change({});}}>清除全部筛选</button>
   </div>}
   {open&&drawerContent}
  </>:null;
  return <>
   {createPortal(inlineControls,toolbarTarget)}
   {drawerBody&&(drawerTarget?createPortal(drawerBody,drawerTarget):drawerBody)}
  </>;
 }

 return <div className="library-query-controls">
  {sortControl}
  <details onToggle={e=>setOpen(e.currentTarget.open)}>
   <summary>筛选{totalActiveCount?` · ${totalActiveCount}`:''}</summary>
   {drawerContent}
  </details>
 </div>;
}
