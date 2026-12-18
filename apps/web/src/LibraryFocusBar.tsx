import {useEffect,useState} from "react";
import type {LibraryFacets,LibraryFocus,LibraryFocusDimension,RMusicClient} from "@r-music/sdk";
import {X} from "lucide-react";
import {errorMessage} from "./errorRecovery";

const dimensions:Record<LibraryFocusDimension,string> = {
  format:"音频格式",sample_rate:"采样率",bit_depth:"位深",year:"发行年",decade:"年代",
  platform:"来源平台",storage:"存储状态",genre:"曲风",role:"演职员角色",
};
const labels:Partial<Record<LibraryFocusDimension,Record<string,string>>> = {
  sample_rate:{unknown:"未知",standard:"48 kHz 及以下",double:"48–96 kHz",quad:"96–192 kHz",ultra:"192–768 kHz",dsd:"DSD"},
  bit_depth:{unknown:"未知","1":"1 bit","16":"16 bit","24":"24 bit","32":"32 bit",other:"其他"},
  platform:{local:"本地"},
  storage:{local:"目录扫描",cache:"完整缓存",online:"仅在线"},
  role:{performer:"表演",album_artist:"专辑艺术家",composer:"作曲",conductor:"指挥",lyricist:"作词",producer:"制作",engineer:"录音工程"},
};

function caption(dimension:LibraryFocusDimension,value:string) {
  return labels[dimension]?.[value] ?? (dimension==="format"?value.toUpperCase():dimension==="decade"?value+" 年代":value);
}

export function focusSelection(raw?:string):LibraryFocus {
  if(!raw)return {};
  try {return JSON.parse(raw) as LibraryFocus;} catch {return {};}
}

export function LibraryFocusBar({api,query,revision,value,change}:{
  api:RMusicClient;query:string;revision:number;value:LibraryFocus;change:(value:LibraryFocus)=>void;
}) {
  const [open,setOpen]=useState(false);
  const [counts,setCounts]=useState<LibraryFacets>();
  const [error,setError]=useState("");
  const [pending,setPending]=useState(false);
  useEffect(()=>{
    if(!open)return;
    const controller=new AbortController();
    const timer=setTimeout(()=>{
      setPending(true);
      setError("");
      void api.request<LibraryFacets>("/library/facets?"+query,{signal:controller.signal})
        .then(result=>{if(!controller.signal.aborted)setCounts(result);})
        .catch(failure=>{if(!controller.signal.aborted){setCounts(undefined);setError(errorMessage(failure));}})
        .finally(()=>{if(!controller.signal.aborted)setPending(false);});
    },120);
    return()=>{clearTimeout(timer);controller.abort();};
  },[api,query,revision,open]);
  function select(dimension:LibraryFocusDimension,option:string) {
    const next={...value};
    if(option)next[dimension]=option;
    else delete next[dimension];
    change(next);
  }
  const entries=Object.entries(value) as [LibraryFocusDimension,string][];
  return <div className="library-focus">
    {entries.length>0&&<div className="library-focus-chips" aria-label="生效的 Focus 筛选">
      {entries.map(([dimension,option])=><button key={dimension} onClick={()=>select(dimension,"")}
        aria-label={"移除"+dimensions[dimension]}>{caption(dimension,option)}<X size={13}/></button>)}
      <button className="text-button" onClick={()=>change({})}>清除 Focus</button>
    </div>}
    <details onToggle={e=>setOpen(e.currentTarget.open)}>
      <summary>Focus 筛选 {counts&&!pending&&open&&<small>· {counts.total.toLocaleString()} 首</small>}</summary>
      {open&&<div className="library-focus-grid" aria-busy={pending}>
        {error&&<span role="status">{error}</span>}
        {!counts&&!error&&<span role="status">正在读取分面…</span>}
        {(Object.keys(dimensions) as LibraryFocusDimension[]).map(dimension=>{
          const options=counts?.facets[dimension]??[];
          const selected=value[dimension]??"";
          if(!options.length&&!selected)return null;
          return <label key={dimension}>{dimensions[dimension]}
            <select value={selected} onChange={e=>select(dimension,e.target.value)}>
              <option value="">全部</option>
              {selected&&!options.some(option=>option.value===selected)&&<option value={selected}>{caption(dimension,selected)}</option>}
              {options.map(option=><option key={option.value} value={option.value}>
                {caption(dimension,option.value)} · {option.count.toLocaleString()}
              </option>)}
            </select>
          </label>;
        })}
      </div>}
    </details>
  </div>;
}
