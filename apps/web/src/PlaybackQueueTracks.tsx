import {useTrackSort} from "./TrackSort";
import {useEffect,useLayoutEffect,useState} from "react";
import type {RMusicClient,Zone} from "@r-music/sdk";
import {Cover} from "./components";
import {CatalogLink,hasAlbum} from "./CatalogLinks";
import {isAndroidClient} from "./native";
import {SongMenuButton,useSongCollectionActions} from "./SongCollection";
import {CacheSongButton} from "./CacheSongButton";
import {formatTime} from "./lyrics";
import {moveOrder,useTrackReorder} from "./useTrackReorder";
export function PlaybackQueueTracks({api,zone,play,updated,onError}:{api:RMusicClient;zone:Zone;play:(index:number)=>void;updated:(zone:Zone)=>void;onError:(e:unknown)=>void}){
 const [saving,setSaving]=useState(false),sorted=useTrackSort(zone.queue,"队列排序");
 const queueVersion=JSON.stringify([zone.id,zone.playback_id,zone.queue.map(t=>t.id)]);
 const [selecting,setSelecting]=useState(false),[selected,setSelected]=useState<Set<number>>(new Set());
 const collection=useSongCollectionActions();
 useEffect(()=>{setSelected(new Set());},[queueVersion]);
 const reorder=useTrackReorder({version:queueVersion,count:zone.queue.length,disabled:saving||selecting,onMove:(from,to)=>{setSaving(true);void api.post<Zone>(`/zones/${encodeURIComponent(zone.id)}/queue/reorder`,{expected_queue:zone.queue.map(t=>t.id),expected_playback_id:zone.playback_id,order:moveOrder(zone.queue.length,from,to)}).then(updated).catch(onError).finally(()=>setSaving(false));}});
 useLayoutEffect(()=>{
  const container=reorder.container.current,row=container?.querySelector<HTMLElement>(`[data-reorder-index="${zone.queue_index}"]`);
  if(!container||!row)return;
  container.scrollTop+=row.getBoundingClientRect().top-container.getBoundingClientRect().top-(container.clientHeight-row.clientHeight)/2;
 },[zone.id]);
 const applySortedOrder=()=>{
  if(saving||sorted.order==="default"||zone.queue.length<2)return;
  setSaving(true);
  void api.post<Zone>(`/zones/${encodeURIComponent(zone.id)}/queue/reorder`,{expected_queue:zone.queue.map(t=>t.id),expected_playback_id:zone.playback_id,order:sorted.indices}).then(next=>{sorted.reset();updated(next);}).catch(onError).finally(()=>setSaving(false));
 };
 const playNext=()=>{
  const picked=new Set(sorted.indices.filter(index=>selected.has(index)&&index!==zone.queue_index));
  if(saving||!picked.size)return;
  const order=zone.queue.flatMap((_,index)=>picked.has(index)?[]:index===zone.queue_index?[index,...picked]:[index]);
  setSaving(true);
  void api.post<Zone>(`/zones/${encodeURIComponent(zone.id)}/queue/reorder`,{expected_queue:zone.queue.map(t=>t.id),expected_playback_id:zone.playback_id,order})
    .then(next=>{updated(next);setSelected(new Set());}).catch(onError).finally(()=>setSaving(false));
 };
 const toggle=(index:number)=>setSelected(current=>{
   const next=new Set(current);
   if(next.has(index))next.delete(index);else next.add(index);
   return next;
 });
 return <><div className="queue-sort-bar">{sorted.control}{!selecting&&sorted.order!=="default"&&zone.queue.length>1&&<button type="button" className="queue-apply-sort" disabled={saving} onClick={applySortedOrder}>{saving?"应用中…":"设为播放顺序"}</button>}{zone.queue.length>0&&<button type="button" aria-pressed={selecting} onClick={()=>{setSelecting(!selecting);setSelected(new Set());}}>{selecting?"退出多选":"多选"}</button>}</div>
 {selecting&&<div className="track-batch-bar bulk-action-bar" aria-label="队列批量操作">
  <span>已选 {selected.size} 首</span>
  <button type="button" disabled={saving} onClick={()=>setSelected(selected.size===zone.queue.length?new Set():new Set(zone.queue.map((_,index)=>index)))}>{selected.size===zone.queue.length?"清空选择":"全选"}</button>
  <button type="button" disabled={saving||!sorted.indices.some(index=>selected.has(index)&&index!==zone.queue_index)} onClick={playNext}>移至下一首</button>
  {collection&&<button type="button" disabled={!selected.size||saving} onClick={()=>collection.addMany(sorted.indices.filter(index=>selected.has(index)).map(index=>zone.queue[index]))}>添加到歌单</button>}
 </div>}<div className="queue-tracks" ref={reorder.container} aria-busy={saving}>{sorted.indices.map(index=>{const track=zone.queue[index];return <div className={`queue-track ${zone.queue_index===index?"current":""} ${selecting?"track-batch-row":""}`} key={`${track.id}-${index}`} {...reorder.rowProps(index)}>{selecting?<input className="track-batch-checkbox" aria-label={`选择队列第 ${index+1} 首 ${track.title}`} type="checkbox" checked={selected.has(index)} onChange={()=>toggle(index)}/>:sorted.order==="default"&&reorder.handle(index,track.title)}<button className="queue-play" onClick={()=>selecting?toggle(index):play(index)}><Cover api={api} track={track}/><div><strong title={track.title}>{track.title}</strong><span><CatalogLink track={track}/>{hasAlbum(track)&&<> · <CatalogLink track={track} album/></>}</span></div></button><time>{formatTime(track.duration)}</time><CacheSongButton api={api} track={track} onError={onError}/>{!isAndroidClient&&<SongMenuButton track={track} current={zone.queue_index===index}/>}</div>;})}</div></>;
}
