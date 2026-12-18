import {AnchoredPanel} from "./WorkspacePanels";
import {useEffect,useState} from "react";
import {outputLabel,zoneDisplayName} from "./outputLabels";
import {ArrowRightLeft,Check,Speaker,Users,Layers3} from "lucide-react";
import type {Endpoint,OutputGroup,RMusicClient,Zone} from "@r-music/sdk";
import {presentedZones,syncEligible} from "./deviceGroupModel";
import {outputSpec,TransferPreparation,useZoneTransfer,zoneHasTransferablePlayback} from "./PlaybackTransfer";
import {formatTime} from "./lyrics";

type Props={labels?:Record<string,string>;api:RMusicClient;zones:Zone[];endpoints:Endpoint[];selected:string;
 definitions:boolean;groupSupported?:boolean;familySync?:boolean;compact?:boolean;position?:number;initialMode?:"select"|"transfer";
 onSelect:(id:string)=>void;onGroup:(ids:string[],name?:string)=>void;onTransferred?:(id:string)=>void;
 onManage:()=>void;close:()=>void;refresh?:()=>Promise<unknown>};

export function ZonePicker({labels={},api,zones,endpoints,selected,definitions,groupSupported=definitions,familySync=true,compact=false,position,initialMode="select",onSelect,onGroup,onTransferred,onManage,close,refresh}:Props) {
 const targets=presentedZones(zones,endpoints).map(zone=>({zone,endpoint:endpoints.find(item=>item.id===zone.endpoint_id)}))
  .filter(({endpoint})=>familySync||endpoint?.kind!=="group");
 const acceptsTransfer=(e?:Endpoint)=>e?.online===true&&e.capabilities?.native_client_v1!==true&&e.capabilities?.playback_instance!==false;
 const online=targets.filter(target=>target.endpoint?.online===true).sort((a,b)=>Number(b.zone.id===selected)-Number(a.zone.id===selected));
 const activeZone=online.find(t=>t.zone.id===selected);
 const transferTargets=online.filter(t=>t.zone.id!==selected&&t.zone.endpoint_id!==activeZone?.zone.endpoint_id&&acceptsTransfer(t.endpoint));
 const canTransfer=zoneHasTransferablePlayback(activeZone?.zone)&&activeZone?.endpoint?.capabilities?.native_client_v1!==true&&transferTargets.length>0;
 const [mode,setMode]=useState<"select"|"transfer">(initialMode==="transfer"&&canTransfer?"transfer":"select");
 const {busy,error,blocked,move,reset}=useZoneTransfer(api,id=>{(onTransferred||onSelect)(id);close();},refresh);
 const [saved,setSaved]=useState<OutputGroup[]>([]);
 useEffect(()=>{
  setSaved([]);
  if(!familySync||!definitions)return;
  const abort=new AbortController();
  void api.listOutputGroups(abort.signal).then(result=>{if(!abort.signal.aborted)setSaved(result.items);}).catch(()=>{});
  return()=>abort.abort();
 },[api,familySync,definitions]);
 const retryTarget=blocked&&transferTargets.find(t=>t.zone.id===blocked.target);
 const retrySource=activeZone?.zone.id===blocked?.source?activeZone?.zone:undefined;
 const groupCandidates=familySync&&groupSupported?online.filter(t=>syncEligible(t.endpoint)):[];
 const createIDs=groupCandidates.filter((t,index)=>groupCandidates.findIndex(other=>other.zone.endpoint_id===t.zone.endpoint_id)===index).slice(0,2).map(t=>t.zone.id);
 const groups=online.filter(t=>t.endpoint?.kind==="group");
 const row=({zone,endpoint}:typeof targets[number])=>{
  const active=zone.id===selected,preparing=zone.preparing;
  const status=preparing?`正在下载准备 ${preparing.title}`:zone.status==="playing"?"正在播放":active&&compact?"当前设备":"在线";
  const disabled=busy||(mode==="transfer"&&(active||!!preparing||!!activeZone?.zone.preparing));
  const spec=outputSpec(endpoint);
  return <button key={zone.id} aria-pressed={mode==="select"&&active} disabled={disabled} onClick={()=>{if(mode==="transfer"&&activeZone)void move(activeZone.zone,zone);else onSelect(zone.id);}}>
   {endpoint?.kind==="group"?<Layers3 size={20}/>:<Speaker size={20}/>}
   <span><strong>{outputLabel(zone,endpoint,labels)}</strong><small>{compact?status:`${zoneDisplayName(zone)} · ${status}`}</small>{spec&&<small>{spec}</small>}</span>
   {mode==="transfer"&&!disabled?<span className="zone-transfer-pill"><ArrowRightLeft size={14}/>流转到此</span>:active&&<Check size={18}/>}
  </button>;
 };
 return <AnchoredPanel title={mode==="transfer"?"将当前播放流转到":"选择播放设备"} onClose={()=>{if(!busy)close();}}>
  {(canTransfer||mode==="transfer")&&<div className="zone-picker-modes" role="tablist" aria-label="设备操作模式">
   <button type="button" role="tab" aria-selected={mode==="select"} className={mode==="select"?"selected":""} disabled={busy} onClick={()=>{reset();setMode("select");}}>切换设备</button>
   <button type="button" role="tab" aria-selected={mode==="transfer"} className={mode==="transfer"?"selected":""} disabled={busy||!canTransfer} onClick={()=>{reset();setMode("transfer");}}><ArrowRightLeft size={14}/>播放流转</button>
  </div>}
  {mode==="transfer"&&activeZone&&<div className="zone-picker-transfer-hint">
   <small>{outputLabel(activeZone.zone,activeZone.endpoint,labels)}</small>
   <strong>{activeZone.zone.track?.title||activeZone.zone.preparing?.title||"当前队列"}</strong>
   {activeZone.zone.track&&<span>{formatTime(position??activeZone.zone.position)} / {formatTime(activeZone.zone.track.duration)}</span>}
  </div>}
  {mode==="transfer"&&blocked&&<TransferPreparation zones={[retrySource,zones.find(z=>z.id===blocked.target)]}
   checking={busy} disabled={busy||!retrySource||!retryTarget||!zoneHasTransferablePlayback(retrySource)}
   retry={()=>{if(retrySource&&retryTarget)void move(retrySource,retryTarget.zone);}}/>}
  {mode==="transfer"&&!blocked&&activeZone?.zone.preparing&&<TransferPreparation zones={[activeZone.zone]}/>}
  {error&&<p className="form-error" role="alert">{error}</p>}
  <div className={`zone-picker-list${compact?" zone-picker-compact":""}`}>
   {(mode==="transfer"?transferTargets:online).map(row)}
   {mode==="transfer"&&!transferTargets.length&&<p className="muted">暂无可接收流转的其他在线设备</p>}
   {mode==="select"&&!online.length&&<p className="muted">暂无在线播放设备</p>}
  </div>
  {familySync&&<div className="zone-picker-groups">
   <button disabled={busy} onClick={onManage}><Users size={18}/>管理设备组合</button>
   {groupSupported&&createIDs.length>=2&&<button disabled={busy} onClick={()=>onGroup(createIDs)}>新建同步组合</button>}
   {mode==="select"&&groups.filter(t=>t.zone.id!==selected).map(({zone})=><button key={zone.id} disabled={busy} onClick={()=>onSelect(zone.id)}>切换至同步组合 · {zoneDisplayName(zone)}</button>)}
   {groupSupported&&saved.filter(group=>!groups.some(t=>{
    const members=t.endpoint?.group?.zone_ids;
    return members?.length===group.zone_ids.length&&group.zone_ids.every(id=>members.includes(id));
   })).map(group=>{
    const ready=group.zone_ids.every(id=>groupCandidates.some(t=>t.zone.id===id));
    return <button key={group.id} disabled={busy} onClick={()=>ready?onGroup(group.zone_ids,group.name):onManage()}>
     {ready?"使用同步组合":"查看同步组合"} · {group.name}
    </button>;
   })}
  </div>}
 </AnchoredPanel>;
}
