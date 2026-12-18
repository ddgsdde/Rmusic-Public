import {useEffect,useState} from "react";
import type {MergeSuggestion,MergeSuggestionAction,MergeSuggestionDetail,MergeSuggestionStatus,RMusicClient} from "@r-music/sdk";
import {Pagination} from "./Pagination";

const statuses:Record<MergeSuggestionStatus,string>={pending:"待确认",confirmed:"已合并",ignored:"已忽略"};
const actions:Record<MergeSuggestionAction,string>={confirm:"确认合并",ignore:"忽略",undo:"撤销"};

function evidenceLabel({evidence}:MergeSuggestion) {
  switch(evidence.basis){
    case "barcode":return `相同发行条码 ${evidence.identifier}`;
    case "musicbrainz-release-group":return `相同 MusicBrainz 发行组 ${evidence.identifier}`;
    case "single_performer_isrc":return `${evidence.matching_recordings} 首相同的单艺人录音（ISRC）`;
    case "release_structure_isrc":return `${evidence.matching_recordings} 首录音的 ISRC、曲序和时长匹配（两版各 ${evidence.left_tracks} / ${evidence.right_tracks} 首）`;
  }
}

export function MergeSuggestionsPanel({api,onError}:{api:RMusicClient;onError:(error:unknown)=>void}) {
  const [open,setOpen]=useState(false),[status,setStatus]=useState<MergeSuggestionStatus>("pending");
  const [page,setPage]=useState(1),[revision,refresh]=useState(0);
  const [result,setResult]=useState<{items:MergeSuggestion[];total:number}|null>(null);
  const [busy,setBusy]=useState(false),[message,setMessage]=useState("");
  const [preview,setPreview]=useState<{id:string;revision:number;members:number}|null>(null);
  const [history,setHistory]=useState<MergeSuggestionDetail|null>(null);

  useEffect(()=>{
    if(!open)return;
    const changed=()=>refresh(value=>value+1);
    window.addEventListener("rmusic-merge-suggestions-changed",changed);
    return ()=>window.removeEventListener("rmusic-merge-suggestions-changed",changed);
  },[open]);

  useEffect(()=>{
    if(!open)return;
    const controller=new AbortController();
    void api.mergeSuggestions(status,(page-1)*30,controller.signal).then(value=>{
      if(controller.signal.aborted)return;
      if(page>1&&!value.items.length)setPage(page-1);
      else setResult(value);
    }).catch(error=>{if(!controller.signal.aborted){onError(error);setMessage("合并建议加载失败");}});
    return ()=>controller.abort();
  },[api,onError,open,page,revision,status]);

  async function run(work:()=>Promise<void>) {
    setMessage("");setBusy(true);
    try{await work();}catch(error){onError(error);refresh(value=>value+1);}finally{setBusy(false);}
  }

  function decide(item:MergeSuggestion,action:MergeSuggestionAction) {
    void run(async()=>{
      await api.decideMergeSuggestion(item.id,action,item.revision);
      setPreview(null);setHistory(null);setMessage(`${actions[action]}成功`);refresh(value=>value+1);
    });
  }

  return <section className="settings-section">
    <details onToggle={event=>setOpen(event.currentTarget.open)}>
      <summary>跨源合并建议</summary>
      {open&&<>
        <div className="file-actions">
          <label>建议状态<select value={status} onChange={event=>{setStatus(event.target.value as MergeSuggestionStatus);setPage(1);setResult(null);setPreview(null);setHistory(null);}}>
            {Object.entries(statuses).map(([id,label])=><option key={id} value={id}>{label}</option>)}
          </select></label>
          <button type="button" disabled={busy} onClick={()=>void run(async()=>{await api.refreshMergeSuggestions();setMessage("后台扫描已排队");refresh(value=>value+1);})}>扫描候选</button>
          <button type="button" disabled={busy} onClick={()=>refresh(value=>value+1)}>刷新列表</button>
        </div>
        {message&&<p role="status">{message}</p>}
        {!result&&!message&&<p role="status">正在读取建议…</p>}
        {result?.items.length===0&&<p>暂无{statuses[status]}的建议</p>}
        {result?.items.map(item=><article className="merge-suggestion" key={item.id}>
          <h3>{item.left.name} · {item.right.name}</h3>
          <p>{item.kind==="album"?"专辑":"艺术家"} · {item.left.source} / {item.right.source}</p>
          <p>{evidenceLabel(item)}</p>
          <div className="file-actions">
            {item.status==="pending"?<>
              <button type="button" disabled={busy} onClick={()=>void run(async()=>{
                const {preview:value}=await api.previewMergeSuggestion(item.id,item.revision);
                setPreview({id:item.id,revision:item.revision,members:value.members?.length??0});
              })}>预览</button>
              {preview?.id===item.id&&preview.revision===item.revision&&<>
                <span>将关联 {preview.members} 个实体</span>
                <button type="button" disabled={busy} onClick={()=>decide(item,"confirm")}>确认合并</button>
              </>}
              <button type="button" disabled={busy} onClick={()=>decide(item,"ignore")}>忽略</button>
            </>:<button type="button" disabled={busy} onClick={()=>decide(item,"undo")}>撤销</button>}
            <button type="button" disabled={busy} onClick={()=>void run(async()=>setHistory(history?.suggestion.id===item.id?null:await api.mergeSuggestion(item.id)))}>操作记录</button>
          </div>
          {history?.suggestion.id===item.id&&(history.history.length?<ul>{history.history.map((entry,index)=><li key={index}>{actions[entry.action]} · {new Date(entry.created_at*1000).toLocaleString()} · {entry.user_id}</li>)}</ul>:<p>暂无操作记录</p>)}
        </article>)}
        {result&&<Pagination page={page} size={30} total={result.total} busy={busy} onChange={value=>{setPage(value);setPreview(null);setHistory(null);}}/>}
      </>}
    </details>
  </section>;
}
