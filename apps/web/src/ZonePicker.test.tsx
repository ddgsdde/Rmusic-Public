// @vitest-environment jsdom
import {act} from "react";
import {createRoot} from "react-dom/client";
import {expect,it,vi} from "vitest";
import {normalizeDsp,RMusicClient,type Endpoint,type Zone} from "@r-music/sdk";
import {ZonePicker} from "./ZonePicker";
import {SignalPanel} from "./SignalPanel";
import {playlistPage,rememberPlaylistPage} from "./playlistPageCache";
it("底栏音区入口可选择在线输出，离线输出不触发播放，并可进入分组编排",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);const api=new RMusicClient("http://core","one"),select=vi.fn(),manage=vi.fn();
 const zones=[{id:"a",name:"书房",endpoint_id:"one"},{id:"b",name:"客厅",endpoint_id:"two"}] as Zone[];
 const endpoints=[{id:"one",name:"Windows",online:true},{id:"two",name:"Android",online:false}] as Endpoint[];
 const host=document.createElement("div");document.body.append(host);const root=createRoot(host);
 try{await act(async()=>root.render(<ZonePicker labels={{one:"书房 PC · USB DAC"}} api={api} zones={zones} endpoints={endpoints} selected="a" definitions={false} onSelect={select} onGroup={vi.fn()} onManage={manage} close={vi.fn()}/>));
 const rows=host.querySelectorAll<HTMLButtonElement>(".zone-picker-list>button");expect(rows).toHaveLength(1);expect(rows[0].textContent).toContain("书房 PC · USB DAC");expect(rows[0].textContent).toContain("书房 · 在线");await act(async()=>rows[0].click());expect(select).toHaveBeenCalledWith("a");
 await act(async()=>host.querySelector<HTMLButtonElement>(".zone-picker-groups>button")!.click());expect(manage).toHaveBeenCalledOnce();
 }finally{await act(async()=>root.unmount());host.remove();vi.unstubAllGlobals();}
});
it("旁路 DSP 不占据链路节点，已报告原生 PCM 不再误标待确认",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);const host=document.createElement("div");document.body.append(host);const root=createRoot(host);
 const zone={id:"a",volume:1,dsp:normalizeDsp({enabled:false}),track:{id:"song",format:"flac",sample_rate:96000,bit_depth:24}} as Zone;
 try{await act(async()=>root.render(<SignalPanel zone={zone} info={null} error="" adaptive={0} nativeState={{track_id:"song",signal_path:{output:"WASAPI",sample_rate:96000,channels:2,exclusive:true,bit_depth:24,sample_type:"integer",bit_perfect_eligible:true,processing:[]}}} localOutput contextRate={0}/>));
 const stages=[...host.querySelectorAll(".audio-stages>li")];expect(stages.some(stage=>stage.querySelector("strong")?.textContent==="DSP")).toBe(false);
 const decode=stages.find(stage=>stage.querySelector("strong")?.textContent==="解码");expect(decode?.textContent).toContain("已报告");expect(decode?.textContent).not.toContain("待确认");
 }finally{await act(async()=>root.unmount());host.remove();vi.unstubAllGlobals();}
});
it("歌单页面缓存按客户端会话隔离",()=>{const api=new RMusicClient("http://core","one");rememberPlaylistPage(api,"list",{items:[1]});expect(playlistPage(api,"list")?.value).toEqual({items:[1]});api.token="two";expect(playlistPage(api,"list")).toBeUndefined();});

it("手机设备选择器在设备断线时移除该设备，并保留当前在线设备的顺序",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
 const api=new RMusicClient("http://core","one"),host=document.createElement("div"),root=createRoot(host);
 const zones=[{id:"a",name:"离线 Mac",endpoint_id:"mac"},{id:"b",name:"客厅",endpoint_id:"living"},{id:"c",name:"本机",endpoint_id:"phone"}] as Zone[];
 const endpoints=[{id:"mac",name:"Mac",online:true},{id:"living",name:"客厅",online:true},{id:"phone",name:"Android",online:true}] as Endpoint[];
 const render=(items:Endpoint[])=>act(async()=>root.render(<ZonePicker api={api} compact zones={zones} endpoints={items} selected="c" definitions={false} onSelect={vi.fn()} onGroup={vi.fn()} onManage={vi.fn()} close={vi.fn()}/>));
 try{
  await render(endpoints);
  expect(host.querySelectorAll('.anchored-panel>.zone-picker-list>button')).toHaveLength(3);
  await render(endpoints.map(e=>e.id==="mac"?{...e,online:false}:e));
  expect(host.querySelector('.anchored-panel>.zone-picker-list>button')?.getAttribute("aria-pressed")).toBe("true");
  expect(host.querySelectorAll('.anchored-panel>.zone-picker-list>button')).toHaveLength(2);
  expect(host.textContent).not.toContain("Mac");
 }finally{await act(async()=>root.unmount());vi.unstubAllGlobals();}
});

it("同步组合快捷操作优先选择当前设备，外部账号看不到组合也不读取组合定义",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
 const api=new RMusicClient("http://core","one"),host=document.createElement("div"),root=createRoot(host);
 const onGroup=vi.fn(),list=vi.spyOn(api,"listOutputGroups").mockResolvedValue({items:[]});
 const zones=[{id:"a",name:"书房",endpoint_id:"one"},{id:"b",name:"客厅",endpoint_id:"two"}] as Zone[];
 const groupCaps=Object.fromEntries(["playback_instance","scheduled_start_v1","scheduled_queue_v1","group_output_v2",
  "group_output_final_v2","measured_listens_v2","host_clock_v1","device_clock_v1","programme_clock_v1"].map(key=>[key,true]));
 const endpoints:Endpoint[]=zones.map(zone=>({id:zone.endpoint_id,name:zone.name,kind:"coreaudio",online:true,verified:true,capabilities:groupCaps}));
 const render=(familySync:boolean)=>act(async()=>root.render(<ZonePicker api={api} zones={zones} endpoints={endpoints} selected="b"
  definitions familySync={familySync} onSelect={vi.fn()} onGroup={onGroup} onManage={vi.fn()} close={vi.fn()}/>));
 try{
  await render(false);
  expect(host.querySelector(".zone-picker-groups")).toBeNull();
  expect(list).not.toHaveBeenCalled();
  await render(true);
  expect(list).toHaveBeenCalledOnce();
  await act(async()=>[...host.querySelectorAll("button")].find(button=>button.textContent==="新建同步组合")!.click());
  expect(onGroup).toHaveBeenCalledWith(["b","a"]);
 }finally{await act(async()=>root.unmount());vi.restoreAllMocks();vi.unstubAllGlobals();}
});
