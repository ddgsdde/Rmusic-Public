import type { ProviderPlaylistTracks, Track } from "@r-music/sdk";

export const PLAYLIST_TRACK_LIMIT = 10000;

export async function collectPlaylistTracks(
  getPage: (
    page: number,
    signal?: AbortSignal,
  ) => Promise<ProviderPlaylistTracks>,
  signal: AbortSignal,
  onProgress: (count: number, total: number) => void,
  limit = PLAYLIST_TRACK_LIMIT,
  visit?: (page:number,offset:number,items:Track[])=>void,
) {
  const tracks: Track[] = [];
  const visited = new Set<number>();
  let page: number | null = 1;
  let total = 0;
  let playlist:string|undefined,exact:number|undefined;
  let pageLocal=false;
  while (page !== null) {
    signal.throwIfAborted();
    if (visited.has(page))
      throw new Error("音源返回了重复分页，已停止读取歌单。");
    visited.add(page);
    const result = await getPage(page, signal);
    signal.throwIfAborted();
    if(visited.size>1000)throw new Error("歌单分页过多，未更改队列。");
    if(!result.playlist_id||playlist&&playlist!==result.playlist_id||
       !Number.isSafeInteger(result.total)||result.total<0||
       !Array.isArray(result.items)||result.items.some(t=>!t?.id)||
       result.next_page!==null&&(!Number.isSafeInteger(result.next_page)||result.next_page<1))
      throw new Error("歌单分页信息不完整，未更改队列。");
    playlist=result.playlist_id;
    pageLocal ||= result.total_known===false || result.total_known==null&&page===1&&result.next_page!==null&&result.total<=result.items.length;
    if(result.total_known===true){
      if(exact!==undefined&&exact!==result.total)throw new Error("歌单内容发生变化，请刷新重试。");
      exact=result.total;
    }
    const count=tracks.length+result.items.length;
    if(exact!==undefined&&(count>exact||result.next_page===null&&count!==exact||result.next_page!==null&&count>=exact))
      throw new Error("平台返回的曲目数量不完整，未更改队列。");
    total = exact??(pageLocal?result.next_page===null?count:0:result.total);
    visit?.(page,tracks.length,result.items);
    const remaining = limit - tracks.length;
    tracks.push(...result.items.slice(0, remaining));
    onProgress(tracks.length, total);
    if (
      result.items.length > remaining ||
      (tracks.length === limit && result.next_page !== null)
    )
      return { tracks, total, truncated: true };
    page = result.next_page;
  }
  return { tracks, total, truncated: false };
}

/** Keep repeated tracks distinct. Only resolve an occurrence after the final cursor. */
export async function readQueue(
 getPage:Parameters<typeof collectPlaylistTracks>[0],signal:AbortSignal,playlist:string,
 progress:Parameters<typeof collectPlaylistTracks>[2],choice?:{page:number;row:number;id:string}
){
 let index=choice?-1:0;
 const result=await collectPlaylistTracks(async(page,token)=>{
   const data=await getPage(page,token);
   if(data.playlist_id!==playlist)throw new Error("歌单已变化，请刷新重试。");
   return data;
 },signal,progress,PLAYLIST_TRACK_LIMIT,(page,offset,items)=>{
   if(choice?.page===page&&items[choice.row]?.id===choice.id&&items[choice.row].available)index=offset+choice.row;
 });
 if(result.truncated||result.total>result.tracks.length||index<0)throw new Error("歌单未完整读取或歌曲位置已变化，请刷新后重试。");
 signal.throwIfAborted();
 const start=result.tracks.slice(0,index).filter(t=>t.available).length;
 const items=result.tracks.filter(t=>t.available);
 if(!items.length)throw new Error("歌单里暂无可播放的歌曲。");
 return {items,start};
}
