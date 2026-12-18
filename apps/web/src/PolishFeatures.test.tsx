// @vitest-environment jsdom
import {act,useState as ReactUseState} from "react";
import {createRoot} from "react-dom/client";
import {afterEach,expect,it,vi} from "vitest";
import {ApiError,normalizeDsp,RMusicClient,type Endpoint,type ProviderManifest,type Track,type Zone} from "@r-music/sdk";
import {CoreResourceSettings} from "./BackgroundTasks";
import {ProviderPlaybackPolicy} from "./ProviderPlaybackPolicy";
import {CatalogLink} from "./CatalogLinks";
import {OnlineMedia} from "./OnlineMedia";
import {PlaybackTransfer,zoneHasTransferablePlayback} from "./PlaybackTransfer";
import {PlaybackQueueTracks} from "./PlaybackQueueTracks";
import {SleepTimerModal,useSleepTimer} from "./PlayerUtilities";
import {ErrorBoundary} from "./ErrorBoundary";
import {StudioShell} from "./studio/StudioShell";
import {TrackDetails} from "./TrackDetails";
import {ZonePicker} from "./ZonePicker";
import {Transport} from "./Transport";
import {outputMute} from "./VolumeControl";

afterEach(()=>{vi.unstubAllGlobals();vi.restoreAllMocks();});

function makeZone(extra:Partial<Zone>):Zone{
 return {id:"a",name:"A",endpoint_id:"1",status:"stopped",track:null,volume:1,muted:false,position:0,repeat:"off",shuffle:false,queue:[],queue_index:0,dsp:normalizeDsp({}),updated_at:0,...extra};
}

it("手机播控提供静音按钮并显示硬件静音状态",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
 const zone=makeZone({});
 const endpoint={id:"1",name:"USB",online:true,kind:"coreaudio",verified:true,capabilities:{device_mute_v1:true},
   output_config:{volume_control:"device",exclusive:true,buffer_ms:100},
   device_volume:{supported:true,mute_supported:true,muted:true}} satisfies Endpoint;
 expect(outputMute(zone,{...endpoint,capabilities:{}}).disabled).toBe(true);
 const patchZone=vi.fn(async()=>{});
 const host=document.createElement("div");document.body.append(host);const root=createRoot(host);
 try {
   await act(async()=>root.render(<Transport api={new RMusicClient("http://core","tok")} mobile endpoint={endpoint}
     zone={zone} playing={false} position={0} command={async()=>{}} patchZone={patchZone} seek={vi.fn()}
     showPlayer={vi.fn()} showQueue={vi.fn()} busy={false} notify={vi.fn()} onError={vi.fn()} showSignal={vi.fn()}
     showDetails={vi.fn()} grade={{level:"unknown",label:"",reason:""}}/>));
   const button=host.querySelector<HTMLButtonElement>('button[aria-label="取消静音"]')!;
   expect(button.getAttribute("aria-pressed")).toBe("true");
   await act(async()=>button.click());
   expect(patchZone).toHaveBeenCalledWith({muted:false});
 } finally { await act(async()=>root.unmount());host.remove(); }
});

it("zoneHasTransferablePlayback 兼容 queue_length 与缺失 queue 字段",()=>{
 expect(zoneHasTransferablePlayback(undefined)).toBe(false);
 expect(zoneHasTransferablePlayback(makeZone({queue_length:0}))).toBe(false);
 expect(zoneHasTransferablePlayback(makeZone({status:"paused",queue_length:3}))).toBe(true);
 expect(zoneHasTransferablePlayback({id:"a",name:"A",endpoint_id:"1"} as Zone)).toBe(false);
});

