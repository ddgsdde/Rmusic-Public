import type {Playlist} from "@r-music/sdk";

export function PlaylistConflictResolution({playlist,busy,resolve}:{playlist:Playlist;busy:boolean;resolve:(choice:"cloud"|"local")=>Promise<void>}){
 const conflict=playlist.sync?.conflict;
 if(!conflict)return null;
 return <div className="playlist-conflict" aria-busy={busy}>
  <p role="status">{conflict.reason}</p>
  <p>Core 版本 · {conflict.local.name} · {conflict.local.track_ids.length} 首</p>
  <p>云端版本 · {conflict.cloud.name} · {conflict.cloud.track_ids.length} 首</p>
  <p className="fine-print">保留 Core 版本会同步音源支持的修改。采用云端版本会更新 Core 副本，并保留本地文件和其他音源的歌曲。</p>
  <div className="form-actions">
   <button disabled={busy} onClick={()=>void resolve("cloud")}>采用云端版本</button>
   <button className="primary" disabled={busy||!playlist.sync?.capabilities.length} onClick={()=>void resolve("local")}>保留 Core 版本</button>
  </div>
 </div>;
}
