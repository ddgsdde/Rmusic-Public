import {useEffect,useState} from "react";
import {LoaderCircle,Pause,Play} from "lucide-react";

export function PlaybackButton({playing,waiting,resumeRequired=false,busy,disabled,command}:{
 playing:boolean;waiting:boolean;busy:boolean;disabled:boolean;
 resumeRequired?:boolean;
 command:(action:"play"|"pause")=>Promise<void>;
}) {
 const buffering=waiting&&!resumeRequired;
 const [showWaiting,setShowWaiting]=useState(false);
 useEffect(()=>{
  if(!buffering){setShowWaiting(false);return;}
  const timer=setTimeout(()=>setShowWaiting(true),200);
  return()=>clearTimeout(timer);
 },[buffering]);

 return <button type="button" className="play-button"
  aria-label={resumeRequired?"继续播放":buffering?"正在等待设备播放，点击暂停":playing?"暂停":"播放"}
  aria-busy={busy||buffering}
  data-command-pending={busy&&!disabled||undefined}
  disabled={disabled||busy}
  onClick={()=>void command(!resumeRequired&&(playing||buffering)?"pause":"play")}>
  {buffering&&showWaiting?<LoaderCircle className="spin"/>:playing&&!resumeRequired?<Pause fill="currentColor"/>:<Play fill="currentColor"/>}
 </button>;
}
