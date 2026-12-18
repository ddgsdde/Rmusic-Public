import type {AudioInfo, Endpoint, Zone} from "@r-music/sdk";
import type {SignalGrade} from "./signalGrade";

// Telemetry describes the active PCM output, never hardware sample verification.
export function embeddedSignal(zone:Zone|undefined, info:AudioInfo|null, endpoint?:Endpoint) {
  const state=endpoint?.device_telemetry, track=zone?.track;
  if(!endpoint?.capabilities?.embedded_pcm_v1 || !endpoint.online || !state || !track ||
     zone.endpoint_id!==endpoint.id || zone.status!=="playing") return;
  const stamp=state.reported_at_ms, age=Date.now()-stamp;
  const updated=typeof zone.updated_at==="number"?zone.updated_at:Date.parse(zone.updated_at);
  const hz=state.output_rate_hz??0, bits=state.output_bits??0, channels=state.channels??0;
  if(!Number.isFinite(stamp)||age< -5000||age>45000||stamp<updated-zone.position*1000||
     hz<8000||hz>768000) return;
  const saved=track.provider_data?.source_audio;
  const live=info?.track_id===track.id ? info : undefined;
  const source=live?.verified && live.sample_rate ? live : saved?.verified ? saved : live;
  const rate=source?.sample_rate||track.sample_rate, depth=source?.bit_depth||track.bit_depth;
  const input=source?.channels||track.channels, codec=(source?.format||track.format||"").toLowerCase();
  const quality=(source?.quality||"").toLowerCase();
  const alac=codec==="m4a" && (quality.includes("alac") ||
    (saved?.verified && saved.quality?.toLowerCase().includes("alac") && saved.sample_rate===rate && saved.bit_depth===depth));
  const lossless=alac||["flac","alac","wav","pcm","aif","aiff"].includes(codec);
  const lossy=["aac","mp3","ogg","opus","vorbis","wma_lossy"].includes(codec)||
    quality.includes("aac")||codec==="m4a"&&source?.verified&&!depth;
  const mode=endpoint.output_config?.volume_control;
  const changes:string[]=[];
  if(zone.dsp?.enabled)changes.push("DSP");
  if(zone.transitions?.fade_in_ms||zone.transitions?.fade_out_ms)changes.push("淡入淡出");
  if(mode==="software"&&(zone.muted||zone.volume!==1))changes.push("软件音量");
  if(mode==="device"&&endpoint.device_volume?.muted)changes.push("静音");
  if(rate&&rate!==hz)changes.push("重采样");
  if(depth&&bits&&depth!==bits)changes.push("位深转换");
  if(input&&channels&&input!==channels)changes.push("声道转换");
  const missing=state.underruns?"设备报告欠载":
    !lossless||(!source?.verified&&track.source!=="local")?"等待无损音源确认":
    !rate||!depth||!bits||!input||!channels?"缺少采样率、位深或声道信息":
    !zone.playback_id||!mode?"等待播放链路信息":"";
  const grade:SignalGrade=lossy?{level:"low",label:"有损",reason:"有损音源"}:
    changes.length?{level:"enhanced",label:"强化",reason:changes.join(" · ")}:
    missing?{level:"unknown",label:"待确认",reason:missing}:
    {level:"lossless",label:"无损",reason:"符合 Bit Perfect 条件"};
  const spec=(b:number,r:number)=>[b?b+" bit":"位深未知",r?r/1000+" kHz":"采样率未知"].join(" / ");
  const out=spec(bits,hz);
  const rows=[
    {name:"音源",action:alac?"ALAC":codec==="unknown"?"格式未知":codec.toUpperCase(),format:spec(depth,rate),changed:!!lossy},
    {name:"解码",action:"Core PCM 解码",format:spec(depth,rate),changed:false},
    ...(changes.length?[{name:"处理",action:changes.join(" · "),format:out,changed:true}]:[]),
    {name:"传输",action:"HTTP PCM",format:out,changed:false},
    {name:"输出",action:state.model||endpoint.name,format:out+(channels?" · "+channels+" 声道":""),changed:false}
  ];
  const diagnostics=[state.buffer_ms!=null?"缓冲 "+state.buffer_ms+" ms":null,
    state.wifi_rssi_dbm!=null?"Wi-Fi "+state.wifi_rssi_dbm+" dBm":null,
    state.underruns!=null?"欠载 "+state.underruns+" 次":null].filter(Boolean).join(" · ");
  return {grade,rows,integrity:grade.reason,rating:grade.label,hz,diagnostics};
}
