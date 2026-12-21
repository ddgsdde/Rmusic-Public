import {memo,useCallback,useLayoutEffect,useMemo,useRef,useState} from "react";
import {LocateFixed,RefreshCw} from "lucide-react";
import type {LyricDocument,RMusicClient,Track} from "@r-music/sdk";
import {Empty} from "./components";
import {AudioLines} from "lucide-react";
import {useLyricPosition} from "./useLyricPosition";
import {originalLyricSource,useLyricDocument,useLyricOffset,useLyricSource} from "./lyricResource";
import {activeLyric,parseLyrics,translatedLyrics,timedLyrics,lyricWordProgress,type Word,type LyricLine} from "./lyrics";
const TimedWords=memo(function TimedWords({words,position}:{words:Word[];position:number}){
 return <>{words.map((word,index)=>{const progress=position===Infinity?1:position===-Infinity?0:lyricWordProgress(word,position);return <span key={index} className={`timed-word ${progress>0?"word-active":""}`} style={{"--word-progress":`${progress*100}%`} as React.CSSProperties}>{word.text}</span>;})}</>;
});
export function Lyrics({
  document,
  position,
  offset,
  font,
  mode,
  language,romanization,
  seek,
  loading=false,failed=false,retry,
  playing=false,lowPerformance=false,playbackId,remote=false,
}: {
  document: LyricDocument | null;
  position: number;
  offset: number;
  font: number;
  mode: "original"|"bilingual"|"translation";
  language?:string;romanization?:boolean;
  seek: (position: number) => void;
  loading?:boolean;failed?:boolean;retry?:()=>void;
  playing?:boolean;lowPerformance?:boolean;playbackId?:string;remote?:boolean;
}) {
  const translated=document?.translations?.find(item=>item.id===language)?.text||document?.translations?.[0]?.text||document?.translation;
  const lines = useMemo(()=>timedLyrics(document || {text:""},translated),[document,translated]);
  const hasTiming=useMemo(()=>lines.some(line=>line.time>=0),[lines]);
  const roman=useMemo(()=>romanization&&document?.romanization?translatedLyrics(document.text,document.romanization):[],[document?.text,document?.romanization,romanization]);
  const hasWords=useMemo(()=>lines.some(line=>line.words?.length),[lines]);
  const actualPosition = useLyricPosition(position,!!playing&&hasTiming&&!loading&&!failed,playbackId??document,lowPerformance,remote,hasWords) - offset - (document?.offset_ms || 0) / 1000;
  const active = activeLyric(lines, actualPosition);
  const scroll = useRef<HTMLDivElement>(null);
  const [following,setFollowing]=useState(true);
  const followingRef=useRef(following);followingRef.current=following;
  const frame=useRef<number | null>(null);
  const motion=useRef({position:0,target:0,velocity:0,time:0});
  const stopScroll=useCallback(()=>{
    if(frame.current!==null) cancelAnimationFrame(frame.current);
    frame.current=null;
    motion.current.velocity=0;
  },[]);
  const center=useCallback((smooth:boolean)=>{
    const parent=scroll.current, line=parent?.querySelector<HTMLElement>('[data-active="true"]');
    if(!parent||!line) return;
    const start=parent.scrollTop;
    const offset=line.getBoundingClientRect().top-parent.getBoundingClientRect().top;
    const top=Math.max(0,Math.min(parent.scrollHeight-parent.clientHeight,start+offset-(parent.clientHeight-line.offsetHeight)*.4));
    if(!smooth||lowPerformance||matchMedia("(prefers-reduced-motion: reduce)").matches){
      stopScroll();
      parent.scrollTo({top,behavior:"instant"});
      return;
    }
    const state=motion.current;
    state.target=top;
    if(frame.current!==null)return;
    if(Math.abs(top-start)<.5){parent.scrollTo({top,behavior:"instant"});return;}
    state.position=start;
    state.time=performance.now();
    const step=(now:number)=>{
      const dt=Math.min(.05,Math.max(0,(now-state.time)/1000));
      state.time=now;
      // Gentle critically-damped glide (~580ms settle) keeps position & velocity continuous across line changes.
      const distance=state.position-state.target, rate=6.4;
      const decay=Math.exp(-rate*dt), slope=state.velocity+rate*distance;
      state.position=state.target+(distance+slope*dt)*decay;
      state.velocity=(state.velocity-rate*slope*dt)*decay;
      const settled=Math.abs(state.position-state.target)<.35&&Math.abs(state.velocity)<4;
      parent.scrollTo({top:settled?state.target:state.position,behavior:"instant"});
      if(settled){state.velocity=0;frame.current=null;}
      else frame.current=requestAnimationFrame(step);
    };
    frame.current=requestAnimationFrame(step);
  },[stopScroll,lowPerformance]);
  const browse=()=>{stopScroll();followingRef.current=false;setFollowing(false);};
  const seekRef=useRef(seek);seekRef.current=seek;
  const seekLine=useCallback((time:number)=>{setFollowing(true);seekRef.current(Math.max(0,time+offset+(document?.offset_ms||0)/1000));},[offset,document?.offset_ms]);
  const identity=playbackId??document?.text;
  useLayoutEffect(()=>setFollowing(true),[identity]);
  useLayoutEffect(()=>{
    const parent=scroll.current;
    if(!parent)return;
    let width=parent.clientWidth,height=parent.clientHeight;
    if(followingRef.current)center(false);
    const observer=new ResizeObserver(()=>{
      if(width===parent.clientWidth&&height===parent.clientHeight)return;
      width=parent.clientWidth;height=parent.clientHeight;
      if(followingRef.current)center(true);
    });
    observer.observe(parent);
    return ()=>{observer.disconnect();stopScroll();};
  },[center,stopScroll,font,mode,romanization,language,identity,!!document?.text,loading,failed]);
  useLayoutEffect(()=>{if(following)center(true);},[active,lines,center,following,loading,failed]);
  const wordPosition=lines[active]?.words?.length?actualPosition:0;
  const rows=useMemo(()=>lines.map((line,index)=>{const near=active>=0?Math.min(3,Math.abs(index-active)):3;return <LyricRow key={index} line={line} active={active===index} past={active>index} near={near} position={index===active?wordPosition:index<active?Infinity:-Infinity} mode={mode} pronunciation={roman[index]?.translation} onSeek={seekLine}/>;}),[lines,active,wordPosition,mode,roman,seekLine]);
  if(loading||failed)return <div className="lyrics-state" role="status"><AudioLines size={32}/><p>{loading?"正在读取歌词…":"歌词暂时未能加载"}</p>{failed&&<button onClick={retry}>重新加载</button>}</div>;
  if (!document?.text)
    return (
      <Empty
        icon={<AudioLines />}
        headline="此刻，让旋律说话"
        description="这首歌还没有歌词。支持本地 LRC、内嵌歌词与音源插件歌词。"
      />
    );
  return (
    <div className="lyrics-reader" data-following={following} data-timed={hasTiming}>
    <div
      className="lyrics-scroll"
      aria-label="歌词"
      ref={scroll}
      onTouchMove={browse}
      onWheel={browse}
      onKeyDown={event=>{if(["ArrowDown","ArrowUp","PageDown","PageUp","Home","End"].includes(event.key))browse();}}
      style={{ "--lyric-font": `${font}px` } as React.CSSProperties}
    >
      {rows}
    </div>
    {!following&&hasTiming&&<button className="lyrics-resume" onClick={()=>setFollowing(true)}><LocateFixed size={15}/>回到当前歌词</button>}
    </div>
  );
}

