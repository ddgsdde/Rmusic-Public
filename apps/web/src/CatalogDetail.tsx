import {TrackBatchBar,TrackPick,useTrackBatch} from "./TrackBatch";
import {useExternalAccount} from "./AccountAccess";
import {CatalogSources} from "./CatalogSources";
import {CatalogSort,NewMusic,releaseDate,useReleaseClock} from "./CatalogControls";
import {ArtistAlbums} from "./ArtistAlbums";
import {MediaProfileEditor} from "./MediaProfileEditor";
import {useEffect,useState,useRef} from "react";
import type {ArtistProfile,ArtistProfileField,RMusicClient,Track} from "@r-music/sdk";
import {Cover,Modal,quality} from "./components";
import {ArrowLeft,BookOpenText,Disc3,Ellipsis,ExternalLink,Info,ListPlus,Pencil,Play,Radio,RefreshCw} from "lucide-react";
import {SongButtons,SongMenuButton} from "./SongCollection";
import {CacheSongButton} from "./CacheSongButton";
import {type AlbumArtwork,useAlbumFlight} from "./studio/albumFlight";
import {CatalogLink,hasAlbum} from "./CatalogLinks";
import {isAndroidClient} from "./native";
import {formatTime} from "./lyrics";
type Profile=Record<string,string|undefined>;
type Platform={source:string;name?:string;items:Track[];page?:number;total?:number;next_page?:number;notice?:string;profile?:Profile;sorts?:string[]};
type Detail={id?:string;name:string;kind:string;anchor:Track;profile:Profile;provenance:Record<string,string>;field_sources?:Record<string,{source:string;value:string;truncated?:boolean}[]>;local:{items:Track[];total:number;page:number;next_page?:number};platforms:Platform[]};
const facts:Record<string,string>={release_date:"发行",country:"地区",genre:"风格",language:"语言",label:"唱片公司",birthday:"生日",birthplace:"出生地",alias:"别名",company:"公司",foreign_name:"外文名",identity:"身份",instrument:"乐器",enter:"出道",tag:"标签",area:"地区"};
function recordingKeys(track:Track){
 const isrc=track.provider_data?.identifiers?.isrc?.replace(/[\s-]/g,"").toUpperCase();
 const id=track.recording_id?.trim();
 return [id&&`recording:${id}`,isrc&&/^[A-Z]{2}[A-Z0-9]{3}[0-9]{7}$/.test(isrc)&&`isrc:${isrc}`].filter((key):key is string=>typeof key==="string"&&!!key);
}
function isLocalCopy(track:Track){return track.source==="local"||track.provider_data?.catalog_location==="local";}
export type ArtistQueueContinuation = {artist_id:string;provider:string;next_page:number;sort:string};

