import type {Endpoint,Zone} from "@r-music/sdk";
export interface GroupVolumeMember {zone_id:string;name:string;online:boolean;volume:number;muted:boolean;volume_control?:"fixed"|"device"|"software";mute_supported?:boolean;volume_supported?:boolean;volume_max?:number;delay_ms?:number;network_rtt_ms?:number|null;device_volume?:{display_unit?:string;gain_db?:number;step_count?:number;step_index?:number}|null}
export function memberLevel(member:GroupVolumeMember):string {
 if((!member.online && member.volume_control==="device") || member.volume_control==="fixed" || member.volume_supported===false)return "—";
 const hw=member.device_volume;
 if(hw?.display_unit==="db" && typeof hw.gain_db==="number")return hw.gain_db+" dB";
 if(hw?.step_count && hw.step_count>1 && typeof hw.step_index==="number")return hw.step_index+"/"+(hw.step_count-1)+" 档";
 return Math.round(member.volume*100)+"%";
}
export interface DeviceGroup {id:string;name:string;zone_id:string;endpoint_id:string;zone_ids:string[];source_zone_id:string;revision:number;phase:string;error?:string|null;job_id?:string|null;members?:GroupVolumeMember[]}
export function syncEligible(endpoint?:Endpoint):boolean {
 if(!endpoint?.online)return false;
 const agreement=endpoint.bridge_protocol;
 return agreement?.major===1&&agreement.negotiated===true&&["media_pull","pcm_pull"].includes(agreement.transport)&&agreement.group===true
   &&!["android","ios","browser","group"].includes(endpoint.kind)&&!["android","ios"].includes(String(endpoint.capabilities.platform||""));
}
export function presentedZones(zones:Zone[],endpoints:Endpoint[]):Zone[]{
 const held=new Set(endpoints.filter(e=>e.kind==="group").flatMap(e=>e.group?.zone_ids||[]));
 return zones.filter(z=>!held.has(z.id));
}