const LyricRow=memo(function LyricRow({line,active,past,near,position,mode,pronunciation,onSeek}:{line:LyricLine;active:boolean;past:boolean;near:number;position:number;mode:"original"|"bilingual"|"translation";pronunciation?:string;onSeek:(time:number)=>void}){
 return <button data-active={active} data-near={near} aria-current={active?"true":undefined} className={`lyric-line ${active?"active":""} ${past?"past":""}`} disabled={line.time<0} onClick={()=>onSeek(line.time)}>
  {mode==="translation"&&line.translation?line.translation:line.words?<TimedWords words={line.words} position={position}/>:line.text}
  {mode==="bilingual"&&line.translation&&<small>{line.translation}</small>}{pronunciation&&<small className="lyric-pronunciation">{pronunciation}</small>}
 </button>;
});

export function LyricSyncControls({document,source,selectedSource,duration,offset,change,loading,failed,refresh}:{
 document:LyricDocument|null;source:string;selectedSource:string;duration:number;offset:number;
 change:(offset:number)=>void;loading:boolean;failed:boolean;refresh:()=>void;
}){
 const timeline=useMemo(()=>document?timedLyrics(document):[],[document]);
 const timed=timeline.some(line=>line.time>=0);
 const outOfRange=duration>0&&timeline.some(line=>line.time>duration+1);
 const preferred=document?.preferred_source||(selectedSource===originalLyricSource?"":selectedSource);
 const fallback=!!(document&&preferred&&(document.fallback_reason||document.source!==preferred));
 const reason=document?.fallback_reason==="ambiguous"?"存在多个可能的录音":
  document?.fallback_reason==="rate_limited"?"首选来源暂时限流":
  document?.fallback_reason==="unavailable"?"首选来源暂不可用":"首选来源未找到歌词";
 const status=loading?"正在读取":failed?"读取失败":!timeline.length?"暂无歌词":
  outOfRange?"时间轴超出曲长":timed?(timeline.some(line=>line.words?.length)?"逐字同步":"逐行同步"):"无时间轴";
 return <div className="lyric-sync-controls" role="group" aria-label="本曲歌词同步">
  <small role="status">{[source,status,fallback?"已回退到歌曲音源":"",document?.fallback_reason?reason:""].filter(Boolean).join(" · ")}</small>
  <div>
   <button type="button" aria-label="歌词提前 0.5 秒" onClick={()=>change(offset-.5)}>−0.5s</button>
   <button type="button" aria-label="重置本曲歌词偏移" title="重置本曲歌词偏移" disabled={offset===0} onClick={()=>change(0)}>{offset>0?"+":""}{offset}s</button>
   <button type="button" aria-label="歌词延后 0.5 秒" onClick={()=>change(offset+.5)}>+0.5s</button>
   <button type="button" aria-label="重新查询歌词" title="重新查询歌词" disabled={loading} onClick={refresh}><RefreshCw size={14}/></button>
  </div>
 </div>;
}

