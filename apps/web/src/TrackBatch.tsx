import "./LibraryWorkspace.css";
import {useEffect, useState} from "react";
import type {Track} from "@r-music/sdk";
import {useSongCollectionActions} from "./SongCollection";

export function useTrackBatch(tracks: Track[], scope: string) {
  const [selecting, setSelecting] = useState(false);
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const entries = [...new Map(tracks.filter(track => track.available).map(track => [track.id, track])).values()];
  const selected = entries.filter(track => picked.has(track.id));
  useEffect(() => {setPicked(new Set()); setSelecting(false);}, [scope]);
  function toggle(id: string) {
    setPicked(current => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id); else next.add(id);
      return next;
    });
  }
  return {
    selecting, selected, picked,
    toggle,
    count: entries.length,
    toggleAll: () => setPicked(selected.length === entries.length ? new Set() : new Set(entries.map(track => track.id))),
    toggleMode: () => {setSelecting(!selecting); setPicked(new Set());},
  };
}

type Batch = ReturnType<typeof useTrackBatch>;
export function TrackPick({batch, track}: {batch: Batch; track: Track}) {
  if (!batch.selecting) return null;
  return <input className="track-batch-checkbox" type="checkbox" aria-label={`选择 ${track.title}`} checked={batch.picked.has(track.id)}
    disabled={!track.available} onChange={() => batch.toggle(track.id)}/>;
}

type Action = (tracks: Track[]) => Promise<unknown>;
export function TrackBatchBar({batch, play, enqueue, cache, remove, removeLabel = "移出歌单", onError}: {
  batch: Batch; play?: Action; enqueue?: Action; cache?: Action; remove?: Action; removeLabel?: string; onError: (error: unknown) => void;
}) {
  const [busy, setBusy] = useState(false);
  const collection = useSongCollectionActions();
  if (!batch.count) return null;
  const selected = batch.selected;
  const cacheable = selected.filter(track => track.source !== "local");
  async function run(action: Action, entries = selected) {
    setBusy(true);
    try { await action(entries); }
    catch (error) { onError(error); }
    finally { setBusy(false); }
  }
  return <div className="track-batch-bar bulk-action-bar" role="region" aria-label="曲目批量操作">
    <button type="button" aria-pressed={batch.selecting} disabled={busy} onClick={batch.toggleMode}>{batch.selecting ? "退出多选" : "多选"}</button>
    {batch.selecting && <>
      <span>已选 {selected.length} 首</span>
      <button type="button" disabled={busy} onClick={batch.toggleAll}>{selected.length === batch.count ? "清空选择" : "全选本页"}</button>
      {play && <button type="button" disabled={busy || !selected.length} onClick={() => void run(play)}>播放所选</button>}
      {enqueue && <button type="button" disabled={busy || !selected.length} onClick={() => void run(enqueue)}>加入队列</button>}
      {collection && <button type="button" disabled={busy || !selected.length} onClick={() => collection.addMany(selected)}>添加到歌单</button>}
      {cache && <button type="button" disabled={busy || !cacheable.length} onClick={() => void run(cache, cacheable)}>缓存入库</button>}
      {remove && <button type="button" disabled={busy || !selected.length} onClick={() => void run(remove)}>{removeLabel}</button>}
    </>}
  </div>;
}
