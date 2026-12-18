import type {AudioInfo,Endpoint,Zone} from "@r-music/sdk";
import type {signalResolution} from "./signalResolution";

const spec=(bits?:number,hz?:number)=>[
 bits?bits+" bit":"位深未知",
 hz?hz>=1e6?hz/1e6+" MHz":hz/1000+" kHz":"采样率未知",
].join(" / ");

export function signalTimeline(zone:Zone|undefined,source:AudioInfo|null,path:Parameters<typeof signalResolution>[2],
 endpoint:Endpoint|undefined,adaptive:number,web:boolean,contextRate:number){
 const rows:{name:string;action:string;format:string;changed:boolean}[]=[];
 const add=(name:string,action:string,format:string,changed=false)=>rows.push({name,action,format,changed});
 const track=zone?.track;
 const codec=[path?.source?.format,source?.format,track?.format].find(x=>x&&x!=="unknown")?.toLowerCase()||"";
 const hz=path?.source?.sample_rate||source?.sample_rate||track?.sample_rate;
 const bits=path?.source?.bit_depth||source?.bit_depth||track?.bit_depth;
 const lossy=/^(mp3|ogg|opus|aac|vorbis)$/.test(codec)||codec==="m4a"&&source?.verified&&!bits;
 const known=/^(flac|alac|wav|aiff|dsf|dff|dsd)$/.test(codec)||codec==="m4a"&&source?.verified&&bits;
 const processing=path?.processing??[];
 const has=(pattern:RegExp)=>processing.some(s=>pattern.test(s));
 const opus=has(/^Core Opus transport:/);
 const encoded=!!adaptive||opus||has(/WebCodecs AAC|AAC.*kbps/i);
 const wire=processing.map(s=>/^(?:Remote FLAC transport|Core (?:FLAC transport|PCM conversion)): (\d+) Hz \/ (\d+) bit/.exec(s)).find(Boolean);
 const pcm=has(/^Core PCM f32le/);
 const converting=has(/^Core (stream conversion|PCM conversion)/);
 const rate=path?.sample_rate|| (web?contextRate:0);
 const depth=path?.bit_depth;
 const wireHz=Number(wire?.[1])||path?.transport_format?.sample_rate||(pcm?rate:converting?0:hz);
 const wireBits=Number(wire?.[2])||path?.transport_format?.bit_depth||(pcm?32:converting?0:bits);
 const wireSpec=spec(wireBits,wireHz);
 const outSpec=spec(depth,rate);
 const raw=path?.sample_type==="dsd_dop"||path?.sample_type==="dsd_native";
 const dsd=/^(dsf|dff|dsd)$/.test(codec);
 const converted=!!rate&&!!hz&&rate*(path?.sample_type==="dsd_dop"?16:1)!==hz;
 const narrowed=!raw&&!!bits&&(!!depth&&depth<bits||!!wireBits&&wireBits<bits);
 const interrupted=has(/underrun|continuity lost/i);
 const gain=zone&&endpoint?.output_config?.volume_control!=="device"&&endpoint?.output_config?.volume_control!=="fixed"&&(zone.muted||zone.volume!==1);
 const dsp=has(/^(Core DSP|Shared DSP|DSP f64|Core loudness applied)/);
 const shared=web||endpoint?.kind==="browser"||has(/Web Audio shared mixer/)||path?.exclusive===false;
 add("音源",codec?codec.toUpperCase():"格式未知",spec(bits,hz),!!lossy);
 if(converting||pcm||hz&&wireHz&&hz!==wireHz)add("Core 转换",dsd?"DSD → PCM":hz!==wireHz?"重采样":"PCM 转换",wireSpec,true);
 if(encoded)add("传输",opus?"Opus 转码":"AAC 转码",adaptive?adaptive+" kbps":"有损编码",true);
 else if(path||web)add("传输",pcm?"PCM":has(/FLAC transport:/)?"FLAC":"原格式",wireSpec);
 if(raw)add("封装",path?.sample_type==="dsd_dop"?"DoP":"原生 DSD",outSpec);
 else if(path||web){
  const decode=processing.find(s=>/decode|解码/i.test(s));
  add("解码",decode?.split(/[:：]/)[0]||(web?"浏览器":"PCM"),
   pcm||has(/WebCodecs AAC/)?spec(32,rate):encoded||lossy||dsd||web?spec(undefined,web?rate:undefined):wireSpec,dsd);
 }
 if(!raw&&(converted&&rate!==wireHz||has(/FFmpeg rate conversion|Adaptive PCM|sinc f64/)))add("采样转换",has(/Adaptive PCM|sinc f64/)?"同步校正":"重采样",outSpec,true);
 if(narrowed||has(/有效位深限制|Device route precision|FFmpeg channel conversion/))add("输出转换",narrowed?"精度降低":"声道 / 精度转换",outSpec,true);
 const processSpec=spec(has(/DSP f64/)?64:web?32:undefined,rate);
 if(dsp||zone?.dsp?.enabled)add("DSP",dsp?(has(/Core loudness applied/)?"响度均衡":has(/^Core DSP/)?"Core 处理":"设备处理"):"已启用 · 等待报告",processSpec,true);
 if(has(/fade envelope/i))add("淡入淡出","增益包络",processSpec,true);
 if(gain||has(/Software volume/))add("软件音量",zone?.muted?"静音":Math.round((zone?.volume??1)*100)+"%",processSpec,true);
 add("输出",path?.output||endpoint?.name||(web?"浏览器":"等待报告"),outSpec);
 if(shared)add("系统混音","共享输出",spec(path?.mixer_bit_depth,path?.mixer_sample_rate));
 const modified=rows.some(r=>r.changed);
 const enough=known&&hz&&bits&&path?.sample_rate&&depth;
 const eligible=enough&&!shared&&!modified&&!interrupted&&path.exclusive&&path.bit_perfect_eligible&&endpoint?.kind!=="airplay";
 const rating=lossy||encoded?"有损":!enough?"待确认":modified||shared||interrupted?"强化":"无损";
 const integrity=eligible?"Bit-perfect · 软件链符合条件":interrupted?"连续性中断 · 无法确认原样":modified?"非 Bit-perfect":shared?"共享输出 · 无法确认原样":"Bit-perfect 未确认";
 return {rating,integrity,rows};
}
