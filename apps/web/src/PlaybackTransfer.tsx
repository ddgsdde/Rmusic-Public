import {AnchoredPanel} from "./WorkspacePanels";
import {useEffect,useState} from "react";
import {ArrowRightLeft,Speaker} from "lucide-react";
import {ApiError,type Endpoint,type RMusicClient,type Zone} from "@r-music/sdk";
import {formatTime} from "./lyrics";
import {outputLabel} from "./outputLabels";
import {presentedZones} from "./deviceGroupModel";

export function zoneHasTransferablePlayback(zone:Zone|undefined):boolean{
 return !!zone&&((zone.queue_length??zone.queue?.length??0)>0||!!zone.track||!!zone.preparing);
}

export function outputSpec(endpoint?:Endpoint) {
 const path=endpoint?.playback?.signal_path;
 const mix=endpoint?.capabilities?.mix_rate;
 const max=endpoint?.output_config?.max_sample_rate??endpoint?.capabilities?.max_sample_rate??endpoint?.capabilities?.max_rate;
 const rate=path?.sample_rate? `${path.sample_rate/1000} kHz`
  :typeof mix==="number"&&mix>0?`混音 ${mix/1000} kHz`
  :typeof max==="number"&&max>0?`最高 ${max/1000} kHz`:"";
 const bits=path?.bit_depth??endpoint?.output_config?.max_bit_depth;
 return [path?.output||endpoint?.kind?.toUpperCase(),rate,bits?`${bits} bit`:""].filter(Boolean).join(" · ");
}

export function TransferPreparation({zones,retry,disabled,checking=false}:{zones:(Zone|undefined)[];retry?:()=>void;disabled?:boolean;checking?:boolean}) {
 const waiting=zones.filter(zone=>zone?.preparing);
 return <div className="transfer-preparation" role="status">
  <strong>{waiting.length||checking?"设备正在下载准备歌曲":"设备准备状态已更新"}</strong>
  {waiting.map(zone=>{
   const prep=zone!.preparing!;
   return <div key={zone!.id}><span>{zone!.name} · {prep.title}</span>
    {prep.total_bytes&&prep.total_bytes>0?<progress aria-label={`${zone!.name} 下载进度`} max={prep.total_bytes} value={Math.min(prep.downloaded_bytes,prep.total_bytes)}/>:null}
   </div>;
  })}
  {!waiting.length&&!checking&&<small>设备正在下载准备歌曲时，播放流转会暂缓。准备就绪后可以重试。</small>}
  {retry&&<button type="button" className="primary" disabled={disabled||waiting.length>0} onClick={retry}>重试流转</button>}
 </div>;
}

export function useZoneTransfer(api:RMusicClient,done:(id:string)=>void,refresh?:()=>Promise<unknown>) {
 const [busy,setBusy]=useState(false),[error,setError]=useState(""),[blocked,setBlocked]=useState<{source:string;target:string}>();
 const reset=()=>{setError("");setBlocked(undefined);};
 async function move(origin:Zone,target:Zone){
  if(busy)return;
  reset();
  const pair={source:origin.id,target:target.id};
  if(origin.preparing||target.preparing){setBlocked(pair);return;}
  setBusy(true);
  try{
   const result=await api.post<{target:Zone}>(`/zones/${encodeURIComponent(origin.id)}/transfer`,{target_zone_id:target.id,expected_playback_id:origin.playback_id??null});
   done(result.target.id);
  }catch(error){
   if(error instanceof ApiError&&error.code==="transfer_preparing"){
    setBlocked(pair);
    await refresh?.().catch(()=>{});
   }else setError(error instanceof Error?error.message:"流转失败，原设备继续保留");
  }finally{setBusy(false);}
 }
 return {busy,error,blocked,move,reset};
}

export function PlaybackTransfer({api,zones,endpoints,selected,labels={},onTransferred,refresh}:{api:RMusicClient;zones:Zone[];endpoints:Endpoint[];selected:string;labels?:Record<string,string>;onTransferred:(id:string)=>void;refresh?:()=>Promise<unknown>}){
 const[open,setOpen]=useState(false),[source,setSource]=useState(selected),[target,setTarget]=useState("");
 const {busy,error,blocked,move,reset}=useZoneTransfer(api,id=>{onTransferred(id);setOpen(false);},refresh);
 const all=presentedZones(zones,endpoints);
 const transferable=all.filter(z=>endpoints.some(e=>e.id===z.endpoint_id&&e.online&&e.capabilities?.native_client_v1!==true));
 const sources=transferable.filter(zoneHasTransferablePlayback);
 const effectiveSource=sources.some(z=>z.id===source)?source:(sources.find(z=>z.id===selected)?.id||sources[0]?.id||"");
 useEffect(()=>{
  if(open){setSource(sources.find(z=>z.id===selected)?.id||sources[0]?.id||selected);setTarget("");reset();}
 },[open,selected]);
 const origin=transferable.find(z=>z.id===effectiveSource),destination=transferable.find(z=>z.id===target);
 const online=(z:Zone)=>endpoints.find(e=>e.id===z.endpoint_id)?.online===true;
 const nameOf=(z:Zone)=>outputLabel(z,endpoints.find(e=>e.id===z.endpoint_id),labels)||z.name;
 return <><button className="transfer-trigger" onClick={()=>setOpen(true)} disabled={!sources.length}><ArrowRightLeft size={16}/>播放流转</button>
 {open&&<AnchoredPanel title="播放流转" onClose={()=>!busy&&setOpen(false)}><div className="playback-transfer-dialog">
  <p className="muted">将播放队列与进度迁移到另一台在线设备，原设备在目标就绪后停止。</p>
  <label>来源设备<select aria-label="流转来源设备" value={effectiveSource} disabled={busy} onChange={e=>{setSource(e.target.value);setTarget("");reset();}}><option value="">选择来源</option>{sources.map(z=><option key={z.id} value={z.id}>{nameOf(z)} · {z.track?.title||"已保存队列"}</option>)}</select></label>
  <label>目标设备<select aria-label="流转目标设备" value={target} disabled={busy} onChange={e=>{setTarget(e.target.value);reset();}}><option value="">选择目标</option>{transferable.filter(z=>z.id!==origin?.id&&z.endpoint_id!==origin?.endpoint_id).map(z=><option key={z.id} value={z.id} disabled={!online(z)}>{nameOf(z)}{online(z)?(outputSpec(endpoints.find(e=>e.id===z.endpoint_id))?` · ${outputSpec(endpoints.find(e=>e.id===z.endpoint_id))}`:""):" · 离线"}</option>)}</select></label>
  {origin&&<div className="transfer-preview"><Speaker size={15}/><span>将流转「{origin.track?.title||"播放队列"}」 · {formatTime(origin.position)} / {formatTime(origin.track?.duration||0)}（{origin.queue_length??origin.queue?.length??0} 首）</span></div>}
  {error&&<p className="form-error" role="alert">{error}</p>}
  {(blocked||origin?.preparing||destination?.preparing)&&<TransferPreparation zones={[origin,destination]} checking={busy&&!!blocked}/>}
  <div className="group-actions"><button disabled={busy} onClick={()=>setOpen(false)}>取消</button><button className="primary" disabled={busy||!origin||!destination||!online(destination)||!!origin.preparing||!!destination.preparing} onClick={()=>{if(origin&&destination)void move(origin,destination);}}>{busy?"正在准备目标设备…":blocked?"重试流转":"立即流转"}</button></div>
 </div></AnchoredPanel>}</>;
}