it("ZonePicker 支持切换到播放流转模式并一键发起 transfer",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
 const api=new RMusicClient("http://core","tok");
 const post=vi.spyOn(api,"post").mockResolvedValue({target:{id:"z2"}});
 const select=vi.fn(),close=vi.fn();
 const zones:Zone[]=[
  makeZone({id:"z1",name:"书房",endpoint_id:"e1",status:"playing",position:12,queue_length:4,track:{id:"t1",title:"Song",artist:"Art",duration:200,format:"flac",source:"local"} as Zone["track"]}),
  makeZone({id:"z2",name:"客厅",endpoint_id:"e2",queue_length:0}),
 ];
 const endpoints=[{id:"e1",name:"Mac",online:true},{id:"e2",name:"Speaker",online:true}] as Endpoint[];
 const host=document.createElement("div");document.body.append(host);const root=createRoot(host);
 try{
  await act(async()=>root.render(<ZonePicker api={api} zones={zones} endpoints={endpoints} selected="z1" definitions={false} onSelect={select} onGroup={vi.fn()} onManage={vi.fn()} close={close}/>));
  const transferTab=[...host.querySelectorAll<HTMLButtonElement>(".zone-picker-modes button")].find(b=>b.textContent?.includes("播放流转"))!;
  expect(transferTab).toBeTruthy();
  await act(async()=>transferTab.click());
  const buttons=[...host.querySelectorAll<HTMLButtonElement>(".zone-picker-list>button")];
  expect(buttons).toHaveLength(1);
  expect(buttons[0].textContent).toContain("客厅");
  await act(async()=>buttons[0].click());
  expect(post).toHaveBeenCalledWith("/zones/z1/transfer",{target_zone_id:"z2",expected_playback_id:null});
  expect(select).toHaveBeenCalledWith("z2");
  expect(close).toHaveBeenCalled();
 }finally{
  await act(async()=>root.unmount());host.remove();
 }
});

it("流转准备冲突显示下载进度并用就绪后的播放标识重试",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
 const api=new RMusicClient("http://core","tok");
 const post=vi.spyOn(api,"post").mockRejectedValueOnce(new ApiError(409,"transfer_preparing","preparing"))
  .mockResolvedValueOnce({target:{id:"z2"}});
 const select=vi.fn(),close=vi.fn(),refresh=vi.fn(async()=>{});
 const source=makeZone({id:"z1",endpoint_id:"e1",status:"playing",playback_id:"old",position:12,queue_length:1,
  track:{id:"t1",title:"Song",artist:"Art",duration:200,source:"local"} as Track});
 const target=makeZone({id:"z2",name:"客厅",endpoint_id:"e2"});
 const endpoints:Endpoint[]=[
  {id:"e1",name:"Mac",kind:"coreaudio",online:true,verified:true,capabilities:{}},
  {id:"e2",name:"Speaker",kind:"browser",online:true,verified:true,capabilities:{mix_rate:48000}},
 ];
 const host=document.createElement("div");document.body.append(host);const root=createRoot(host);
 const render=(zones:Zone[])=>act(async()=>root.render(<ZonePicker api={api} zones={zones} endpoints={endpoints} selected="z1"
  initialMode="transfer" position={14} definitions={false} onSelect={select} onGroup={vi.fn()} onManage={vi.fn()} close={close} refresh={refresh}/>));
 const retry=()=>[...host.querySelectorAll<HTMLButtonElement>("button")].find(b=>b.textContent==="重试流转")!;
 try{
  await render([source,target]);
  expect(host.textContent).toContain("0:14 / 3:20");
  expect(host.textContent).toContain("48 kHz");
  await act(async()=>host.querySelector<HTMLButtonElement>(".zone-picker-list > button")!.click());
  expect(refresh).toHaveBeenCalledOnce();
  expect(host.textContent).toContain("设备正在下载准备歌曲");
  expect(close).not.toHaveBeenCalled();
  await render([source,{...target,preparing:{track_id:"other",title:"Other",status:"downloading",downloaded_bytes:25,total_bytes:100}}]);
  expect(host.querySelector("progress")?.value).toBe(25);
  expect(retry().disabled).toBe(true);
  await render([{...source,playback_id:"new"},{...target,preparing:null}]);
  expect(retry().disabled).toBe(false);
  await act(async()=>retry().click());
  expect(post).toHaveBeenLastCalledWith("/zones/z1/transfer",{target_zone_id:"z2",expected_playback_id:"new"});
  expect(close).toHaveBeenCalledOnce();
 }finally{await act(async()=>root.unmount());host.remove();}
});

