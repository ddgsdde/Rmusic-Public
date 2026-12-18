import {useEffect,useRef,useState} from "react";
import {Volume2,VolumeX} from "lucide-react";
import {IconButton} from "./components";
import type {Endpoint, Zone} from "@r-music/sdk";

export function outputMute(zone?:Zone,endpoint?:Endpoint) {
 const hardware=endpoint?.output_config?.volume_control==="device"||endpoint?.output_config?.volume_control==="fixed";
 const supported=!hardware||endpoint?.capabilities.device_mute_v1===true&&endpoint.device_volume?.mute_supported===true;
 return {hardware,disabled:!zone||!supported,muted:hardware?endpoint?.device_volume?.muted===true:zone?.muted===true};
}

export function MuteButton({muted,disabled,mute}:{muted:boolean;disabled:boolean;mute:()=>void}){
 return <IconButton label={muted?"取消静音":"静音"} aria-pressed={muted} disabled={disabled} onClick={mute}>
   {muted?<VolumeX size={19}/>:<Volume2 size={19}/>}
 </IconButton>;
}

export function wheelVolume(value:number,delta:number,mode:number){return Math.max(0,Math.min(1,value-(mode===1?delta*.02:Math.max(-20,Math.min(20,delta))*.001)));}
export function VolumeControl({scope,value,muted,disabled=false,muteDisabled=disabled,label="音量",change,mute}:{scope:string;value:number;muted:boolean;disabled?:boolean;muteDisabled?:boolean;label?:string;change:(value:number)=>Promise<void>;mute:()=>void}){
 const host=useRef<HTMLDivElement>(null),[draft,setDraft]=useState<number|null>(null),latest=useRef<number|null>(null),writing=useRef(false),generation=useRef(0),current=useRef(value),send=useRef(change);
 current.current=draft??value;send.current=change;
 useEffect(()=>{generation.current++;latest.current=null;writing.current=false;setDraft(null);return()=>{generation.current++;};},[scope]);
 const submit=(next:number)=>{const level=Math.max(0,Math.min(1,next));current.current=level;setDraft(level);latest.current=level;if(writing.current)return;writing.current=true;const owner=generation.current,write=send.current;void(async()=>{try{while(owner===generation.current&&latest.current!==null){const next=latest.current;latest.current=null;await write(next);await new Promise(resolve=>setTimeout(resolve,75));}}finally{if(owner===generation.current){writing.current=false;setDraft(null);}}})().catch(()=>{});};
 const submitRef=useRef(submit);submitRef.current=submit;
 useEffect(()=>{const element=host.current;if(!element)return;const wheel=(event:WheelEvent)=>{if(disabled||event.ctrlKey||!event.deltaY)return;event.preventDefault();submitRef.current(wheelVolume(current.current,event.deltaY,event.deltaMode));};element.addEventListener("wheel",wheel,{passive:false});return()=>element.removeEventListener("wheel",wheel);},[disabled]);
 const shown=draft??value;
 return <div className="volume-control" ref={host} title={`${label} ${Math.round(shown*100)}% · 滚轮调节`}><MuteButton muted={muted} disabled={muteDisabled} mute={mute}/><input type="range" aria-label={label} min={0} max={1} step={.01} disabled={disabled} value={shown} onChange={event=>submit(Number(event.target.value))}/>{draft!==null&&<output className="volume-feedback">{Math.round(shown*100)}%</output>}</div>;
}