export function CatalogDetail({api,id,kind,initialTracks=[],title,artwork,back,play,playArtist,startRadio,enqueue,details,playingId,canEdit=false,libraryRevision=0}:{api:RMusicClient;id:string;kind:"artist"|"album";initialTracks?:Track[];title?:string;artwork?:AlbumArtwork;playingId?:string;libraryRevision?:number;back?:()=>void;canEdit?:boolean;startRadio?:(track:Track,online?:Track[])=>Promise<void>;play:(track:Track,list?:Track[])=>Promise<void>;playArtist?:(track:Track,list:Track[],tail:ArtistQueueContinuation,index:number)=>Promise<void>;enqueue:(track:Track)=>Promise<void>;details:(track:Track)=>void}){
 const albumSleeve=useAlbumFlight(id,artwork?.origin);
 const now=useReleaseClock();const[sort,setSort]=useState("default"),[platformSort,setPlatformSort]=useState("default");
 const[page,setPage]=useState(1),[localPage,setLocalPage]=useState(1),[provider,setProvider]=useState(""),[section,setSection]=useState("all"),[about,setAbout]=useState(false),[revision,setRevision]=useState(0);
 const [artistProfile,setArtistProfile]=useState<ArtistProfile>(),[profileError,setProfileError]=useState(""),[profileBusy,setProfileBusy]=useState(false);
 const [profileRevision,setProfileRevision]=useState(0), refreshProfile=useRef(false), cachedProfile=useRef(false);
 const [platformChoices,setPlatformChoices]=useState<Platform[]>([]);
 const [albumProvider,setAlbumProvider]=useState(""),[versionTrack,setVersionTrack]=useState<Track>();
 const force=useRef(false);const[editing,setEditing]=useState(false);
 const[data,setData]=useState<Detail>(),[error,setError]=useState(""),[loading,setLoading]=useState(true),[actionError,setActionError]=useState("");
 const [unavailableCover,setUnavailableCover]=useState<{id:string;urls:string[]}>();
 const artistView=kind==="artist";
 const path=`/library/catalog/${kind}/${encodeURIComponent(id)}?${artistView?"artist_view=true&":"owned_only=true&"}page=${page}&local_page=${localPage}&provider=${encodeURIComponent(section==="library"?"":provider)}&remote=${section==="library"?"false":"true"}&sort=${sort}&platform_sort=${platformSort}`;
 useEffect(()=>{const abort=new AbortController();let current=true;setLoading(true);setError("");
  const refresh=force.current;force.current=false;
  const load=async()=>{try{
   if(!data||(section==="library"&&!refresh)){const local=await api.request<Detail>(path.replace("remote=true","remote=false"),{signal:abort.signal});if(current)setData(local);}
   if(abort.signal.aborted||(section==="library"&&!refresh))return;
   const target=refresh?path.replace("remote=false","remote=true"):path;
   const full=await api.request<Detail>(target+(refresh?"&refresh=true":""),{signal:abort.signal});if(current){
     setData(full);
     if(!provider && section!=="library") setPlatformChoices(full.platforms);
   }
  }catch(e){if(current)setError((e as Error).message);}finally{if(current)setLoading(false);}};
  void load();return()=>{current=false;abort.abort();};
 // Data is a snapshot, not a fetch dependency: tabs and biography expansion reuse it.
 // eslint-disable-next-line react-hooks/exhaustive-deps
 },[api,path,revision,libraryRevision]);
 useEffect(()=>{
   if(!artistView)return;
   const abort=new AbortController();
   const refresh=refreshProfile.current;refreshProfile.current=false;
   const cached=cachedProfile.current;cachedProfile.current=false;
   setProfileBusy(true);setProfileError("");
   void api.artistProfile(id,refresh,abort.signal,cached).then(value=>{
     if(!abort.signal.aborted&&value?.profile)setArtistProfile(value);
   }).catch(e=>{if(!abort.signal.aborted)setProfileError((e as Error).message);})
     .finally(()=>{if(!abort.signal.aborted)setProfileBusy(false);});
   return()=>abort.abort();
 },[api,artistView,id,profileRevision]);
 useEffect(()=>{
   if(!artistView)return;
   const changed=(ev:Event)=>{
     const detail=(ev as CustomEvent<{api:RMusicClient;id:string}>).detail;
     if(detail.api!==api||(detail.id!==id&&detail.id!==data?.id))return;
     cachedProfile.current=true;
     setProfileRevision(n=>n+1);
   };
   window.addEventListener("rmusic-artist-profile-changed",changed);
   return()=>window.removeEventListener("rmusic-artist-profile-changed",changed);
 },[api,artistView,id,data?.id]);
 const updateProfileSource=async(field:ArtistProfileField,source:string)=>{
   if(!artistProfile)return;
   setProfileBusy(true);setProfileError("");
   try{
     await api.setArtistProfileSources(id,artistProfile.revision,{[field]:source});
     setProfileRevision(n=>n+1);
   }catch(e){setProfileError((e as Error).message);setProfileBusy(false);}
 };
 const originalProvider=kind==="album"&&id.startsWith("release:")?id.split(":",3)[1]:undefined;
 const activeProvider=provider||platformChoices.find(platform=>platform.source===originalProvider)?.source||platformChoices[0]?.source||"";
 const displayedPlatforms=data?.platforms.filter(p=>!activeProvider||p.source===activeProvider).slice(0,1) || [];
 const tracks=data?.local.items??initialTracks,profile:Profile={...data?.profile},anchor=data?.anchor??initialTracks[0];
 const albumCovers=kind==="album"?[profile.image_url,anchor?.cover_url,artwork?.cover,...tracks.map(t=>t.cover_url),
  ...displayedPlatforms.flatMap(p=>p.items.map(t=>t.cover_url))].filter((url):url is string=>!!url?.trim()):[];
 const albumCover=albumCovers.find(url=>unavailableCover?.id!==id||!unavailableCover.urls.includes(url))??albumCovers[0];
 const albumImage=()=> <Cover api={api} track={{title:title||anchor?.title||"",album:title||anchor?.album||"",cover_url:albumCover}}
  onImageUnavailable={()=>{if(albumCover)setUnavailableCover(previous=>{
   const urls=previous?.id===id?previous.urls:[];
   return urls.includes(albumCover)?previous:{id,urls:[...urls,albumCover]};
  });}}/>;
 if(artistView&&artistProfile?.profile){
   profile.image_url=artistProfile.cached_image_url??artistProfile.profile.image_url??profile.image_url;
   profile.description=artistProfile.profile.description??profile.description;
 }
 const sourceChoices=artistProfile?.sources||[];
 const sourceName=(source:string|undefined)=>source==="manual"?"自定义":sourceChoices.find(item=>item.id===source)?.name||source;
 const pickPlatform=(source:string)=>{setAlbumProvider(source);setProvider(source);setPage(1);setPlatformSort("default");setSection(section==="albums"?"albums":"all");};
 const platformIDs=new Set(data?.platforms.flatMap(p=>p.items.map(t=>t.id))||[]);
 const visibleLocal=section==="all"?tracks.filter(t=>!platformIDs.has(t.id)||isLocalCopy(t)):tracks;
 const sourceLabel=(track:Track)=>isLocalCopy(track)?"本地":platformChoices.find(platform=>platform.source===track.source)?.name||track.source;
 const platformTracks=section==="library"?[]:displayedPlatforms.flatMap(platform=>platform.items);
 const onlineRadio=artistView?platformTracks.filter(track=>track.available&&track.source===displayedPlatforms[0]?.source).slice(0,8):[];
 const screenTracks=[...visibleLocal.filter(isLocalCopy),...visibleLocal.filter(t=>!isLocalCopy(t)),...platformTracks];
 const batch=useTrackBatch(screenTracks,`${id}:${section}:${provider}:${page}:${localPage}:${sort}:${platformSort}`);
 const external=useExternalAccount();
 const versionsByKey=new Map<string,Track[]>();
 const playable:Track[]=[],seenTracks=new Set<string>(),seenRecordings=new Set<string>();
 for(const track of screenTracks){
  if(seenTracks.has(track.id))continue;
  seenTracks.add(track.id);
  const keys=recordingKeys(track);
  for(const key of keys){
   const versions=versionsByKey.get(key)||[];
   versions.push(track);versionsByKey.set(key,versions);
  }
  if(track.available&&!keys.some(key=>seenRecordings.has(key))){
   playable.push(track);
   keys.forEach(key=>seenRecordings.add(key));
  }
 }
 const versionsFor=(track:Track)=>[...new Map(recordingKeys(track)
  .flatMap(key=>versionsByKey.get(key)||[]).map(version=>[version.id,version])).values()];
 const versionLabels=(versions:Track[])=>[...new Set(versions.map(sourceLabel))];
 const remoteSorting=section!=="library"&&displayedPlatforms.length>0;
 const sortOptions=remoteSorting?(displayedPlatforms[0].sorts?.length?displayedPlatforms[0].sorts:["default"]):["default","title","title_desc","release_new","release_old","duration","duration_desc","plays"];
 const changeSort=(value:string)=>{if(remoteSorting){setPlatformSort(value);setPage(1);}if(value!=="hot"){setSort(value);setLocalPage(1);}};
 const act=async(fn:()=>Promise<void>)=>{try{setActionError("");await fn();}catch(e){setActionError((e as Error).message);}};
 const rows=(items:Track[], tail?:ArtistQueueContinuation)=><div className="entity-track-list">{items.map((track,index)=>{
  const labels=versionLabels(versionsFor(track));
  const start=()=>tail&&playArtist?playArtist(track,items,tail,index):play(track,items);
  return <article className={batch.selecting?"entity-track track-batch-row":"entity-track"} aria-current={playingId===track.id?"true":undefined} key={track.id}>
   <TrackPick batch={batch} track={track}/>
   <button className="entity-play" aria-label={`播放 ${track.title}`} onClick={()=>void act(start)}>{isAndroidClient?index+1:playingId===track.id?<i className="record-levels" aria-hidden="true"><b/><b/><b/></i>:String(index+1).padStart(2,"0")}<span>▶</span></button>
   <Cover api={api} track={track}/>
   <div className="entity-track-title">
    <div className="entity-track-headline">
     <button title={track.title} onClick={()=>isAndroidClient?void act(start):details(track)}>{track.title}</button>
     <NewMusic date={releaseDate(track)} now={now}/>
     {labels.length>1&&<button type="button" className="entity-recording-versions" title={labels.join(" + ")}
      aria-label={`查看 ${track.title} 的录音版本（${labels.join(" + ")}）`} onClick={()=>setVersionTrack(track)}>{labels.join(" + ")}</button>}
    </div>
    <small><CatalogLink track={track}/>{kind==="artist"&&hasAlbum(track)&&<> · <CatalogLink track={track} album/></>}</small>
   </div>
   <span className="entity-track-source" data-storage={isLocalCopy(track)?"local":"online"}>{sourceLabel(track)}</span>
   {!isAndroidClient&&<span className="entity-track-quality">{quality(track)}</span>}
   <time title={releaseDate(track)}>{formatTime(track.duration)}{releaseDate(track)&&<small>{releaseDate(track)}</small>}</time>
   <div className="entity-track-actions">
    {!isAndroidClient&&<SongButtons track={track} mode="like" current={playingId===track.id}/>}
    {!isAndroidClient&&<CacheSongButton api={api} track={track} onError={e=>setActionError((e as Error).message)}/>}
    {!isAndroidClient&&<IconButtonLike track={track} onClick={()=>void act(()=>enqueue(track))}/>}
    <SongMenuButton track={track} current={playingId===track.id}/>
   </div>
 </article>;})}</div>;
 const paging=(current:number,next:number|undefined,change:(n:number)=>void)=>(current>1||next)&&<div className="entity-paging"><button disabled={current===1||loading} onClick={()=>change(current-1)}>上一页</button><small>第 {current} 页</small><button disabled={!next||loading} onClick={()=>change(next!)}>下一页</button></div>;
 const heroMeta=[profile.foreign_name,profile.area||profile.country,profile.genre,profile.label].filter(Boolean);
 const totalDisplayed=section==="library"||!displayedPlatforms.length?data?.local.total:displayedPlatforms[0].total;
 const radioSeed=onlineRadio[0]||playable[0];
 const heroActions=<>
   <button className="entity-start" disabled={!playable.length} onClick={()=>{if(playable[0])void act(()=>play(playable[0],playable));}}><Play size={15} fill="currentColor"/>{artistView?"播放热门":"播放专辑"}</button>
   {startRadio&&<button className="entity-radio" disabled={!radioSeed||artistView&&section!=="library"&&loading&&!onlineRadio.length}
    onClick={()=>{if(radioSeed)void act(()=>startRadio(radioSeed,onlineRadio.length?onlineRadio:undefined));}}><Radio size={15}/>
    {onlineRadio.length?"启动在线电台":artistView?"启动本地电台":"启动电台"}</button>}
   {!isAndroidClient&&<button className="entity-queue" disabled={!playable.length} onClick={()=>void act(async()=>{for(const t of playable.slice(0,50))await enqueue(t);})}><ListPlus size={15}/>全部入队</button>}
   {artistView&&!isAndroidClient&&<button className="entity-bio-trigger" onClick={()=>setAbout(true)}><BookOpenText size={15}/>资料与简介</button>}
 </>;
 return <section className={`catalog-entity ${artistView?"catalog-artist-showcase":"catalog-album-showcase"}`} data-entity={kind} aria-label={kind==="artist"?"艺术家详情":"专辑详情"}>
  <div className="entity-topline">
   <div className="entity-topline-left">
    {back&&<button className="subpage-back-btn entity-back" aria-label="返回曲库" onClick={back}>{isAndroidClient?"‹ 返回":<><ArrowLeft size={16}/><span>返回</span></>}</button>}
    {!isAndroidClient&&<span className="entity-topline-kind">{kind==="album"?"ALBUM · 专辑":"ARTIST · 艺术家"}</span>}
   </div>
   <div className="subpage-header-actions entity-topline-actions">
    <button className="entity-about-button" aria-label="查看资料与来源" onClick={()=>setAbout(true)}>{isAndroidClient?<><Info size={17}/>资料</>:<><Ellipsis size={18}/><span>资料与来源</span></>}</button>
   </div>
  </div>
  <header className={`entity-header ${artistView?"artist-hero-banner":"album-hero-banner"}`}>
   <div className="entity-hero-art">
    {kind==="album"?<div className="editorial-album-sleeve" ref={albumSleeve} data-album-hero>{albumImage()}</div>
     :anchor&&profile.image_url?<div className="artist-portrait-frame"><Cover api={api} track={{...anchor,cover_url:profile.image_url}}/></div>
     :<div className="entity-portrait"><Disc3 size={48}/></div>}
   </div>
   <div className="entity-hero-copy">
    <div className="entity-badges">
     <small className="entity-eyebrow">{kind==="artist"?"艺术家":anchor?.source==="local"?"本地曲库":"专辑"}</small>
     {heroMeta.slice(0,3).map(tag=><span className="entity-meta-pill" key={tag}>{tag}</span>)}
    </div>
    <h1>{kind==="album"&&anchor&&!hasAlbum(anchor)?"未归属专辑":data?.name||title||(loading?"正在读取资料…":"音乐资料")}</h1>
    {artistView&&(profile.description
      ?<div className="artist-hero-bio">
        <p className="artist-hero-bio-text">{profile.description}</p>
        <button type="button" className="artist-hero-bio-expand" onClick={()=>setAbout(true)} aria-label="展开完整歌手简介">展开简介 ↗</button>
      </div>
      :!loading&&<div className="artist-hero-bio is-empty">
        <span className="muted">暂无歌手简介</span>
        <button type="button" className="artist-hero-bio-expand" onClick={()=>setAbout(true)} aria-label="查看或补充歌手资料">资料与来源 ↗</button>
      </div>)}
    {kind==="album"&&anchor&&<p className="entity-album-artist"><CatalogLink track={anchor}/></p>}
    <p className="entity-summary">
     {kind==="album"&&profile.release_date&&<span>{profile.release_date} · </span>}
     {typeof totalDisplayed==="number"&&`${totalDisplayed} 首歌曲`}
     {section!=="library"&&!!displayedPlatforms.length&&!!data?.local.total&&`${typeof totalDisplayed==="number"?" · ":""}已收录本地 ${data.local.total} 首`}
     {loading&&!displayedPlatforms.length&&section!=="library"&&(data?.local.total?" · 正在读取平台目录":"正在读取曲目")}
    </p>
    {!isAndroidClient&&<div className="entity-hero-actions">{heroActions}</div>}
    {isAndroidClient&&<div className="entity-android-actions">{heroActions}</div>}
   </div>
  </header>
  <nav className="entity-tabs" aria-label="曲目范围">
   <div className="entity-tab-pills">
    {[["all","全部曲目"],...(kind==="artist"?[["albums","专辑"]]:[]),...(data?.platforms.length?[["library",`本地曲库 · ${data.local.total}`]]:[])].map(([value,label])=><button key={value} aria-pressed={section===value} onClick={()=>setSection(value)}>{label}</button>)}
   </div>
   <div className="entity-actions">{section!=="albums"&&<CatalogSort label={remoteSorting?"平台曲目排序":"本地曲目排序"} value={remoteSorting?platformSort:sort} options={sortOptions} change={changeSort}/>}</div>
  </nav>
  {(error||actionError)&&<p className="notice" role="alert">{error||actionError}</p>}
  {section!=="library"&&platformChoices.length>1&&<nav className="entity-tabs artist-provider-tabs" aria-label="流媒体平台">
    {platformChoices.map(source=><button key={source.source} aria-pressed={activeProvider===source.source}
      onClick={()=>pickPlatform(source.source)}>{source.name||source.source}</button>)}
  </nav>}
  {artistView&&<ArtistAlbums key={`${id}:${albumProvider}`} api={api} artistID={id} activeProvider={albumProvider} libraryRevision={libraryRevision}
   presentation={section==="albums"?"full":section==="all"?"preview":"hidden"} onViewAll={()=>setSection("albums")}/>}
  {section!=="albums"&&<>
  {(section==="library"||(section==="all"&&(!!visibleLocal.length||!!data?.local.next_page)))&&<section className="entity-catalog-section">{(!isAndroidClient||!!data?.platforms.length)&&<div className="section-heading"><h2>本地曲库</h2><small>{data?.local.total??tracks.length} 首</small></div>}{rows(visibleLocal)}{!visibleLocal.length&&<p className="muted">本地曲库暂无曲目</p>}{paging(localPage,data?.local.next_page,setLocalPage)}</section>}
  {section!=="albums"&&<TrackBatchBar batch={batch} play={items=>play(items[0],items)} enqueue={async items=>{for(const track of items)await enqueue(track);}} cache={external?undefined:async items=>{for(const track of items)await api.cacheTrack(track.id);}} onError={error=>setActionError((error as Error).message)}/>}
  {section!=="library"&&displayedPlatforms.map(platform=><section key={platform.source} className="entity-catalog-section"><div className="section-heading"><h2>{platform.name||platform.source}</h2>{typeof platform.total==="number"&&<small>共 {platform.total} 首</small>}</div>{platform.notice&&<p className="muted">{platform.notice}</p>}{rows(platform.items, artistView&&platform.next_page?{artist_id:id,provider:platform.source,next_page:platform.next_page,sort:platformSort}:undefined)}{paging(platform.page??1,platform.next_page,n=>{setProvider(platform.source);setPage(n);})}</section>)}
  {section!=="library"&&!loading&&data&&!data.platforms.length&&!data.local.total&&<p className="muted">暂无可确认的平台目录</p>}
  </>}
  {versionTrack&&<Modal title={`${versionTrack.title} · 录音版本`} onClose={()=>setVersionTrack(undefined)}>
   <div className="entity-version-list">{versionsFor(versionTrack).map(track=><div key={track.id}>
    <div><strong>{track.title}</strong><small>{sourceLabel(track)} · {track.album||quality(track)}</small></div>
    <button type="button" disabled={!track.available} aria-label={`播放 ${sourceLabel(track)}版本`} onClick={()=>void act(async()=>{await play(track);setVersionTrack(undefined);})}>播放</button>
    <button type="button" onClick={()=>{setVersionTrack(undefined);details(track);}}>详情</button>
   </div>)}</div>
  </Modal>}
  {about&&<Modal title={kind==="artist"?"艺术家资料":"专辑资料"} onClose={()=>setAbout(false)} wide>
   <div className="detail-modal-layout">
    <div className="detail-modal-hero">
     <div className={`detail-modal-artwork ${artistView?"is-artist":"is-album"}`}>
      {kind==="album"
        ?albumImage()
        :anchor&&profile.image_url?<Cover api={api} track={{...anchor,cover_url:profile.image_url}}/>
        :<div className="detail-modal-avatar-fallback"><Disc3 size={30}/></div>}
     </div>
     <div className="detail-modal-hero-copy">
      <div className="detail-modal-badges">
       <span className="entity-meta-pill">{kind==="artist"?"艺术家":"专辑"}</span>
       {heroMeta.slice(0,4).map(tag=><span className="entity-meta-pill" key={tag}>{tag}</span>)}
      </div>
      <h2>{data?.name||title}</h2>
      {kind==="album"&&anchor&&<p className="muted"><CatalogLink track={anchor}/></p>}
      <div className="detail-modal-quick-actions">
       {canEdit&&<button type="button" onClick={()=>{setAbout(false);setEditing(true);}}><Pencil size={14}/>编辑资料</button>}
       <button type="button" className="primary" disabled={loading} onClick={()=>{force.current=true;setRevision(v=>v+1);if(artistView){refreshProfile.current=true;setProfileRevision(v=>v+1);}}}><RefreshCw size={14} className={loading?"spin":undefined}/>{loading?"正在更新…":"更新资料"}</button>
      </div>
     </div>
    </div>
    {Object.entries(facts).some(([key])=>!!profile[key])&&<section className="detail-modal-card">
     <h3>基本档案</h3>
     <dl className="detail-facts-grid">{Object.entries(facts).map(([key,label])=>profile[key]&&<div key={key} className="detail-fact-item"><dt>{label}</dt><dd>{profile[key]}</dd></div>)}</dl>
    </section>}
    <section className="detail-modal-card detail-bio-card">
     <div className="detail-card-header">
      <h3>{artistView?"艺术家简介":"专辑介绍"}</h3>
      {sourceName(artistProfile?.provenance?.description||data?.provenance?.description)&&<span className="detail-source-pill">来源：{sourceName(artistProfile?.provenance?.description||data?.provenance?.description)}</span>}
     </div>
     {profile.description
       ?<p className="entity-full-biography">{profile.description}</p>
       :<p className="muted">当前各资料源暂未提供详细文字简介，可尝试点击上方「更新资料」或切换资料来源。</p>}
    </section>
    {artistView&&<section className="detail-modal-card artist-profile-sources">
     <h3>资料来源偏好</h3>
     {profileError&&<p role="alert" className="notice">{profileError}</p>}
     <div className="artist-source-picker-grid">
      {(["image_url","description"] as const).map(field=>{
        const label=field==="image_url"?"头像":"简介";
        const selected=artistProfile?.selected_sources?.[field]||(artistProfile?.manual?.[field]!==undefined?"manual":"auto");
        const choices=sourceChoices.filter(item=>!!item.profile?.[field]||item.id===selected);
        return <label key={field} className="artist-source-picker">
          <div className="artist-source-picker-head"><span>{label}来源</span><small>{sourceName(artistProfile?.provenance?.[field])||"暂无已确认资料"}</small></div>
          {canEdit&&artistProfile&&<select aria-label={`${label}来源`} value={selected} disabled={profileBusy}
            onChange={event=>void updateProfileSource(field,event.target.value)}>
            <option value="auto">按设置优先级</option>
            {choices.map(item=><option key={item.id} value={item.id}>{item.name}</option>)}
            {(artistProfile.manual?.[field]!==undefined||selected==="manual")&&<option value="manual">自定义</option>}
            {selected!=="auto"&&selected!=="manual"&&!choices.some(item=>item.id===selected)&&<option value={selected}>{selected}（未启用）</option>}
          </select>}
        </label>;
      })}
     </div>
     {sourceChoices.some(item=>item.profile?.url)&&<div className="detail-external-links">
      {sourceChoices.filter(item=>item.profile?.url).map(item=><a key={item.id} href={item.profile!.url} rel="noreferrer" target="_blank"><ExternalLink size={13}/>{item.name}原始资料</a>)}
     </div>}
    </section>}
    <CatalogSources api={api} kind={kind} id={id} sources={data?.field_sources} provenance={data?.provenance} canEdit={canEdit} changed={()=>{setRevision(v=>v+1);if(artistView)setProfileRevision(v=>v+1);}}/>
   </div>
  </Modal>}
  {editing&&<MediaProfileEditor api={api} kind={kind} id={id} close={()=>setEditing(false)} saved={()=>{setRevision(v=>v+1);if(artistView)setProfileRevision(v=>v+1);}}/>}
 </section>;
}

function IconButtonLike({track,onClick}:{track:Track;onClick:()=>void}){
 return <button type="button" className="icon-button" title={`将 ${track.title} 加入队列`} aria-label={`将 ${track.title} 加入队列`} onClick={onClick}><ListPlus size={16}/></button>;
}