it("PlaybackTransfer 存在 queue_length 时即可触发流转模态框",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
 const api=new RMusicClient("http://core","tok");
 const post=vi.spyOn(api,"post").mockResolvedValue({target:{id:"z2"}});
 const transferred=vi.fn();
 const zones:Zone[]=[
  makeZone({id:"z1",name:"书房",endpoint_id:"e1",status:"playing",queue_length:2}),
  makeZone({id:"z2",name:"卧室",endpoint_id:"e2",queue_length:0}),
 ];
 const endpoints=[{id:"e1",name:"Mac",online:true},{id:"e2",name:"HomePod",online:true}] as Endpoint[];
 const host=document.createElement("div");document.body.append(host);const root=createRoot(host);
 try{
  await act(async()=>root.render(<PlaybackTransfer api={api} zones={zones} endpoints={endpoints} selected="z1" onTransferred={transferred}/>));
  const trigger=host.querySelector<HTMLButtonElement>(".transfer-trigger")!;
  expect(trigger.disabled).toBe(false);
  await act(async()=>trigger.click());
  const targetSelect=host.querySelector<HTMLSelectElement>('select[aria-label="流转目标设备"]')!;
  await act(async()=>{targetSelect.value="z2";targetSelect.dispatchEvent(new Event("change",{bubbles:true}));});
  const confirm=[...host.querySelectorAll<HTMLButtonElement>("button")].find(b=>b.textContent?.includes("立即流转"))!;
  await act(async()=>confirm.click());
  expect(post).toHaveBeenCalledWith("/zones/z1/transfer",{target_zone_id:"z2",expected_playback_id:null});
  expect(transferred).toHaveBeenCalledWith("z2");
 }finally{
  await act(async()=>root.unmount());host.remove();
 }
});

