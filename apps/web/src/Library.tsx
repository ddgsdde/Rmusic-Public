import {LibraryFilterBar,filterQuery,NewMusic,releaseDate,useReleaseClock,type LibraryFilters} from "./CatalogControls";
import {useTrackContextMenu} from "./TrackContextMenu";
import {useAlbumFlight} from "./studio/albumFlight";
import {CatalogDetail,type ArtistQueueContinuation} from "./CatalogDetail";
import {CatalogLink} from "./CatalogLinks";
import {RelatedCatalogButton} from "./RelatedCatalog";
import {CacheSongButton} from "./CacheSongButton";
import {SongButtons,useSongCollectionActions} from "./SongCollection";
import { useEffect, useRef, useState } from "react";
import {
  ArrowLeft,
  CheckSquare,
  ChevronRight,
  Download,
  ListPlus,
  Music2,
  Play,
  Search,
  Info,
  Square,
  X,
} from "lucide-react";
import type {
  Album,
  Page,
  ProviderManifest,
  RMusicClient,
  Track,
  Playlist,
} from "@r-music/sdk";
import { Cover, Empty, IconButton, quality } from "./components";
import { formatTime } from "./lyrics";
import {isCloudSearch,requestRevision} from "./libraryRequest";
import {Pagination,usePaging} from "./Pagination";
import {SaveSmartPlaylist} from "./SaveSmartPlaylist";
import {focusSelection} from "./LibraryFocusBar";
export function Library({
  api,
  query,
  source,
  albumId,
  artistId,
  revision,
  play,
  playArtist,
  startRadio,
  enqueue,
  onError,
  goSettings,
  provider,
  playingId,
  showDetails,
  browseAlbum,
  smartPlaylists=false,restricted=false,
  onPlaylistSaved=()=>{},
  editingPlaylist,
  storage="",folder="",catalogTitle,catalogCover,albumOrigin,onCloseCatalog,canEdit=false,albumStatus="",toolbarTarget,drawerTarget,
}: {
  api: RMusicClient;
  query: string;
  source: string;
  albumId: string;
  artistId: string;
  revision: number;
  play: (track: Track, list?: Track[]) => Promise<void>;
  playArtist?: (track: Track, list: Track[], tail: ArtistQueueContinuation, index: number) => Promise<void>;
  startRadio?: (track: Track, online?: Track[]) => Promise<void>;
  enqueue: (track: Track) => Promise<void>;
  onError: (error: unknown) => void;
  goSettings: () => void;
  provider?: ProviderManifest;
  playingId?: string;
  showDetails:(track:Track)=>void;
  browseAlbum:(id:string)=>void;
  smartPlaylists?:boolean;restricted?:boolean;
  onPlaylistSaved?:()=>void;
  editingPlaylist?:Playlist;
  albumStatus?:string;storage?:string;folder?:string;catalogTitle?:string;catalogCover?:string|null;albumOrigin?:DOMRect;onCloseCatalog?:()=>void;canEdit?:boolean;
  toolbarTarget?:HTMLElement|null;drawerTarget?:HTMLElement|null;
}) {
  const albumSleeve=useAlbumFlight(albumId,albumOrigin);
  const now=useReleaseClock();const[filters,setFilters]=useState<LibraryFilters>(()=>({
    album_status:albumStatus,focus:editingPlaylist?.smart_query?.focus?JSON.stringify(editingPlaylist.smart_query.focus):"",
  }));const filtersQuery=filterQuery(filters);
  const focus=focusSelection(filters.focus);
  const libraryScope=new URLSearchParams({q:query,source,album_id:albumId,artist_id:artistId,storage,folder});
  for(const [key,value] of new URLSearchParams(filtersQuery))libraryScope.set(key,value);
  const contextMenu=useTrackContextMenu();
  const collections=useSongCollectionActions();
  const [tracks, setTracks] = useState<Track[]>([]);
  const [total, setTotal] = useState(0);
  const [loading, setLoading] = useState(true);
  const paging=usePaging("rmusic.page.tracks:"+JSON.stringify([api.baseUrl,query,source,albumId,artistId,storage,folder,filtersQuery]));
  const [error, setError] = useState("");
  const scroll = useRef<HTMLDivElement>(null);
  const generation = useRef(0);
  const loadedQuery=useRef<{api:RMusicClient;key:string}|undefined>(undefined);
  const loadedAlbums=useRef<{api:RMusicClient;source:string}|undefined>(undefined);
  const dataRevision=editingPlaylist?revision:requestRevision(query,revision);
  const cloudSearch=!editingPlaylist&&!storage&&isCloudSearch(query,source,albumId,artistId);
  const [notice,setNotice]=useState("");
  const [albumPage,setAlbumPage]=useState<Page<Album>>({items:[],total:0});
  const [selecting,setSelecting]=useState(false),[pickedIds,setPickedIds]=useState<Set<string>>(()=>new Set());
  const pickedTracks=tracks.filter(t=>pickedIds.has(t.id));
  const togglePick=(id:string)=>setPickedIds(old=>{const next=new Set(old);if(next.has(id))next.delete(id);else next.add(id);return next;});
  const showAlbums=false;
  useEffect(()=>{
    if(!showAlbums)return;
    let active=true;
    const controller=new AbortController();
    if(loadedAlbums.current?.api!==api||loadedAlbums.current.source!==source)setAlbumPage({items:[],total:0});
    loadedAlbums.current={api,source};
    api.request<Page<Album>>(`/library/albums?limit=4&offset=0&source=${encodeURIComponent(source)}`,{signal:controller.signal})
      .then(page=>{if(active)setAlbumPage(page);})
      .catch(error=>{if(active)onError(error);});
    return()=>{active=false;controller.abort();};
  },[api,source,revision,showAlbums,onError]);
  useEffect(() => {
    if((albumId||artistId)&&!editingPlaylist&&!storage)return;
    const current = ++generation.current;
    const controller = new AbortController();
    const key=JSON.stringify([query,source,albumId,artistId,cloudSearch,paging.page,paging.size,storage,folder,filtersQuery]);
    const changed=loadedQuery.current?.api!==api||loadedQuery.current.key!==key;
    loadedQuery.current={api,key};
    setLoading(true);
    if(changed){setTracks([]);setTotal(0);}
    setError("");
    setNotice("");
    const timer = setTimeout(
      () => {
        const task =
          cloudSearch
            ? api
                .request<{
                  items: Track[];
                  notice?:string;
                }>(
                  source?`/providers/${encodeURIComponent(source)}/search?q=${encodeURIComponent(query)}`:`/search?q=${encodeURIComponent(query)}`,
                  {signal:controller.signal},
                )
                .then((r) => {if(current===generation.current)setNotice(r.notice||"");return { items: r.items, total: r.items.length };})
            : api.request<Page<Track>>(
                `/library/tracks?limit=${paging.size}&offset=${(paging.page-1)*paging.size}&q=${encodeURIComponent(query)}&source=${encodeURIComponent(source)}&album_id=${encodeURIComponent(albumId)}&artist_id=${encodeURIComponent(artistId)}&storage=${storage}&folder=${encodeURIComponent(folder)}&${filtersQuery}`,
                {signal:controller.signal},
              );
        task
          .then((result) => {
            if (current !== generation.current) return;
            setTracks(result.items);
            setTotal(result.total);
            if(!cloudSearch&&paging.page>Math.max(1,Math.ceil(result.total/paging.size)))paging.change(Math.max(1,Math.ceil(result.total/paging.size)));
            if(changed)scroll.current?.scrollTo(0, 0);
          })
          .catch((error) => {
            if (current === generation.current) {
              setError(error.message);
              if(changed){setTracks([]);setTotal(0);}
            }
          })
          .finally(() => {
            if (current === generation.current) setLoading(false);
          });
      },
      query ? 300 : 0,
    );
    return () => {
      ++generation.current;
      clearTimeout(timer);
      controller.abort();
    };
  }, [api, query, source, albumId, artistId, dataRevision, provider?.enabled, cloudSearch,paging.page,paging.size,storage,folder,filtersQuery]);
  if((albumId||artistId)&&!editingPlaylist&&!storage)return <CatalogDetail libraryRevision={revision} key={`${api.baseUrl}:${artistId||albumId}`} api={api} id={artistId||albumId} kind={artistId?"artist":"album"} title={catalogTitle} artwork={{cover:catalogCover,origin:albumOrigin}} playingId={playingId} back={onCloseCatalog} canEdit={canEdit} play={play} playArtist={playArtist} startRadio={startRadio} enqueue={enqueue} details={showDetails}/>;
  return (
    <div className="library-view">
      {storage&&(albumId||artistId)&&!editingPlaylist&&<>
        <div className="subpage-header">
          <div className="subpage-header-left">
            <button className="subpage-back-btn" onClick={onCloseCatalog}><ArrowLeft size={16}/><span>返回曲库浏览</span></button>
            {!albumId&&<h1 className="subpage-title">{catalogTitle||"艺术家曲目"}</h1>}
          </div>
          {albumId&&<div className="subpage-header-actions">
            <button className="primary" disabled={!tracks.length} onClick={()=>tracks.length&&void play(tracks[0],tracks).catch(onError)}><Play size={15}/> 播放专辑</button>
            <button disabled={!tracks.length} onClick={()=>void (async()=>{for(const track of tracks)await enqueue(track);})().catch(onError)}>加入队列</button>
          </div>}
        </div>
        {albumId&&<header className="editorial-album-hero">
          <div ref={albumSleeve} className="editorial-album-sleeve" data-album-hero><Cover api={api} track={{title:catalogTitle||tracks[0]?.album||"",album:catalogTitle||tracks[0]?.album||"",cover_url:catalogCover||tracks[0]?.cover_url}}/></div>
          <div><small>{storage==="cache"?"流媒体完整缓存":storage==="local"?"目录扫描":"本地专辑"}{tracks[0]&&` · ${quality(tracks[0])}`}</small>
            <h1>{catalogTitle||tracks[0]?.album||"专辑"}</h1>
            <p>{tracks[0]&&<CatalogLink track={tracks[0].album_artist&&tracks[0].album_artist!==tracks[0].artist?{artist:tracks[0].album_artist,album:tracks[0].album}:tracks[0]}/>} {total>0&&` · ${total} 首`}</p>
          </div>
        </header>}
      </>}
      {showAlbums && albumPage.items.length > 0 && (
        <section className="recent-albums">
          <div className="section-heading">
            <h2>专辑一览</h2>
            <span className="muted">
              {albumPage.total.toLocaleString()} 张<ChevronRight size={15} />
            </span>
          </div>
          <div className="album-grid">
            {albumPage.items.map((album) => (
              <button
                className="album-item"
                key={album.id}
                aria-label={`浏览专辑 ${album.title}`}
                onClick={() => browseAlbum(album.id)}
              >
                <Cover api={api} track={{ ...album, album: album.title }} />
                <strong>{album.title}</strong>
                <span><CatalogLink track={{...album,album:album.title}}/></span>
                <span className="album-play">
                  <ChevronRight size={21} />
                </span>
              </button>
            ))}
          </div>
        </section>
      )}
      <section className="track-section">
        {!cloudSearch&&!editingPlaylist&&!albumId&&<LibraryFilterBar value={filters} change={setFilters}
          toolbarTarget={!(albumId||artistId)?toolbarTarget:undefined}
          drawerTarget={!(albumId||artistId)?drawerTarget:undefined}
          focus={!albumId?{api,query:libraryScope.toString(),revision:dataRevision,value:focus,change:selection=>setFilters(current=>({...current,focus:Object.keys(selection).length?JSON.stringify(selection):""}))}:undefined}/>}
        <div className="section-heading">
          <h2>
            {query
              ? "搜索结果"
              : albumId
                ? "曲目"
                : artistId
                  ? catalogTitle||"艺术家曲目"
                  : "曲库曲目"}
          </h2>
          <span className="muted">
            {loading ? "正在搜索…" : `${total.toLocaleString()} 首`}
          </span>
          {(albumId||artistId)&&tracks[0]&&<RelatedCatalogButton api={api} track={tracks[0]} play={play} enqueue={enqueue} initialKind={artistId?"artist":"album"}/>}
          {tracks.length>0&&!cloudSearch&&<button type="button" className={`library-select-toggle ${selecting?"selected":""}`} onClick={()=>{setSelecting(v=>!v);setPickedIds(new Set());}}><CheckSquare size={15}/>{selecting?"退出多选":"多选"}</button>}
          {smartPlaylists&&!cloudSearch&&!filterQuery({...filters,focus:""})&&<SaveSmartPlaylist key={`${editingPlaylist?.id||""}:${query}:${source}:${albumId}:${artistId}`} api={api} playlist={editingPlaylist}
            query={{...editingPlaylist?.smart_query,q:query,source,album_id:albumId,artist_id:artistId,storage:storage||undefined,focus:Object.keys(focus).length?focus:undefined}}
            onError={onError} onSaved={onPlaylistSaved}/>}
        </div>
        {selecting&&tracks.length>0&&<div className="bulk-action-bar" role="region" aria-label="批量操作">
          <span>已选 {pickedTracks.length} 首</span>
          <button type="button" onClick={()=>setPickedIds(pickedTracks.length===tracks.length?new Set():new Set(tracks.map(t=>t.id)))}>{pickedTracks.length===tracks.length?"全不选":"全选本页"}</button>
          <button type="button" className="primary" disabled={!pickedTracks.length} onClick={()=>{if(pickedTracks[0])void play(pickedTracks[0],pickedTracks).catch(onError);}}><Play size={14}/>播放所选</button>
          <button type="button" disabled={!pickedTracks.length} onClick={()=>void (async()=>{for(const t of pickedTracks)await enqueue(t);setNotice(`已加入 ${pickedTracks.length} 首到播放队列`);setSelecting(false);setPickedIds(new Set());})().catch(onError)}><ListPlus size={14}/>加入队列</button>
          {collections&&<button type="button" disabled={!pickedTracks.length} onClick={()=>collections.addMany(pickedTracks)}>添加到歌单</button>}
          <button type="button" disabled={!pickedTracks.some(t=>t.source!=="local")} onClick={()=>void (async()=>{let count=0;for(const t of pickedTracks)if(t.source!=="local"){await api.cacheTrack(t.id);count++;}setNotice(`已提交 ${count} 首离线缓存任务`);setSelecting(false);setPickedIds(new Set());})().catch(onError)}><Download size={14}/>批量缓存</button>
          <button type="button" className="icon-button" aria-label="关闭批量选择" onClick={()=>{setSelecting(false);setPickedIds(new Set());}}><X size={16}/></button>
        </div>}
        {source && source !== "local" && !provider?.enabled && (
          <div className="notice">
            {provider?.name || source} 插件尚未启用。
            <button className="text-button" onClick={goSettings}>
              前往设置
            </button>
          </div>
        )}
        {error && <div className="form-error">{error}</div>}
        {notice&&<p className="notice">{notice}</p>}
        {!loading && !tracks.length ? (
          <Empty
            icon={query ? <Search /> : <Music2 />}
            headline={query ? "没有找到这首音乐" : folder?"此文件夹下没有直属音乐文件":"你的音乐库，等待第一首歌"}
            description={
              query
                ? "试试歌曲名、艺术家、拼音或其他音源。"
                : folder?"可继续浏览上方子文件夹。":restricted?"当前授权范围内暂无音乐，请联系管理员调整音源权限。":"添加本地音乐目录，或连接音源。"
            }
            action={
              !restricted&&!query&&!folder ? (
                <button className="primary" onClick={goSettings}>
                  添加音乐源
                </button>
              ) : undefined
            }
          />
        ) : (
          <>
            <div className="track-table-header">
              <span>曲目</span>
              <span>艺术家</span>
              <span>专辑</span>
              <span>音质</span>
              <span>时长</span>
              <span />
            </div>
            <div className="track-scroll" ref={scroll} aria-label="曲目列表">
              <div className="track-page">
                {tracks.map((track) => {
                  return (
                    <div
                      className={`track-row ${playingId === track.id ? "current" : ""} ${track.available ? "" : "unavailable"} ${selecting&&pickedIds.has(track.id)?"picked":""}`}
                      key={track.id} onContextMenu={e=>contextMenu?.(e,track)}
                    >
                      <button
                        className="track-title"
                        onClick={() => selecting?togglePick(track.id):play(track, tracks)}
                        title={selecting?`选择 ${track.title}`:`播放 ${track.title}`}
                      >
                        {selecting&&<span className="track-pick-box" aria-hidden="true">{pickedIds.has(track.id)?<CheckSquare size={17}/>:<Square size={17}/>}</span>}
                        <Cover api={api} track={track} />
                        <span><strong className="track-name-line">{track.title} <NewMusic date={releaseDate(track)} now={now}/></strong><small className="mobile-track-artist"><CatalogLink track={track}/></small><small className="track-catalog-facts">{releaseDate(track)||"发行日期未知"} · 聆听 {(track.provider_data as any)?.catalog_display?.play_count??0} 次 · {track.source==="local"?"本地文件":provider?.name||track.source}</small></span>
                        {!selecting&&<Play className="row-play" size={16} />}
                      </button>
                      <span className="track-artist" title={track.artist}>
                        <CatalogLink track={track}/>
                      </span>
                      <span className="track-album" title={track.album}>
                        <CatalogLink track={track} album/>
                      </span>
                      <span className="track-quality" title={quality(track)}>
                        {quality(track)}
                      </span>
                      <time>{formatTime(track.duration)}</time>
                      <div className="row-actions"><SongButtons track={track}/>
                        <IconButton
                          label={`添加 ${track.title} 到队列`}
                          onClick={() => enqueue(track)}
                        >
                          <ListPlus size={17} />
                        </IconButton>
                        <IconButton label={`关于 ${track.title}`} onClick={()=>showDetails(track)}><Info size={17}/></IconButton>
                        <CacheSongButton api={api} track={track} onError={onError}/>
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          </>
        )}
      </section>
      {!cloudSearch&&<Pagination page={paging.page} size={paging.size} total={total} busy={loading} onChange={paging.change}/>}
    </div>
  );
}
