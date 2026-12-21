import {useEffect,useState} from "react";
import {SlidersHorizontal} from "lucide-react";
import type {RMusicClient} from "@r-music/sdk";
import {QuickSettings} from "./WorkspacePanels";
import {VolumeControl} from "./VolumeControl";
import {presentationVisible} from "./presentationVisibility";
import {memberLevel,type DeviceGroup,type GroupVolumeMember} from "./deviceGroupModel";

type Props={api:RMusicClient;group:DeviceGroup;member:GroupVolumeMember;accept:(member:GroupVolumeMember)=>void;onError:(error:unknown)=>void};
export function MemberControl({api,group,member,accept,onError}:Props){
 const [draft,setDraft]=useState<string>(),[saving,setSaving]=useState(false);
 const saved=member.delay_ms??0;
 const delay=Number(draft??saved);
 const path=`/device-groups/${encodeURIComponent(group.id)}/members/${encodeURIComponent(member.zone_id)}`;
 const locked=member.volume_control==="fixed"||(!member.online&&member.volume_control==="device");
 async function patch(kind:"delay"|"volume",fields:Record<string,number|boolean>){
  try{
   const updated=await api.patch<GroupVolumeMember>(path+"/"+kind,fields);
   accept(updated);
   if(kind==="delay")setDraft(undefined);
  }catch(error){onError(error);}
 }
 return <div className="device-group-member">
  <span><SlidersHorizontal size={14}/>{member.name}<small>{!member.online?"离线":member.volume_control==="device"?"硬件":member.volume_control==="fixed"?"固定":"软件"}</small></span>
  <VolumeControl scope={path} value={member.volume} disabled={locked||member.volume_supported===false} muteDisabled={locked||member.mute_supported===false} muted={member.muted} label={member.name+" 音量"} change={volume=>patch("volume",{volume:Math.min(volume,member.volume_max??1)})} mute={()=>void patch("volume",{muted:!member.muted})}/>
  <output>{memberLevel(member)}</output>
  {member.delay_ms!=null&&<form className="member-time" onSubmit={event=>{
   event.preventDefault();
   if(saving||draft===""||delay===saved||!Number.isInteger(delay)||Math.abs(delay)>500)return;
   setSaving(true);void patch("delay",{delay_ms:delay}).finally(()=>setSaving(false));
  }}>
   <small>网络往返 {member.network_rtt_ms==null?"—":member.network_rtt_ms+" ms"}</small>
   <label title="负值提前，正值延后，下次起播生效">校正 <input aria-label={member.name+" 延迟校正"} type="number" min={-500} max={500} step={1} required value={draft??saved} disabled={saving} onChange={e=>setDraft(e.target.value)}/> ms</label>
   <button type="submit" disabled={saving||draft===""||delay===saved}>保存</button>
  </form>}
 </div>;
}
export function GroupOutputButton({api,id,onError}:{api:RMusicClient;id:string;onError:(error:unknown)=>void}){
 const [open,setOpen]=useState(false),[group,setGroup]=useState<DeviceGroup>();
 useEffect(()=>{
  if(!open)return;
  let done=false;
  const refresh=()=>{if(presentationVisible())void api.request<{items:DeviceGroup[]}>("/device-groups").then(v=>{
   if(!done)setGroup(v.items.find(g=>g.zone_id===id));
  }).catch(e=>{if(!done)onError(e);});};
  refresh();const timer=setInterval(refresh,10000);
  return()=>{done=true;clearInterval(timer);};
 },[open,id,api]);
 return <><button type="button" className="icon-button" aria-label="各设备音量与延迟" onClick={()=>setOpen(true)}><SlidersHorizontal size={18}/></button>
 {open&&<QuickSettings title="各设备音量与延迟" onClose={()=>setOpen(false)}>
  {group?.zone_id===id&&<div className="device-group-members">{group.members?.map(m=><MemberControl key={m.zone_id} api={api} group={group} member={m} onError={onError}
   accept={next=>setGroup(g=>g&&({...g,members:g.members?.map(item=>item.zone_id===next.zone_id?next:item)}))}/>)}</div>}
  <small>负值提前，正值延后。下次起播生效。</small>
 </QuickSettings>}</>;
}
