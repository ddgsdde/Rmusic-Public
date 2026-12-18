import {useEffect,useRef,useState} from "react";
import type {AudioInfo,RMusicClient,Zone} from "@r-music/sdk";
import type {NativePlayback} from "../native";
import {PcmSequence,pcmSequenceKey,type SequenceView,type ResumePoint} from "./pcm-sequence";
import {PcmGraph} from "./pcm-graph";
import {recoverPcm} from "./pcm-recovery";
import {isPcmReload} from "./pcm-journal";
import {browserClockCandidates,openBrowserClock} from "./pcm-clock";
import {ApiError} from "@r-music/sdk";

export function browserPcmAvailable(){return window.isSecureContext&&typeof AudioContext!=="undefined"&&typeof AudioWorkletNode!=="undefined";}
export function usePcmAudio(api:RMusicClient,zone:Zone|undefined,enabled:boolean,report:(message:string)=>void,adopt:(zone:Zone)=>void,durable=false){
  const context=useRef<AudioContext|null>(null),graph=useRef<PcmGraph|null>(null),actor=useRef<PcmSequence|null>(null),generation=useRef(0),pending=useRef<Promise<void>>(Promise.resolve());
  const clockSource=useRef(0);
  const latest=useRef(zone);latest.current=zone;
  const callbacks=useRef({report,adopt});callbacks.current={report,adopt};
  const analyserRef=useRef<AnalyserNode|null>(null),[rate,setRate]=useState(0),[state,setState]=useState<SequenceView>(),[offline,setOffline]=useState(false),[revision,setRevision]=useState(0);
  const semantic=pcmSequenceKey(zone);
  const admission=useRef<AbortController|null>(null),retry=useRef<ReturnType<typeof setTimeout>|undefined>(undefined),failures=useRef(0);
  const restoredIdentity=useRef<string|null|undefined>(undefined);
  const manual=useRef(false),blocked=useRef(false),unlocked=useRef<(()=>void)[]>([]);
  const activated=useRef(false);
  const [outputSuspended,setOutputSuspended]=useState(false);
  const [source,setSource]=useState<{trackId:string;info:AudioInfo|null;error:string}>();
  function finishUnlock(){for(const done of unlocked.current.splice(0))done();}
  function resumeOutput(ctx:AudioContext){if(ctx.state!=="running"&&ctx.state!=="closed")void ctx.resume().catch(()=>{});}
  function audioContext(sourceRate=0,wake=false){
    const previous=context.current?.state!=="closed"?context.current:null;
    if(previous&&(!sourceRate||sourceRate===clockSource.current)){
      if(wake)resumeOutput(previous);
      return previous;
    }
    const chosen=openBrowserClock(browserClockCandidates(sourceRate),previous);
    clockSource.current=sourceRate;
    if(chosen!==previous){
      graph.current?.close();
      context.current=chosen;graph.current=new PcmGraph(chosen);analyserRef.current=graph.current.analyser;setRate(chosen.sampleRate);
      chosen.onstatechange=()=>{
        if(context.current!==chosen)return;
        setOutputSuspended(chosen.state!=="running"&&chosen.state!=="closed");
        if(activated.current&&latest.current?.status==="playing"&&!document.hidden)resumeOutput(chosen);
      };
      setOutputSuspended(chosen.state!=="running"&&chosen.state!=="closed");
      void previous?.close();
    }
    if(wake||previous?.state==="running")resumeOutput(chosen);
    return chosen;
  }
  function halt(reason:"interrupted"|"stop"="interrupted",preserve=true){
    generation.current++;admission.current?.abort();clearTimeout(retry.current);retry.current=undefined;finishUnlock();const old=actor.current;actor.current=null;
    const stopped=old?.stop(reason,preserve)||Promise.resolve();pending.current=Promise.allSettled([pending.current,stopped]).then(()=>{});return pending.current;
  }
  useEffect(()=>{
    const mark=()=>{setOffline(true);void halt();setState(undefined);};
    const online=()=>{setOffline(false);setRevision(value=>value+1);};
    const closing=()=>{manual.current=false;blocked.current=false;actor.current?.pageClosed();void halt();};
    window.addEventListener("rmusic-offline",mark);window.addEventListener("rmusic-offline-stop",mark);window.addEventListener("rmusic-online",online);
    window.addEventListener("pagehide",closing);
    return()=>{window.removeEventListener("rmusic-offline",mark);window.removeEventListener("rmusic-offline-stop",mark);window.removeEventListener("rmusic-online",online);window.removeEventListener("pagehide",closing);};
  },[]);
  useEffect(()=>{
    if(!enabled)return;
    const resume=()=>{
      const ctx=context.current;
      if(activated.current&&ctx&&ctx.state!=="running"&&latest.current?.status==="playing"&&!document.hidden)resumeOutput(ctx);
    };
    window.addEventListener("focus",resume);
    document.addEventListener("visibilitychange",resume);
    return()=>{window.removeEventListener("focus",resume);document.removeEventListener("visibilitychange",resume);};
  },[enabled]);
  useEffect(()=>{const registered=(event:Event)=>{if((event as CustomEvent).detail===zone?.endpoint_id)setRevision(value=>value+1);};window.addEventListener("rmusic-browser-registered",registered);return()=>window.removeEventListener("rmusic-browser-registered",registered);},[zone?.endpoint_id]);
  useEffect(()=>{const invalidated=(event:Event)=>{const data=(event as CustomEvent).detail as {zone_id?:string;plan_id?:string};const old=actor.current;if(old&&data.zone_id===latest.current?.id&&data.plan_id&&old.matchesPlan(data.plan_id)){generation.current++;admission.current?.abort();void old.stop("interrupted",true);setRevision(value=>value+1);}};window.addEventListener("rmusic-sequence-invalidated",invalidated);return()=>window.removeEventListener("rmusic-sequence-invalidated",invalidated);},[]);
  useEffect(()=>()=>{manual.current=false;blocked.current=false;const oldGraph=graph.current,oldContext=context.current;graph.current=null;context.current=null;clockSource.current=0;analyserRef.current=null;void halt().finally(()=>{oldGraph?.close();void oldContext?.close();});},[api,enabled,zone?.id]);
  useEffect(()=>{failures.current=0;restoredIdentity.current=undefined;clearTimeout(retry.current);retry.current=undefined;},[api,enabled,zone?.id]);
  useEffect(()=>{if(restoredIdentity.current!==zone?.playback_id){failures.current=0;clearTimeout(retry.current);retry.current=undefined;}restoredIdentity.current=undefined;},[zone?.playback_id]);
  useEffect(()=>{
    if(!enabled||offline||!zone||!durable&&(!zone.track||!zone.playback_id||zone.status==="stopped")){void halt();setState(undefined);return;}
    const old=actor.current;
    if(old?.owns(zone)&&(old.key===semantic||old.older(zone)||old.projected(zone)||old.appended(zone))){const older=old.older(zone);old.update(zone);if(!older)graph.current?.gain(zone);return;}
    if(!old&&(failures.current>5||retry.current))return;
    const attempt=++generation.current;
    admission.current?.abort();clearTimeout(retry.current);const controller=new AbortController();admission.current=controller;
    actor.current=null;const stopping=old?.stop("interrupted",!zone.playback_id)||Promise.resolve();
    pending.current=pending.current.catch(()=>{}).then(async()=>{
      await stopping;if(generation.current!==attempt)return;
      const resume:ResumePoint|undefined=old?.resumePoint();
      let current=latest.current;if(!current)return;
      try{
      if(durable){const restored=await recoverPcm(api,current,controller.signal,manual.current);if(!restored){blocked.current=true;setState(undefined);return;}current=restored;blocked.current=false;}
      if(generation.current!==attempt)return;
      if(!current.playback_id||!current.track||current.status==="stopped"){setState(undefined);callbacks.current.adopt(current);return;}
      if(durable&&current.status==="playing"&&isPcmReload())activated.current=true;
      const track=current.track;
      let sourceRate=track.sample_rate||0;
      const keepClock=resume?.id===current.playback_id&&!!context.current;
      if(!keepClock&&track.source&&track.source!=="local"){
        const signal=AbortSignal.any([controller.signal,AbortSignal.timeout(15000)]);
        const info=api.request<AudioInfo>(`/library/tracks/${encodeURIComponent(track.id)}/audio-info`,{signal}).then(value=>{
          if(generation.current===attempt)setSource({trackId:track.id,info:value,error:""});
          return value;
        },(error:Error)=>{
          if(generation.current===attempt)setSource({trackId:track.id,info:null,error:error.message});
          return null;
        });
        if(!sourceRate){
          const result=await info;
          if(generation.current!==attempt||controller.signal.aborted)return;
          if(!result)throw new Error("读取音源规格超时或失败，正在重试");
          sourceRate=result.sample_rate||0;
        }
      }
      const ctx=audioContext(keepClock?0:sourceRate,activated.current&&current.status==="playing");graph.current!.configure(current);
      const audioZone=sourceRate&&!current.track.sample_rate?{...current,track:{...current.track,sample_rate:sourceRate}}:current;
      const next=new PcmSequence(api,audioZone,ctx,node=>graph.current?.attach(node),view=>{if(generation.current===attempt)setState(view);},value=>{if(generation.current===attempt)callbacks.current.adopt(value);},error=>{if(generation.current===attempt)callbacks.current.report(error.message);});
      actor.current=next;
      if(durable){if(current.playback_id!==latest.current?.playback_id)restoredIdentity.current=current.playback_id;callbacks.current.adopt(current);}
      finishUnlock();
      await next.start(resume);
      if(generation.current===attempt)failures.current=0;
      }catch(error){if(generation.current===attempt&&!controller.signal.aborted){
        await actor.current?.stop("interrupted",true);actor.current=null;
        if(failures.current++===0)callbacks.current.report(error instanceof Error?error.message:String(error));
        if(!(error instanceof ApiError&&error.status<500&&error.status!==429)){
          if(failures.current<=5)retry.current=setTimeout(()=>{retry.current=undefined;setRevision(value=>value+1);},1000*2**(failures.current-1));
          else callbacks.current.report("音频连接重试五次仍失败，请点击播放重试。");
        }
      }}finally{if(generation.current===attempt)finishUnlock();}
    });
  },[api,enabled,durable,offline,zone?.id,zone?.playback_id,zone?.status,zone?.volume,zone?.muted,zone?.track?.integrated_lufs,semantic,revision]);
  function activate(){if(enabled){activated.current=true;audioContext(0,true);}}
  async function unlock(){if(!enabled)return;actor.current?.requestRetry();if(!activated.current)activate();if(!actor.current&&failures.current){failures.current=0;clearTimeout(retry.current);retry.current=undefined;setRevision(value=>value+1);}if(blocked.current){manual.current=true;blocked.current=false;const ready=new Promise<void>(done=>unlocked.current.push(done));setRevision(value=>value+1);await ready;}}
  async function interrupt(){await halt("stop",false);setState(undefined);}
  const nativeState:NativePlayback=state?{status:state.finished?"ended":state.preparing?"preparing":"playing",core_managed:true,track_id:state.track.id,core_playback_id:state.playbackId,position:state.position,paused:!state.playing,signal_path:{output:"浏览器 Web Audio",sample_rate:rate,channels:2,exclusive:false,bit_depth:32,sample_type:"float",bit_perfect_eligible:false,processing:[...(state.adaptive?["AAC 128 kbps (network)","WebCodecs AAC decode"]:["Core PCM f32le"]),"Web Audio shared mixer",...(zone?.dsp.enabled?["PEQ / balance / source normalization"]:[]),...(zone?.transitions?.fade_in_ms||zone?.transitions?.fade_out_ms?["Fade envelope"]:[])]}}:{};
  const track=zone?.track,currentSource=source?.trackId===track?.id?source:undefined;
  const localInfo=track?.source==="local"?{track_id:track.id,source:"local",format:track.format,sample_rate:track.sample_rate,bit_depth:track.bit_depth,channels:track.channels,bitrate:track.bitrate,verified:track.sample_rate>0}:null;
  return {position:state?.position??zone?.position??0,playing:!outputSuspended&&(state?.playing??false),preparing:state?.preparing??false,activationNeeded:enabled&&!!actor.current&&outputSuspended,adaptive:state?.adaptive??0,analyserRef,contextSampleRate:rate,nativeState,activate,unlock,interrupt,sourceInfo:localInfo??currentSource?.info??null,sourceError:currentSource?.error??"",seek:(position:number)=>setState(state=>state?{...state,position}:state),finishChange:()=>setRevision(value=>value+1)};
}