it("按插件保存起播与缓存策略，后台资源表单只保存自身字段",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
 const api=new RMusicClient("http://core","tok");
 vi.spyOn(api,"get").mockImplementation(async(path:string)=>{
  if(path==="/settings")return{managed_memory_bytes:512*1024**2,background_concurrency:2,analysis_threads:1,playback_cache_mode:"full",playback_start_mode:"stream",cache_eviction_mode:"least_played",cache_limit_bytes:2*1024**3,mobile_opus_enabled:false,song_fetch_concurrency:2};
  if(path==="/resources")return{used_bytes:0,budget_bytes:512*1024**2,playback_reserved_bytes:0,active_tasks:0};
  return{items:[]};
 });
 vi.spyOn(api,"providerPlaybackPolicy").mockResolvedValue({
  provider:"applemusic",policy:"download_first",options:["download_first","stream_after_listening"],
 });
 const providerPatch=vi.spyOn(api,"setProviderCachePolicy").mockResolvedValue({
  provider:"applemusic",policy:"stream_after_listening",apply:"next_request",start:"stream",retention:"after_listening",
 });
 vi.spyOn(api,"providerDownloadConcurrency").mockResolvedValue({provider:"applemusic",concurrency:3,max:3});
 const downloadPatch=vi.spyOn(api,"setProviderDownloadConcurrency").mockResolvedValue({provider:"applemusic",concurrency:2,max:3});
 const policyPlugin={id:"applemusic",name:"Apple Music",version:"0.1.0",api_version:"1",enabled:true,status:"installed",
  capabilities:[],playback_policies:["download_first","stream_after_listening"],original_download_concurrency:{default:3,max:3}} satisfies ProviderManifest;
 const patch=vi.spyOn(api,"patch").mockResolvedValue({});
 const notify=vi.fn();
 const host=document.createElement("div");document.body.append(host);const root=createRoot(host);
 try{
  const onError=vi.fn();
  await act(async()=>{root.render(<><CoreResourceSettings api={api} onError={onError} notify={notify}/>
   <ProviderPlaybackPolicy api={api} provider={policyPlugin} onError={onError}/></>);});
  await act(async()=>{await Promise.resolve();});
  const choice=host.querySelector<HTMLSelectElement>('select[aria-label="Apple Music起播方式"]')!;
  expect(choice.value).toBe("download_first");
  expect(Array.from(choice.options).map(option=>option.value)).toEqual(["stream","download_first"]);
  await act(async()=>{choice.value="stream";choice.dispatchEvent(new Event("change",{bubbles:true}));});
  expect(providerPatch).toHaveBeenCalledWith("applemusic","stream","after_listening");
  const concurrency=host.querySelector<HTMLSelectElement>('select[aria-label="Apple Music完整下载并发"]')!;
  expect(concurrency.value).toBe("3");
  expect(Array.from(concurrency.options).map(option=>option.value)).toEqual(["1","2","3"]);
  await act(async()=>{concurrency.value="2";concurrency.dispatchEvent(new Event("change",{bubbles:true}));});
  expect(downloadPatch).toHaveBeenCalledWith("applemusic",2);
  const save=[...host.querySelectorAll<HTMLButtonElement>("button")].find(b=>b.textContent?.includes("保存核心资源设置"))!;
  await act(async()=>save.click());
  expect(patch).toHaveBeenCalledWith("/settings",expect.objectContaining({managed_memory_bytes:512*1024**2}));
  expect(patch.mock.calls[0][1]).not.toHaveProperty("cache_limit_bytes");
  expect(patch.mock.calls[0][1]).not.toHaveProperty("cache_eviction_mode");
  expect(patch.mock.calls[0][1]).not.toHaveProperty("playback_start_mode");
  expect(patch.mock.calls[0][1]).not.toHaveProperty("playback_cache_mode");
 }finally{
  await act(async()=>root.unmount());host.remove();
 }
});

it("OnlineMedia 不展示未登录媒体平台且保留已登录平台",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
 const api=new RMusicClient("http://core","tok");
 vi.spyOn(api,"providerRecommendations").mockResolvedValue({source:"applemusic",page:1,next_page:null,sections:[]});
 const plugins=[
  {id:"qqmusic",name:"QQ音乐",enabled:true,kind:"source",authenticated:false,capabilities:["recommendations","search"]} as unknown as ProviderManifest,
  {id:"applemusic",name:"Apple Music",enabled:true,kind:"source",authenticated:true,capabilities:["recommendations","search"]} as unknown as ProviderManifest,
 ];
 const host=document.createElement("div");document.body.append(host);const root=createRoot(host);
 try{
  await act(async()=>root.render(<OnlineMedia api={api} plugins={plugins} canPlay external={false} revision={0} query="" play={vi.fn()} showDetails={vi.fn()} onError={vi.fn()} openSettings={vi.fn()}/>));
  expect(host.textContent).not.toContain("QQ音乐");
  expect(host.textContent).not.toContain("暂无已登录的流媒体平台");
 }finally{
  await act(async()=>root.unmount());host.remove();
 }
});

it("CatalogLink 将合作多歌手拆分展示且不误拆知名乐队",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
 const host=document.createElement("div");document.body.append(host);const root=createRoot(host);
 try{
  await act(async()=>root.render(<div>
   <div data-testid="collab"><CatalogLink track={{id:"t1",artist:"Martin Garrix & Dua Lipa",album:"A"} as Track}/></div>
   <div data-testid="band"><CatalogLink track={{id:"t2",artist:"Earth, Wind & Fire",album:"B"} as Track}/></div>
  </div>));
  expect(host.querySelector('[data-testid="collab"]')?.textContent).toBe("Martin Garrix / Dua Lipa");
  expect(host.querySelector('[data-testid="band"]')?.textContent).toBe("Earth, Wind & Fire");
 }finally{
  await act(async()=>root.unmount());host.remove();
 }
});

