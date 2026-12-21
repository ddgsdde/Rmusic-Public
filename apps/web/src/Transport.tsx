import {GroupOutputButton} from "./GroupOutputControls";
import {MiniLyricTitle,type MiniLyricsOptions} from "./PlayerLyrics";
import {PlaybackButton} from "./PlaybackButton";
import {MuteButton,outputMute,VolumeControl} from "./VolumeControl";
import {artistNames,CatalogLink} from "./CatalogLinks";
import {SongButtons} from "./SongCollection";
import {
  ArrowRightLeft,
  Speaker,
  ChevronDown,
  ListMusic,
  Moon,
  Repeat,
  Repeat1,
  Shuffle,
  SkipBack,
  SkipForward,
  Info,
} from "lucide-react";
import type { RMusicClient, Zone, Endpoint } from "@r-music/sdk";
import { Cover, IconButton } from "./components";
import { SeekSlider } from "./SeekSlider";
import {SignalLight} from "./SignalLight";
import type {SignalGrade} from "./signalGrade";
import {zoneHasTransferablePlayback} from "./PlaybackTransfer";
export function Transport({
  api,
  inert=false,
  mobile=false,
  endpoint,
  outputLabel,
  zone,
  position,
  bufferedEnd,
  miniLyrics,
  playing,
  waiting=false,
  resumeRequired=false,
  sleepLabel,
  onSleepTimer,
  command,
  patchZone,
  seek,
  showPlayer,
  showQueue,
  busy,
  showZones,showTransfer,showSignal,resolution,showDetails,grade,onError,
}: {
  api: RMusicClient;
  inert?:boolean;
  mobile?:boolean;
  endpoint?: Endpoint;
  outputLabel?:string;
  zone?: Zone;
  position: number;
  bufferedEnd?: number;
  miniLyrics?: MiniLyricsOptions;
  playing: boolean;
  waiting?:boolean;
  resumeRequired?:boolean;
  sleepLabel?:string;
  onSleepTimer?:()=>void;
  command: (action: string, body?: unknown) => Promise<void>;
  patchZone: (patch: Partial<Zone>) => Promise<void>;
  seek: (position: number) => void;
  showPlayer: () => void;
  showQueue: () => void;
  notify: (message: string) => void;
  onError: (error: unknown) => void;
  busy: boolean;
  showZones?:()=>void;showTransfer?:()=>void;showSignal:()=>void;resolution?:string;showDetails:()=>void;
  grade:SignalGrade;
}) {
  const track = zone?.track;
  const mute = outputMute(zone,endpoint);
  const toggleMute = () => void patchZone({muted:!mute.muted});
  const preparing = zone?.preparing?.status === "downloading" ? zone.preparing : undefined;
  const prepPct = preparing?.total_bytes ? Math.min(100, Math.round(100 * preparing.downloaded_bytes / preparing.total_bytes)) : null;
  const prepLabel = preparing ? `正在完整下载${prepPct !== null ? ` ${prepPct}%` : ""}…` : resumeRequired ? "点击继续播放" : waiting ? "等待设备播放…" : undefined;
  return (
    <footer className="transport" data-empty={!track && !preparing} data-preparing={!!preparing || undefined} inert={inert||undefined}>
      <div className="mobile-mini-progress" aria-hidden="true" style={{"--played":`${Math.max(0,Math.min(100,preparing?(prepPct??0):(track?.duration?100*position/track.duration:0)))}%`} as React.CSSProperties}>
        {bufferedEnd !== undefined && !!track?.duration && !preparing && <span className="mobile-mini-buffered" style={{width:`${100 * bufferedEnd / track.duration}%`}}/>}
        <i/>
      </div>
      <div className="now-playing">
        <button className="now-playing-info" onClick={showPlayer}>
          <Cover api={api} track={track} />
          <div>
            {miniLyrics&&track?<MiniLyricTitle key={track.id} api={api} track={track}
              position={position} playbackId={zone?.playback_id??undefined} playing={playing&&!waiting&&!inert} options={miniLyrics}/>
              :<strong>{preparing?.title || track?.title || "还没有正在播放的音乐"}</strong>}
            <span>{prepLabel ?? (track?(mobile?<>{miniLyrics&&<>{track.title} · </>}{artistNames(track).join(" · ")}</>:<CatalogLink track={track} separator=" · "/>):"从音乐库开始聆听")}</span>
          </div>
        </button>
        <SongButtons track={track} current/>
        <IconButton
          label="关于当前歌曲"
          disabled={!track}
          onClick={showDetails}
        >
          <Info size={19} />
        </IconButton>
      </div>
      <div className="transport-center">
        <div className="transport-controls">
          <IconButton
            label="随机播放"
            aria-pressed={!!zone?.shuffle}
            className={`icon-button ${zone?.shuffle ? "selected" : ""}`}
            disabled={!zone}
            onClick={() => patchZone({ shuffle: !zone?.shuffle })}
          >
            <Shuffle size={20} />
          </IconButton>
          <IconButton
            label="上一首"
            disabled={!track||busy}
            onClick={() => command("previous")}
          >
            <SkipBack size={22} fill="currentColor" />
          </IconButton>
          <PlaybackButton playing={playing} waiting={waiting} resumeRequired={resumeRequired} busy={busy} disabled={!zone||(!track&&!zone.queue.length)} command={command}/>
          <IconButton
            label="下一首"
            className="icon-button next-control"
            disabled={!track||busy}
            onClick={() => command("next")}
          >
            <SkipForward size={22} fill="currentColor" />
          </IconButton>
          <IconButton
            label={`循环：${zone?.repeat === "one" ? "单曲" : zone?.repeat === "all" ? "列表" : "关闭"}`}
            aria-pressed={zone?.repeat !== "off"}
            className={`icon-button ${zone?.repeat !== "off" ? "selected" : ""}`}
            disabled={!zone}
            onClick={() =>
              patchZone({
                repeat:
                  zone?.repeat === "off"
                    ? "all"
                    : zone?.repeat === "all"
                      ? "one"
                      : "off",
              })
            }
          >
            {zone?.repeat === "one" ? (
              <Repeat1 size={20} />
            ) : (
              <Repeat size={20} />
            )}
          </IconButton>
        </div>
        <div className="seek-row">
          <SeekSlider key={zone?.id + ":" + (track?.id ?? "")} position={position} duration={track?.duration || 0}
            bufferedEnd={bufferedEnd} disabled={!track || busy} seek={seek}/>
        </div>
      </div>
      {mobile?<div className="mini-device-actions">{zone?.endpoint_id.startsWith("group-")?<GroupOutputButton api={api} id={zone.id} onError={onError}/>:<MuteButton muted={mute.muted} disabled={mute.disabled} mute={toggleMute}/>}{showTransfer&&zoneHasTransferablePlayback(zone)&&<IconButton className="icon-button mini-transfer" label="播放流转" onClick={showTransfer}><ArrowRightLeft size={17}/></IconButton>}<IconButton label="播放队列" className="icon-button mini-queue" onClick={showQueue}><ListMusic size={19}/></IconButton></div>:<div className="transport-output">
        <button className="transport-zone" aria-label="选择播放设备与编排分组" title={outputLabel||zone?.name||"选择播放设备"} onClick={showZones}><Speaker size={16}/><span>{outputLabel||zone?.name||"选择播放设备"}</span><ChevronDown size={14}/></button>
        <div className="volume-row">
          {zone?.endpoint_id.startsWith("group-")?<GroupOutputButton api={api} id={zone.id} onError={onError}/>:<VolumeControl scope={zone?.endpoint_id||""} value={endpoint?.output_config?.volume_control==="device"?(endpoint.device_volume?.value??1):endpoint?.output_config?.volume_control==="fixed"?1:zone?.volume??1} muted={mute.muted} disabled={!zone||endpoint?.output_config?.volume_control==="fixed"} muteDisabled={mute.disabled} label={mute.hardware?"硬件设备音量":"音量"} change={value=>patchZone({volume:value})} mute={toggleMute}/>}
          <button className="output-button" aria-label="音频链路" onClick={showSignal}>
            <SignalLight level={grade.level}/>
            <span>{grade.label}</span>
          </button>
          {showTransfer&&zone&&zoneHasTransferablePlayback(zone)&&<IconButton label="播放流转" onClick={showTransfer}><ArrowRightLeft size={18}/></IconButton>}
          {onSleepTimer&&<IconButton label={sleepLabel?`睡眠定时：${sleepLabel}`:"睡眠定时"} className={`icon-button ${sleepLabel?"selected":""}`} onClick={onSleepTimer}><Moon size={18}/></IconButton>}
          <IconButton label="播放队列" onClick={showQueue}>
            <ListMusic size={22} />
          </IconButton>
        </div>
        <button className="output-quality text-button" title="信号路径" onClick={showSignal}>{resolution || "信号路径"}</button>
      </div>}
    </footer>
  );
}
