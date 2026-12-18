import {useExternalAccount} from "./AccountAccess";
import {MediaProfileEditor} from "./MediaProfileEditor";
import {CatalogLink,useCatalogNavigation} from "./CatalogLinks";
import {MusicVersions} from "./music/Versions";
import {SongButtons} from "./SongCollection";
import {useEffect,useRef,useState} from "react";
import {RelatedCatalogPanel} from "./RelatedCatalog";
import {ExternalLink,LoaderCircle,Pencil,RefreshCw} from "lucide-react";
import type {ArtistProfileValues,ProviderTrackQualities,RMusicClient,Track,TrackBackground} from "@r-music/sdk";
import {cachedResource,loadResource,useResourceRefresh} from "./resourceCache";
import {MusicIdentityPanel} from "./MusicIdentity";
import {TrackComments} from "./TrackComments";
import {Cover,Modal,quality} from "./components";
export function TrackDetails({api,track,close,play,playExact,enqueue}:{api:RMusicClient;track:Track;close:()=>void;play:(track:Track)=>Promise<void>;playExact?:(track:Track)=>Promise<void>;enqueue:(track:Track)=>Promise<void>}){
  const external=useExternalAccount();
  const navigation=useCatalogNavigation();
  const [snapshot,setSnapshot]=useState<{api:RMusicClient;id:string;value:TrackBackground}|null>(null);
  const data=snapshot?.api===api&&snapshot.id===track.id?snapshot.value:cachedResource<TrackBackground>(api,"background:"+track.id)||null;
  const[editing,setEditing]=useState(false);
  const [error,setError]=useState("");
  const [tab,setTab]=useState("info"),[refresh,setRefresh]=useState(0);const pulse=useResourceRefresh(60000),stamp=useRef(0);
  const [result,setQualities]=useState<{api:RMusicClient;id:string;value:ProviderTrackQualities}|null>(null);
  const qualities=result?.api===api&&result.id===track.id?result.value:null;
  const [artistSnapshot,setArtistSnapshot]=useState<{api:RMusicClient;trackId:string;items:({id:string;name:string}&ArtistProfileValues)[]} >();
  const artists=artistSnapshot?.api===api&&artistSnapshot.trackId===track.id?artistSnapshot.items:undefined;
  useEffect(()=>{
    if(tab!=="info")return;
    const abort=new AbortController();
    async function loadArtists(){
      const {artists:credits}=await api.request<{artists:{id:string;name:string}[]}>("/library/links",{
        method:"POST",signal:abort.signal,body:JSON.stringify({resolve_credits:true,track_id:track.id,artist:track.artist,album:track.album,album_artist:track.album_artist,source:track.source,provider_data:track.provider_data||{}}),
      });
      for(let start=0;start<credits.length&&!abort.signal.aborted;start+=4){
        const batch=await Promise.all(credits.slice(start,start+4).map(async credit=>{
          const value=await api.artistProfile(credit.id,refresh>0,abort.signal).catch(()=>undefined);
          return {...credit,...value?.profile};
        }));
        if(!abort.signal.aborted)setArtistSnapshot(previous=>({api,trackId:track.id,items:start===0?batch:[...(previous?.items||[]),...batch]}));
      }
    }
    void loadArtists().catch(()=>{});
    return()=>abort.abort();
  },[api,track,tab,refresh]);
  useEffect(()=>{
    if(track.source==="local")return;
    const controller=new AbortController();
    api.providerTrackQualities(track.source,track.id,controller.signal).then(value=>{
      if(!controller.signal.aborted)setQualities({api,id:track.id,value});
    }).catch(()=>{});
    return()=>controller.abort();
  },[api,track.id,track.source]);
  useEffect(()=>{if(document.hidden||tab!=="info")return;let active=true;const force=stamp.current!==refresh;stamp.current=refresh;setError("");loadResource(api,"background:"+track.id,()=>api.get<TrackBackground>(`/library/tracks/${encodeURIComponent(track.id)}/background?refresh=${force}`),86400000,force).then(value=>{if(active)setSnapshot({api,id:track.id,value});}).catch(cause=>{if(active)setError(cause.message);});return()=>{active=false;};},[api,track.id,refresh,pulse,tab]);
  const info=data?.background;
  if(editing)return <MediaProfileEditor api={api} kind="track" id={track.id} close={()=>setEditing(false)} saved={()=>setRefresh(v=>v+1)}/>;
  return <Modal title="关于这首歌" onClose={close} wide>
    <div className="detail-modal-layout track-detail-modal">
      <div className={`detail-heading track-detail-hero ${tab==="comments"?"comment-heading":""}`}>
        <Cover api={api} track={{...track,cover_url:info?.image_url??track.cover_url}}/>
        <div className="track-detail-hero-copy">
          <h2>{track.title}</h2>
          <p className="track-detail-links"><CatalogLink track={track}/><span className="muted"> · </span><span className="muted"><CatalogLink track={track} album/></span></p>
          <div className="track-detail-badges">
            <span className="entity-meta-pill">{track.source==="local"?"本地曲库":track.source}</span>
            <span className="entity-meta-pill">{quality(track)}</span>
            {tab==="info"&&qualities&&qualities.items.length>0&&<span className="entity-meta-pill">{qualities.track_specific?"可用音质：":"音源："}{qualities.items.map(item=>item.label).join(" / ")}</span>}
          </div>
          {tab==="info"&&qualities&&!qualities.items.length&&qualities.track_specific&&<p className="muted detail-source-note">当前账号下这首歌没有可用的无损档位</p>}
          <div className="track-detail-hero-actions">
            {tab==="info"&&<SongButtons track={track}/>}
            {!external&&<button type="button" onClick={()=>setEditing(true)}><Pencil size={14}/>编辑资料</button>}
            {tab==="info"&&<button type="button" onClick={()=>setRefresh(v=>v+1)}><RefreshCw size={14}/>更新资料</button>}
          </div>
        </div>
      </div>
      <div className="detail-tabs">
        <button aria-pressed={tab==="info"} onClick={()=>setTab("info")}>歌曲资料</button>
        <button aria-pressed={tab==="related"} onClick={()=>setTab("related")}>平台专辑与歌手</button>
        <button aria-pressed={tab==="versions"} onClick={()=>setTab("versions")}>音乐版本</button>
        {!external&&<button aria-pressed={tab==="identity"} onClick={()=>setTab("identity")}>身份与指纹</button>}
        <button aria-pressed={tab==="comments"} onClick={()=>setTab("comments")}>乐评与评论</button>
      </div>
      {tab==="versions"?<MusicVersions key={track.id} api={api} track={track} play={play} playExact={playExact} enqueue={enqueue} initialOpen/>
       :tab==="identity"?<MusicIdentityPanel key={track.id} api={api} track={track} play={play} playExact={playExact} enqueue={enqueue}/>
       :tab==="related"?<RelatedCatalogPanel api={api} track={track} play={play} enqueue={enqueue}/>
       :tab==="comments"?<TrackComments key={track.id} api={api} id={track.id}/>
       :<div className="track-detail-cards">
        <section className="detail-modal-card">
          <h3>曲库文件与规格</h3>
          <dl className="detail-facts-grid stored-track-facts">
            <div className="detail-fact-item"><dt>曲库记录音质</dt><dd>{quality(track)}</dd></div>
            <div className="detail-fact-item"><dt>音源</dt><dd>{track.source==="local"?"本地":track.source}</dd></div>
            <div className="detail-fact-item"><dt>时长</dt><dd>{Math.floor((track.duration||0)/60)}:{String(Math.floor((track.duration||0)%60)).padStart(2,"0")}</dd></div>
            <div className="detail-fact-item"><dt>曲目位置</dt><dd>{track.disc_number?`CD ${track.disc_number} · `:""}{track.track_number||"未标注"}</dd></div>
          </dl>
        </section>
        {!data&&!error&&<p className="loading"><LoaderCircle className="spin"/>正在补充歌曲资料…</p>}
        {error&&<p role="alert" className="notice">在线补充资料暂不可用：{error}；曲库文件资料已保留。</p>}
        {data&&!data.matched&&<p className="notice">没有找到可确认的对应版本，保留本地文件资料。</p>}
        {data?.matched&&<section className="detail-modal-card song-background">
          <div className="detail-card-header">
            <h3>发行与背景资料</h3>
            <span className="detail-source-pill">来源：{data.source}{data.fetched_at?` · ${new Date(data.fetched_at*1000).toLocaleDateString()}`:""}</span>
          </div>
          {[["发行时间",info?.release_date],["流派",info?.genre],["语言",info?.language],["唱片公司",info?.label]].some(([,value])=>value)&&(
            <dl className="detail-facts-grid">{[["发行时间",info?.release_date],["流派",info?.genre],["语言",info?.language],["唱片公司",info?.label]].filter(([,value])=>value).map(([name,value])=><div key={name} className="detail-fact-item"><dt>{name}</dt><dd>{value}</dd></div>)}</dl>
          )}
          {info?.description&&<div className="detail-prose-block"><h4>歌曲介绍</h4><p>{info.description}</p></div>}
          {info?.album_description&&<div className="detail-prose-block"><h4>专辑背景</h4><p>{info.album_description}</p></div>}
          {!!info?.credits?.length&&<div className="detail-prose-block"><h4>创作与制作</h4><dl className="detail-facts-grid">{info.credits.map((credit,i)=><div key={i} className="detail-fact-item"><dt>{credit.role}</dt><dd>{credit.names.join("、")}</dd></div>)}</dl></div>}
          {!info?.description&&!info?.album_description&&!info?.credits?.length&&<p className="muted">当前资料源暂未提供更多背景资料。</p>}
          {data.url&&/^https?:\/\//i.test(data.url)&&<div className="detail-external-links"><a href={data.url} target="_blank" rel="noreferrer"><ExternalLink size={13}/>查看原始来源</a></div>}
        </section>}
        {!!(artists?.length||data?.artists?.length)&&<section className="detail-modal-card song-background">
          <h3>关于艺术家</h3>
          <div className="artist-background-list">
            {artists?.length?artists.map(artist=>{
              const description=artist.description||data?.artists?.find(person=>person.name===artist.name)?.description;
              return <div key={artist.id} className="artist-background">
                <div className="track-artist-profile">{artist.image_url&&<Cover api={api} track={{cover_url:artist.image_url,title:artist.name,album:artist.name}}/>}
                  {navigation?<button className="text-button" onClick={()=>{close();navigation.browse("artist",artist.id,artist.name);}}>{artist.name} →</button>:<strong>{artist.name}</strong>}</div>
                {description&&<p>{description}</p>}
              </div>;
            }):data?.artists?.map(artist=><div key={artist.name} className="artist-background"><strong>{artist.name}</strong>{artist.description&&<p>{artist.description}</p>}</div>)}
          </div>
        </section>}
      </div>}
    </div>
  </Modal>;
}