it("OnlineMedia 歌单详情子页返回位于最左侧且操作位于最右侧",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
 const api=new RMusicClient("http://core","tok");
 vi.spyOn(api,"providerPlaylists").mockResolvedValue({
  next_page:null,
  items:[{id:"pl-1",name:"音乐新发现",kind:"created",cover_url:"",source:"applemusic",track_count:12,track_count_known:true,writable:false}],
 });
 vi.spyOn(api,"providerPlaylistTracks").mockResolvedValue({playlist_id:"pl-1",total:0,items:[],next_page:null});
 const plugins=[{id:"applemusic",name:"Apple Music",enabled:true,kind:"source",authenticated:true,capabilities:["playlists","playlist_tracks"]} as unknown as ProviderManifest];
 const host=document.createElement("div");document.body.append(host);const root=createRoot(host);
 try{
  await act(async()=>{root.render(<OnlineMedia api={api} plugins={plugins} canPlay external={false} revision={0} query="" play={vi.fn()} showDetails={vi.fn()} onError={vi.fn()} openSettings={vi.fn()}/>);});
  await act(async()=>{await Promise.resolve();});
  const card=host.querySelector<HTMLButtonElement>(".online-playlists .dashboard-card")!;
  await act(async()=>{card.click();});
  await act(async()=>{await Promise.resolve();});
  const header=host.querySelector(".subpage-header");
  expect(header).toBeTruthy();
  const left=header!.querySelector(".subpage-header-left");
  const right=header!.querySelector(".subpage-header-actions");
  expect(left?.querySelector(".subpage-back-btn")?.textContent).toContain("返回");
  expect(left?.querySelector(".subpage-title")?.textContent).toContain("音乐新发现");
  expect(right?.textContent).toContain("添加到本地");
  expect(header!.firstElementChild).toBe(left);
  expect(header!.lastElementChild).toBe(right);
 }finally{
  await act(async()=>root.unmount());host.remove();
 }
});

it("TrackDetails 使用 Hero 卡与分组卡片承载信息及编辑更新入口",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
 const api=new RMusicClient("http://core","tok");
 vi.spyOn(api,"get").mockResolvedValue({matched:true,source:"applemusic",track:{genre:"J-Pop",release_date:"2024-05-01",description:"Song story"},artists:[]});
 const track={id:"am:1",title:"Sample Track",artist:"ReoNa",album:"Human",source:"applemusic",duration:240,format:"flac",sample_rate:44100,bit_depth:16,channels:2,bitrate:0,available:true} as Track;
 const host=document.createElement("div");document.body.append(host);const root=createRoot(host);
 try{
  await act(async()=>{root.render(<TrackDetails api={api} track={track} close={vi.fn()} play={vi.fn()} enqueue={vi.fn()}/>);});
  await act(async()=>{await Promise.resolve();});
  const modal=document.body.querySelector(".track-detail-modal")!;
  expect(modal).toBeTruthy();
  const heroActions=modal.querySelector(".track-detail-hero-actions")!;
  expect(heroActions.textContent).toContain("编辑资料");
  expect(heroActions.textContent).toContain("更新资料");
  expect(modal.querySelector(".track-detail-cards")).toBeTruthy();
 }finally{
  await act(async()=>root.unmount());host.remove();
 }
});

