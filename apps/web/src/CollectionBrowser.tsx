import {LibraryFilterBar,filterQuery,NewMusic,useReleaseClock,type LibraryFilters} from "./CatalogControls";
import {albumArtwork,type AlbumArtwork} from "./studio/albumFlight";
import {CatalogLink} from "./CatalogLinks";
import { useEffect, useRef, useState } from "react";
import { ChevronRight, UserRound } from "lucide-react";
import type { Album, Artist, Page, RMusicClient } from "@r-music/sdk";
import {Pagination,usePaging} from "./Pagination";
import { Cover, Empty, Modal } from "./components";
import {focusSelection} from "./LibraryFocusBar";

export function CollectionBrowser({
  api,
  kind,
  source,
  revision,
  select,
  onError,storage="",selectUnassigned,toolbarTarget,drawerTarget,canMerge=false,
}: {
  api: RMusicClient;
  kind: "albums" | "artists";
  source: string;storage?:string;
  revision: number;
  select: (id: string,name?:string,art?:AlbumArtwork) => void;
  onError: (error: unknown) => void;
  selectUnassigned?:()=>void;
  toolbarTarget?:HTMLElement|null;
  drawerTarget?:HTMLElement|null;
  canMerge?:boolean;
}) {
  const now=useReleaseClock();const[filters,setFilters]=useState<LibraryFilters>({});const filtersQuery=filterQuery(filters);
  const paging=usePaging("rmusic.page.collections:"+JSON.stringify([api.baseUrl,kind,source,storage,filtersQuery]));
  const [items, setItems] = useState<(Album | Artist)[]>([]);
  const [total, setTotal] = useState(0),[unassignedTotal,setUnassignedTotal]=useState(0);
  const [loading, setLoading] = useState(false);
  const [selecting, setSelecting] = useState(false), [picked, setPicked] = useState<Set<string>>(new Set());
  const [preview, setPreview] = useState<{revision:number;items:{id:string;name:string;source:string}[]}>();
  const [working, setWorking] = useState(false), [reload, setReload] = useState(0), [notice, setNotice] = useState("");
  const selected = items.filter(item => picked.has(item.id));
  const entity = kind === "albums" ? "专辑" : "歌手";
  const singular = kind === "albums" ? "album" : "artist";
  const toggle = (id: string) => setPicked(current => {
    const next = new Set(current);
    if (next.has(id)) next.delete(id); else next.add(id);
    return next;
  });
  useEffect(() => { setPicked(new Set()); setPreview(undefined); }, [api, kind, source, storage, filtersQuery, paging.page, paging.size]);

  async function merge(confirm = false) {
    const [root, ...others] = selected;
    if (!root || !others.length) return;
    setWorking(true);
    try {
      const value = await api.post<{revision:number;items:{id:string;name:string;source:string}[]}>(`/library/catalog/${singular}/${encodeURIComponent(root.id)}/merge`, {
        other_ids: others.map(item => item.id), ...(confirm && preview ? {expected_revision: preview.revision} : {}),
      });
      if (confirm) {
        setNotice(`已合并 ${value.items.length} 个${entity}条目`);
        setPreview(undefined); setPicked(new Set()); setSelecting(false); setReload(value => value + 1);
      } else setPreview(value);
    } catch (error) { onError(error); }
    finally { setWorking(false); }
  }
  const generation = useRef(0);
  const loadedQuery=useRef<{api:RMusicClient;key:string}|undefined>(undefined);
  useEffect(() => {
    const current = ++generation.current;
    const key=JSON.stringify([kind,source,paging.page,paging.size,storage,filtersQuery]);
    if(loadedQuery.current?.api!==api||loadedQuery.current.key!==key){setItems([]);setTotal(0);}
    loadedQuery.current={api,key};
    setLoading(true);
    const controller=new AbortController();
    api
      .request<Page<Album | Artist>&{unassigned_total?:number}>(`/library/${kind}?limit=${paging.size}&offset=${(paging.page-1)*paging.size}&source=${encodeURIComponent(source)}&storage=${storage}&${filtersQuery}`,{signal:controller.signal})
      .then((result) => {
        if (current !== generation.current) return;
        setItems(result.items);
        setTotal(result.total);setUnassignedTotal(result.unassigned_total||0);
        const pages=Math.max(1,Math.ceil(result.total/paging.size));if(paging.page>pages)paging.change(pages);
      })
      .catch(error=>{if(current===generation.current)onError(error);})
      .finally(() => {
        if (current === generation.current) setLoading(false);
      });
    return()=>{generation.current++;controller.abort();};
  }, [api, kind, source, revision, onError,paging.page,paging.size,storage,filtersQuery,reload]);
  if (!items.length&&!total&&!unassignedTotal && !filtersQuery)
    return (
      <Empty
        headline={
          loading
            ? "正在读取曲库…"
            : kind === "albums"
              ? "专辑会在这里汇聚"
              : "艺术家在音乐中相遇"
        }
        description="扫描曲库后自动整理，按名称分页浏览。"
      />
    );
  return (
    <>
      <LibraryFilterBar value={filters} change={setFilters} grouped toolbarTarget={toolbarTarget} drawerTarget={drawerTarget}
        focus={{api,query:new URLSearchParams({...filters,source,storage}).toString(),revision,value:focusSelection(filters.focus),change:selection=>setFilters(current=>({...current,focus:Object.keys(selection).length?JSON.stringify(selection):""}))}}/>
      <p className="muted collection-count">
        共 {total.toLocaleString()} 项 {kind==="albums"&&unassignedTotal>0&&(selectUnassigned?<button className="text-button" onClick={selectUnassigned}>未归属专辑 · {unassignedTotal} 首</button>:<small>未归属专辑 · {unassignedTotal} 首</small>)}
      </p>
      {canMerge && items.length > 0 && <div className="bulk-action-bar" role="region" aria-label={`${entity}批量操作`}>
        <button type="button" aria-pressed={selecting} disabled={working} onClick={() => {setSelecting(!selecting);setPicked(new Set());}}>{selecting ? "退出多选" : "多选"}</button>
        {selecting && <>
          <span>已选 {selected.length} 项</span>
          <button type="button" disabled={working} onClick={() => setPicked(selected.length === items.length ? new Set() : new Set(items.map(item => item.id)))}>{selected.length === items.length ? "清空选择" : "全选本页"}</button>
          <button type="button" disabled={working || selected.length < 2 || selected.length > 32} onClick={() => void merge()}>合并{entity}</button>
        </>}
      </div>}
      {notice && <p role="status">{notice}</p>}
      <div
        className={kind === "albums" ? "album-grid expanded" : "artist-list"}
      >
        {items.map((item) =>
          "title" in item ? (
            <button
              className={`album-item ${selecting && picked.has(item.id) ? "catalog-item-picked" : ""}`}
              key={item.id}
              aria-pressed={selecting ? picked.has(item.id) : undefined}
              onClick={event => selecting ? toggle(item.id) : select(item.id,item.title,albumArtwork(event.currentTarget,item.cover_url))}
            >
              {selecting && <span className="catalog-pick-indicator" aria-hidden="true">{picked.has(item.id) ? "✓" : ""}</span>}
              <Cover api={api} track={{ ...item, album: item.title }} />
              <strong>{item.title}</strong>
              <span className="album-card-meta"><small>{(item as Album & {release_date?:string}).release_date||"发行日期未知"} · 聆听 {(item as Album & {play_count?:number}).play_count||0} 次</small><NewMusic date={(item as Album & {release_date?:string}).release_date||""} now={now} album/></span>
              <span>
                {selecting ? item.artist : <CatalogLink track={{...item,album:item.title}}/>} · {item.track_count} 首
              </span>
            </button>
          ) : (
            <button key={item.id} aria-pressed={selecting ? picked.has(item.id) : undefined}
              className={selecting && picked.has(item.id) ? "catalog-item-picked" : undefined}
              onClick={() => selecting ? toggle(item.id) : select(item.id,item.name)}>
              <div className="artist-avatar">
                {item.image_url ? <Cover api={api} track={{cover_url:item.image_url,album:item.name,title:item.name}}/> : <UserRound />}
              </div>
              <div>
                <strong>{item.name}</strong>
                <span>{item.track_count} 首歌曲</span>
              </div>
              {selecting ? <span className="catalog-pick-indicator" aria-hidden="true">{picked.has(item.id) ? "✓" : ""}</span> : <ChevronRight />}
            </button>
          ),
        )}
      </div>
      <Pagination page={paging.page} size={paging.size} total={total} busy={loading} onChange={paging.change}/>
      {preview && <Modal title={`合并${entity}`} onClose={() => setPreview(undefined)} closeDisabled={working}>
        <p>确认这些条目对应同一{entity}。合并后共用资料页，原有曲目和聆听历史会保留。</p>
        <ul>{preview.items.map(item => <li key={item.id}>{item.name} · {item.source}</li>)}</ul>
        <div className="bulk-action-bar">
          <button type="button" className="primary" disabled={working} onClick={() => void merge(true)}>确认合并</button>
          <button type="button" disabled={working} onClick={() => setPreview(undefined)}>取消</button>
        </div>
      </Modal>}
    </>
  );
}