export type MiniLyricsOptions = {
 mode:"translation"|"original";
 language?:string;
 follow:boolean;
 offset:number;
 remote:boolean;
};

export function MiniLyricTitle({api,track,position,playbackId,playing,options}:{
 api:RMusicClient;track:Track;position:number;playbackId?:string;playing:boolean;options:MiniLyricsOptions;
}) {
 const [source]=useLyricSource(api,track.id);
 const {document}=useLyricDocument(api,track.id,source);
 const [adjustment]=useLyricOffset(api,track.id);
 const translation=document?.translations?.find(line=>line.id===options.language)?.text||document?.translations?.[0]?.text||document?.translation;
 const lines=useMemo(()=>document?timedLyrics(document,translation):[],[document,translation]);
 const translationLines=useMemo(()=>translation?parseLyrics(translation).filter(line=>line.words?.length):[],[translation]);
 const offset=options.offset+adjustment+(document?.offset_ms||0)/1000;
 const chooseWords=(line:LyricLine|undefined,translated:boolean)=>{
  if(!translated)return line?.words;
  return translationLines.find(candidate=>line&&Math.abs(candidate.time-line.time)<.12&&candidate.text===line.translation)?.words;
 };
 const sampled=lines[activeLyric(lines,position-offset)];
 const [overflow,setOverflow]=useState(0);
 const follow=options.follow&&!!sampled;
 const motion=follow&&(overflow>0||!!chooseWords(sampled,options.mode==="translation"&&!!sampled.translation));
 const actual=useLyricPosition(position,playing&&motion,playbackId??track.id,true,options.remote)-offset;
 const index=activeLyric(lines,actual),line=lines[index],next=lines[index+1];
 const translated=options.mode==="translation"&&!!line?.translation;
 const text=(translated?line?.translation:line?.text)||track.title;
 const words=follow?chooseWords(line,translated):undefined;
 const clip=useRef<HTMLElement>(null),row=useRef<HTMLSpanElement>(null);
 useLayoutEffect(()=>{
  const box=clip.current,content=row.current;
  if(!box||!content||!follow){setOverflow(0);return;}
  const measure=()=>setOverflow(Math.max(0,Math.ceil(content.scrollWidth-box.clientWidth)));
  measure();
  const resize=new ResizeObserver(measure);resize.observe(box);resize.observe(content);
  return()=>resize.disconnect();
 },[text,follow]);
 const end=next?.time??track.duration;
 const fraction=line&&end>line.time?Math.max(0,Math.min(1,(actual-line.time)/(end-line.time))):0;
 return <strong ref={clip} className="mini-lyric-title" data-scroll={follow} aria-label={text}
  style={{"--mini-lyric-shift":`${-overflow*fraction}px`} as React.CSSProperties}>
  <span ref={row} className="mini-lyric-text">{words?<TimedWords words={words} position={actual}/>:text}</span>
 </strong>;
}