it("StudioShell 点击右上角头像弹出非模态下拉栏，展示个人数据并支持内联修改账号密码",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
 const api=new RMusicClient("http://core","tok");
 const user={id:"u1",username:"ddg",role:"admin" as const,totp_enabled:false};
 const nextUser={id:"u1",username:"ddg2",role:"admin" as const,totp_enabled:false};
 vi.spyOn(api,"request").mockImplementation(async(path:string)=>{
  if(path==="/auth/me")return user;
  if(path.startsWith("/stats?period_days=0"))return {start_day:"2026-01-01",end_day:"2026-11-29",summary:{listened_seconds:7200,play_count:45,unique_tracks:20,unique_albums:5,unique_artists:4,active_days:7,longest_streak:3,skip_count:2},days:[],tracks:[],albums:[],artists:[],sources:[{source:"applemusic",listened_seconds:7200}]};
  if(path.startsWith("/stats?period_days=1"))return {start_day:"2026-11-29",end_day:"2026-11-29",summary:{listened_seconds:1800,play_count:6,unique_tracks:5,unique_albums:2,unique_artists:2,active_days:1,longest_streak:1,skip_count:0},days:[],tracks:[],albums:[],artists:[],sources:[]};
  return {};
 });
 const patch=vi.spyOn(api,"patch").mockResolvedValue({user:nextUser});
 const onUserChange=vi.fn();
 const notify=vi.fn();
 const host=document.createElement("div");document.body.append(host);const root=createRoot(host);
 const Wrapper=()=>{
  const [menu,setMenu]=ReactUseState(false);
  return <StudioShell mobile={false} route="library-home" user={user.username} api={api} account={user} onUserChange={onUserChange} notify={notify} online device="Mac Browser" query="" search={vi.fn()} navigate={vi.fn()} menu={menu} setMenu={setMenu} offline={vi.fn()} logout={vi.fn()}/>;
 };
 try{
  await act(async()=>{root.render(<Wrapper/>);});
  await act(async()=>{host.querySelector<HTMLButtonElement>(".studio-profile")!.click();});
  await act(async()=>{await Promise.resolve();await Promise.resolve();});
  expect(document.body.querySelector(".modal-backdrop")).toBeNull();
  const dropdown=host.querySelector(".account-dropdown")!;
  expect(dropdown).toBeTruthy();
  expect(dropdown.textContent).toContain("2.0 小时");
  expect(dropdown.textContent).toContain("45 次");
  await act(async()=>{[...dropdown.querySelectorAll<HTMLButtonElement>('[role="tab"]')].find(b=>b.textContent?.includes("账号与密码"))!.click();});
  const inputs=dropdown.querySelectorAll<HTMLInputElement>("form input");
  expect(inputs.length).toBeGreaterThanOrEqual(4);
  const setVal=(el:HTMLInputElement,v:string)=>{const setter=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value")!.set!;setter.call(el,v);el.dispatchEvent(new Event("input",{bubbles:true}));};
  await act(async()=>{
   setVal(inputs[0],"ddg2");
   setVal(inputs[1],"old-secret-pw");
   setVal(inputs[2],"new-secret-pw-123");
   setVal(inputs[3],"new-secret-pw-123");
  });
  await act(async()=>{dropdown.querySelector("form")!.dispatchEvent(new Event("submit",{bubbles:true,cancelable:true}));});
  expect(patch).toHaveBeenCalledWith("/auth/account",{current_password:"old-secret-pw",totp:undefined,username:"ddg2",new_password:"new-secret-pw-123"});
  expect(onUserChange).toHaveBeenCalledWith(nextUser);
 }finally{
  await act(async()=>root.unmount());host.remove();
 }
});

it("浏览器端 StudioShell 隐藏无效本机离线入口并提供核心共享缓存直达",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
 const openCache=vi.fn();
 const host=document.createElement("div");document.body.append(host);const root=createRoot(host);
 try{
  await act(async()=>{root.render(<StudioShell mobile={false} route="library-home" user="ddg" online device="Browser" query="" search={vi.fn()} navigate={vi.fn()} menu setMenu={vi.fn()} openCache={openCache} logout={vi.fn()}/>);});
  const dropdown=host.querySelector(".account-dropdown")!;
  expect(dropdown.textContent).not.toContain("本机离线音乐");
  const cacheBtn=[...dropdown.querySelectorAll<HTMLButtonElement>("button")].find(b=>b.textContent?.includes("核心共享缓存"))!;
  expect(cacheBtn).toBeTruthy();
  await act(async()=>{cacheBtn.click();});
  expect(openCache).toHaveBeenCalled();
 }finally{
  await act(async()=>root.unmount());host.remove();
 }
});

