import {AnchoredPanel} from "./WorkspacePanels";
import {useEffect,useState} from "react";
import {Keyboard,Moon,X} from "lucide-react";
import {IconButton} from "./components";

export type SleepTimerMode={kind:"off"}|{kind:"end_of_track"}|{kind:"until";endsAt:number};

export function useSleepTimer(playing:boolean,trackId:string|undefined,onExpire:()=>void){
 const[timer,setTimer]=useState<SleepTimerMode>({kind:"off"});
 const[now,setNow]=useState(Date.now);
 const[lastTrack,setLastTrack]=useState(trackId);

 useEffect(()=>{
  if(timer.kind==="end_of_track"&&lastTrack&&trackId&&trackId!==lastTrack){
   setTimer({kind:"off"});
   onExpire();
  }
  setLastTrack(trackId);
 },[trackId,lastTrack,timer.kind,onExpire]);

 useEffect(()=>{
  if(timer.kind!=="until")return;
  setNow(Date.now());
  const id=setInterval(()=>{
   const t=Date.now();
   setNow(t);
   if(t>=timer.endsAt){
    setTimer({kind:"off"});
    onExpire();
   }
  },1000);
  return()=>clearInterval(id);
 },[timer,onExpire]);

 const remainingSeconds=timer.kind==="until"?Math.max(0,Math.ceil((timer.endsAt-now)/1000)):null;
 const setMinutes=(minutes:number)=>setTimer({kind:"until",endsAt:Date.now()+minutes*60*1000});
 const setEndOfTrack=()=>setTimer({kind:"end_of_track"});
 const cancel=()=>setTimer({kind:"off"});
 const label=timer.kind==="end_of_track"?"播完本首":remainingSeconds!==null?`${Math.floor(remainingSeconds/60)}:${String(remainingSeconds%60).padStart(2,"0")}`:"";
 return {timer,active:timer.kind!=="off",playing,label,setMinutes,setEndOfTrack,cancel};
}

export function SleepTimerModal({state,onClose}:{state:ReturnType<typeof useSleepTimer>;onClose:()=>void}){
 const selectedMinutes=state.timer.kind==="until"?Math.round((state.timer.endsAt-Date.now())/60000):null;
 return <AnchoredPanel title="睡眠定时" onClose={onClose}>
  <div className="sleep-timer-sheet">
   <div className="sleep-timer-status-card">
    <Moon size={18} className={state.active?"is-active":""}/>
    <div className="sleep-timer-status-copy">
     <strong>{state.active?(state.timer.kind==="end_of_track"?"已开启 · 播完当前曲目后暂停":`倒计时 ${state.label}`):"尚未开启睡眠定时"}</strong>
     <small>{state.active?"到期后将自动暂停当前音区并保留播放队列。":"选定预设时长后，到达时间将轻柔暂停当前播放。"}</small>
    </div>
   </div>
   <div className="sleep-timer-grid">
    {[15,30,45,60,90].map(minutes=><button type="button" key={minutes} className={selectedMinutes!==null&&Math.abs(selectedMinutes-minutes)<=1?"selected":""} onClick={()=>{state.setMinutes(minutes);onClose();}}><Moon size={15}/><span>{minutes} 分钟</span></button>)}
    <button type="button" onClick={()=>{state.setEndOfTrack();onClose();}} className={state.timer.kind==="end_of_track"?"selected":""}>播完当前这首</button>
   </div>
   {state.active&&<div className="sleep-timer-footer"><button type="button" className="danger-outline" onClick={()=>{state.cancel();onClose();}}><X size={15}/>关闭睡眠定时</button></div>}
  </div>
 </AnchoredPanel>;
}

export function ShortcutsModal({onClose}:{onClose:()=>void}){
 const items=[
  ["Space","播放 / 暂停"],["← / →","快退 / 快进 5 秒"],["Shift + ← / →","上一首 / 下一首"],
  ["↑ / ↓","调高 / 调低音量"],["M","静音切换"],["L","展开 / 退出播放舞台"],
  ["Q","展开 / 收起播放队列"],["⌘K / Ctrl+K","聚焦全局搜索"],["?","打开快捷键说明"],
 ];
 return <AnchoredPanel title="键盘快捷键" onClose={onClose}>
  <div className="shortcuts-list">{items.map(([key,desc])=><div key={key}><kbd>{key}</kbd><span>{desc}</span></div>)}</div>
 </AnchoredPanel>;
}

export function SleepTimerBadge({label,onClick}:{label:string;onClick:()=>void}){
 return <button type="button" className="sleep-timer-pill" onClick={onClick} aria-label="睡眠定时" title="修改睡眠定时"><Moon size={13}/><span>{label}</span></button>;
}

export function ShortcutsButton({onClick}:{onClick:()=>void}){
 return <IconButton label="快捷键说明 (?)" onClick={onClick}><Keyboard size={17}/></IconButton>;
}
