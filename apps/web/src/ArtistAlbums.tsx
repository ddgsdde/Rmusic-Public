import {CatalogSort,NewMusic,useReleaseClock} from './CatalogControls';
import {useEffect, useState, useRef} from 'react';
import type {RMusicClient} from '@r-music/sdk';
import {albumArtwork} from "./studio/albumFlight";
import {Cover} from './components';
import {useCatalogNavigation} from './CatalogLinks';

type Album = {id: string; title: string; source: string; cover_url?: string; release_date?: string; track_count?: number};
type Page = {source?: string; name?: string; items: Album[]; total?: number; page?: number; next_page?: number; notice?: string;sorts?:string[]};
type Catalog = {local: Page; platforms: Page[]};
export function ArtistAlbums({api,artistID,activeProvider,libraryRevision=0,presentation="full",onViewAll}:{
  api:RMusicClient;artistID:string;activeProvider?:string;libraryRevision?:number;
  presentation?:"preview"|"full"|"hidden";onViewAll?:()=>void;
}) {
  const now=useReleaseClock();const[sort,setSort]=useState("default"),[localSort,setLocalSort]=useState("added");
  const navigation = useCatalogNavigation();
  const force = useRef(false);
  const [data,setData]=useState<Catalog>(),[featured,setFeatured]=useState<Catalog>();
  const [localPage,setLocalPage] = useState(1);
  const [page, setPage] = useState(1), [provider, setProvider] = useState('');
  const [revision, setRevision] = useState(0), [error, setError] = useState(''), [busy, setBusy] = useState(false);
  useEffect(() => {
    const abort = new AbortController(); setBusy(true); setError('');
    const query = new URLSearchParams({page: String(page), provider: provider || activeProvider || "", sort, local_sort:localSort, refresh: String(force.current)}); force.current = false;
    if(activeProvider!==undefined){query.set("artist_view","true");query.set("local_page",String(localPage));}
    api.request<Catalog>(`/library/catalog/artist/${encodeURIComponent(artistID)}/albums?${query}`, {signal: abort.signal})
      .then(value => {
        if(abort.signal.aborted)return;
        setData(value);
        if(page===1&&localPage===1&&sort==="default"&&localSort==="added")setFeatured(value);
      })
      .catch(e => {if (!abort.signal.aborted) setError(e.message);})
      .finally(() => {if (!abort.signal.aborted) setBusy(false);});
    return () => abort.abort();
  }, [api, artistID, page, provider, revision,sort,localSort,activeProvider,localPage,libraryRevision]);
  function albumCard(album:Album){
    return <button key={album.id} className="artist-album-card" onClick={event=>navigation?.browse('album',album.id,album.title,albumArtwork(event.currentTarget,album.cover_url))} aria-label={`打开专辑 ${album.title}`}>
      <Cover api={api} track={{cover_url:album.cover_url,title:album.title,album:album.title}}/>
      <strong>{album.title}</strong>
      <span className="album-card-meta"><small>{album.release_date||album.source}{album.track_count?` · ${album.track_count} 首`:""}</small><NewMusic date={album.release_date||""} now={now} album/></span>
    </button>;
  }
  const platforms=(value?:Catalog)=>value?.platforms.filter(item=>!activeProvider||activeProvider===item.source)
    .slice(0,activeProvider===undefined?undefined:1)||[];
  if(presentation==="hidden")return null;
  if(presentation==="preview"){
    const local=featured?.local.items||[],online=platforms(featured).flatMap(item=>item.items);
    const albums=[...new Map([...local.slice(0,3),...online,...local.slice(3)].map(album=>[album.id,album])).values()].slice(0,6);
    return albums.length>0?<section className="artist-featured-releases" aria-labelledby="artist-featured-heading">
      <div className="section-heading"><h2 id="artist-featured-heading">热门发行与精选专辑</h2><button type="button" className="text-button" onClick={onViewAll}>查看全部专辑 →</button></div>
      <div className="artist-featured-rail">{albums.map(albumCard)}</div>
    </section>:null;
  }
  function group(value: Page, title: string, source: string) {
    const current = value.page || 1;
    return <section key={source} className="artist-discography">
      <div className="section-heading"><h2>{title}</h2><CatalogSort label={source==="local"?"本地专辑排序":"平台专辑排序"} value={source==="local"?localSort:sort} options={source==="local"?["added","title","title_desc","release_new","release_old","plays"]:value.sorts||["default"]} change={v=>{if(source==="local"){setLocalSort(v);setLocalPage(1);}else{setSort(v);setPage(1);}}}/>{typeof value.total==="number" && <small>{value.total} 张</small>}</div>
      {value.notice && <p className="muted">{value.notice}</p>}
      <div className="artist-album-grid">{value.items.map(albumCard)}</div>
      {(current > 1 || value.next_page) && <div className="entity-paging">
        <button disabled={busy || current === 1} onClick={() => {if(source==="local"&&activeProvider!==undefined)setLocalPage(current-1);else{setProvider(source);setPage(current-1);}}}>上一页</button><small>第 {current} 页</small>
        <button disabled={busy || !value.next_page} onClick={() => {if(source==="local"&&activeProvider!==undefined)setLocalPage(value.next_page!);else{setProvider(source);setPage(value.next_page!);}}}>下一页</button>
      </div>}
    </section>;
  }
  return <div>
    <div className="section-heading"><h2>专辑</h2><div className="section-heading-actions"><button disabled={busy} onClick={() => {force.current = true; setRevision(n => n + 1);}}>更新专辑</button></div></div>
    {busy && <p role="status">正在读取专辑…</p>}{error && <p role="alert">{error}</p>}
    {!!data?.local.total && group(data.local, '本地曲库专辑', 'local')}
    {platforms(data).map(value => group(value, value.name || value.source || '平台专辑', value.source || ''))}
    {!busy && data && !data.local.items.length && data.platforms.every(p => !p.items.length) && <p className="muted">暂无可确认的专辑</p>}
  </div>;
}