it("PlaybackQueueTracks 切换排序后可设为真实播放顺序并提交后端重排",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
 const api=new RMusicClient("http://core","tok");
 const updatedZone={...makeZone({id:"z1",queue:[
  {id:"t2",title:"Beta",artist:"A",album:"X",source:"local",duration:100,format:"flac",sample_rate:44100,bit_depth:16,channels:2,bitrate:0,available:true} as Track,
  {id:"t1",title:"Alpha",artist:"B",album:"Y",source:"local",duration:120,format:"flac",sample_rate:44100,bit_depth:16,channels:2,bitrate:0,available:true} as Track,
 ]})};
 const post=vi.spyOn(api,"post").mockResolvedValue(updatedZone);
 const onUpdated=vi.fn();
 const host=document.createElement("div");document.body.append(host);const root=createRoot(host);
 try{
  await act(async()=>{root.render(<PlaybackQueueTracks api={api} zone={updatedZone} play={vi.fn()} updated={onUpdated} onError={vi.fn()}/>);});
  const select=host.querySelector<HTMLSelectElement>("select")!;
  await act(async()=>{select.value="title";select.dispatchEvent(new Event("change",{bubbles:true}));});
  const applyBtn=host.querySelector<HTMLButtonElement>(".queue-apply-sort")!;
  expect(applyBtn).toBeTruthy();
  await act(async()=>{applyBtn.click();});
  expect(post).toHaveBeenCalledWith("/zones/z1/queue/reorder",expect.objectContaining({order:[1,0]}));
  expect(onUpdated).toHaveBeenCalledWith(updatedZone);
 }finally{
  await act(async()=>root.unmount());host.remove();
 }
});

it("ErrorBoundary 捕获渲染错误并可在 resetKey 切换或返回首页时自愈",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
 const consoleSpy=vi.spyOn(console,"error").mockImplementation(()=>{});
 const Boom=({crash}:{crash:boolean})=>{if(crash)throw new Error("boom");return <div className="ok-view">恢复正常</div>;};
 const onHome=vi.fn();
 const host=document.createElement("div");document.body.append(host);const root=createRoot(host);
 try{
  await act(async()=>{root.render(<ErrorBoundary resetKey="bad" onHome={onHome}><Boom crash/></ErrorBoundary>);});
  expect(host.textContent).toContain("页面暂时无法显示");
  expect(host.textContent).toContain("boom");
  await act(async()=>{root.render(<ErrorBoundary resetKey="good" onHome={onHome}><Boom crash={false}/></ErrorBoundary>);});
  expect(host.querySelector(".ok-view")?.textContent).toBe("恢复正常");
  expect(consoleSpy).toHaveBeenCalled();
 }finally{
  await act(async()=>root.unmount());host.remove();
 }
});

it("SleepTimerModal 正确显示定时按钮并支持开启和取消睡眠定时",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
 const onClose=vi.fn();
 const Host=()=>{
  const timer=useSleepTimer(true,"t1",vi.fn());
  return <SleepTimerModal state={timer} onClose={onClose}/>;
 };
 const host=document.createElement("div");document.body.append(host);const root=createRoot(host);
 try{
  await act(async()=>{root.render(<Host/>);});
  const sheet=document.body.querySelector(".sleep-timer-sheet")!;
  expect(sheet).toBeTruthy();
  await act(async()=>{[...sheet.querySelectorAll<HTMLButtonElement>("button")].find(b=>b.textContent?.includes("30 分钟"))!.click();});
  expect(onClose).toHaveBeenCalled();
  expect(document.body.querySelector(".sleep-timer-status-copy")?.textContent).toContain("倒计时");
 }finally{
  await act(async()=>root.unmount());host.remove();
 }
});
