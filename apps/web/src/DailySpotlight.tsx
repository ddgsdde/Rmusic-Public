import {useRef, useState, type CSSProperties} from "react";
import {AudioLines, ChevronRight, Play, RefreshCw} from "lucide-react";
import type {RMusicClient, Track} from "@r-music/sdk";
import {Cover} from "./components";
import {SongButtons} from "./SongCollection";
import {useTrackContextMenu} from "./trackMenuContext";
import type {Picks, useDailyPlaylist} from "./PersonalRecommendations";
import "./DailySpotlight.css";

const colors = ["#c5edf6", "#e7dffe", "#ffdfc1", "#d9ecce", "#fce1e4", "#d7e2fa"];
export function DailySpotlight({api, daily, play, canPlay, onOpen, onError, current, playing, openStage}: {
  api: RMusicClient;
  daily: ReturnType<typeof useDailyPlaylist>;
  play: (track: Track, tracks: Track[]) => Promise<void>;
  canPlay: boolean;
  onOpen: (picks: Picks) => void;
  onError: (error: unknown) => void;
  current?: Track | null;
  playing?: boolean;
  openStage?: () => void;
}) {
  const {result, error, retry} = daily;
  const [page, setPage] = useState(0);
  const menu = useTrackContextMenu();
  const rail = useRef<HTMLDivElement>(null);
  const items = result?.items?.filter(t => t.available !== false) ?? [];
  const offset = page * 3 % (items.length || 1);
  const queue = [...items.slice(offset), ...items.slice(0, offset)];
  const start = (t: Track) => void play(t, queue).catch(onError);
  return <section className="dailyBox" aria-label="今日推荐">
    <div className="recommendHead">
      <button className="todays" disabled={!result} onClick={() => result && onOpen({...result, items: queue})}>
        今日推荐<ChevronRight size={18}/>
      </button>
      <button className="startAll" disabled={!canPlay || !queue.length} onClick={() => start(queue[0])}>
        <Play size={12} fill="currentColor"/>播放全部
      </button>
      {current && openStage && <button className="resumeDaily" onClick={openStage}>{playing ? "正在播放" : "继续聆听"}</button>}
      {queue.length > 3 && <button className="swapSongs" onClick={() => {
        setPage(p => p + 1);
        if (rail.current) rail.current.scrollLeft = 0;
      }}><RefreshCw key={page} size={15} className={page ? "turn" : ""}/>换一批</button>}
    </div>
    {!queue.length && <div className="dailyEmpty" role="status">{error ? "暂时无法读取" : result ? "暂无可用曲目" : "正在选曲…"}
      {(error || result) && <button onClick={() => retry(v => v + 1)}>重试</button>}
    </div>}
    <div className="dailyRail" ref={rail}>
      {queue.slice(0, 3).map((t, i) => {
        const hearing = current?.id === t.id && playing;
        const reason = result?.reasons?.[t.id];
        return <div className={hearing ? "recTile hearing" : "recTile"} key={t.id}
          style={{"--wash": colors[(offset + i) % colors.length], "--n": i} as CSSProperties}
          onContextMenu={event => menu?.(event, t)}>
          <button className="playSong" disabled={!canPlay} aria-label={"播放 " + t.title} onClick={() => start(t)}>
            <div className="recFrame"><div className="discBack"><div className="discSpin"/></div><Cover api={api} track={t}/></div>
            <div className="songTitle">
              <b title={t.title}>{t.title}</b><span title={t.artist}>{t.artist}</span>
              {reason && <small title={reason}><AudioLines size={13}/><span>{reason}</span></small>}
            </div>
            <span className="tilePlay"><Play size={15} fill="currentColor"/></span>
          </button>
          <div className="tileLike"><SongButtons track={t} mode="like"/></div>
        </div>;
      })}
    </div>
  </section>;
}
