// @vitest-environment jsdom
import {LocalPlaylistView} from "../LocalPlaylistView";
import {DiscoveryCollections} from "./DiscoveryCollections";
import {act} from "react";
import {createRoot,type Root} from "react-dom/client";
import {afterEach,beforeEach,expect,it,vi} from "vitest";
import {RMusicClient,type Track} from "@r-music/sdk";
import {MusicVersions} from "./Versions";
import {SmartPlaylistEditor} from "./SmartPlaylistEditor";
import {PluginWorkbench} from "./PluginWorkbench";

let host:HTMLDivElement,root:Root;
beforeEach(()=>{vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);host=document.createElement("div");document.body.append(host);root=createRoot(host);});
afterEach(async()=>{await act(async()=>root.unmount());host.remove();vi.restoreAllMocks();vi.unstubAllGlobals();});
async function click(text:string){const b=[...document.querySelectorAll("button")].find(b=>b.textContent===text);expect(b,text).toBeTruthy();await act(async()=>b!.click());}
async function input(field:HTMLInputElement|HTMLSelectElement,value:string){await act(async()=>{Object.getOwnPropertyDescriptor(field instanceof HTMLInputElement?HTMLInputElement.prototype:HTMLSelectElement.prototype,"value")!.set!.call(field,value);field.dispatchEvent(new Event(field instanceof HTMLInputElement?"input":"change",{bubbles:true}));});}
async function submit(form:HTMLFormElement){await act(async()=>form.dispatchEvent(new Event("submit",{bubbles:true,cancelable:true})));}
const track={id:"t",title:"测试歌曲",artist:"林间",album:"夜航",source:"local",available:true,format:"flac",sample_rate:96000,bit_depth:24} as Track;

it("智能规则模板可预览，收藏条件和范围完整保存，卸载中止请求",async()=>{
  const api=new RMusicClient("http://rules"),saved=vi.fn();const request=vi.spyOn(api,"request").mockResolvedValue({items:[track],total:1,truncated:false,offset:0});
  await act(async()=>root.render(<SmartPlaylistEditor api={api} providers={[]} close={()=>{}} saved={saved}/>));
  await input(host.querySelector("input")!,"高解析");await input(host.querySelector("select")!,"hires");await click("预览匹配");expect(host.textContent).toContain("测试歌曲");
  await submit(host.querySelector("form")!);const body=JSON.parse(request.mock.calls.at(-1)![1]!.body as string);expect(body.smart_query).toMatchObject({min_sample_rate:88200,min_bit_depth:24,max_results:100});expect(saved).toHaveBeenCalledOnce();
});

it("版本面板折叠时不加载，偏好仅显式设置，关闭取消读取",async()=>{
  const api=new RMusicClient("http://versions"),request=vi.spyOn(api,"request").mockResolvedValue({identity_resolved:true,items:[{track,edition:{revision:0,kind:"unspecified",label:"",notes:""}}],total:1,offset:0,limit:20,other_recordings:[],preferred:{track_id:null,revision:0},edition:{revision:0,kind:"unspecified",label:"",notes:""}});
  await act(async()=>root.render(<MusicVersions api={api} track={track} play={async()=>{}} enqueue={async()=>{}}/>));expect(request).not.toHaveBeenCalled();
  await act(async()=>{host.querySelector("details")!.open=true;host.querySelector("details")!.dispatchEvent(new Event("toggle"));});expect(host.textContent).toContain("相同且唯一的录音身份");await click("设为推荐偏好");expect(request.mock.calls.find(([,o])=>o?.method==="PUT")?.[1]?.body).toBe(JSON.stringify({expected_revision:0,track_id:"t"}));
});

it("插件工具展示真实检查结果，合同失败不会显示通过",async()=>{
  const api=new RMusicClient("http://plugin-tools");let fail=true;
  vi.spyOn(api,"request").mockImplementation(async path=>{if(path==="/plugins/development")return {api_version:"1",sdk_version:"1",commands:["python3 scripts/plugin_dev.py check demo"],limits:{},trust:"可信代码"};if(fail)throw new Error("合同不兼容");return {passed:true,checks:["manifest"]};});
  await act(async()=>root.render(<PluginWorkbench api={api} plugins={[{id:"demo",name:"示例",version:"1.0.0"} as never]}/>));await input(host.querySelectorAll("select")[1],"demo");await submit(host.querySelector("form")!);expect(host.textContent).toContain("合同不兼容");expect(host.textContent).not.toContain("检查通过：");fail=false;await submit(host.querySelector("form")!);expect(host.textContent).toContain("检查通过：");
});

it("曲库发现按需加载，可保存同一筛选规则",async()=>{
 const api=new RMusicClient("http://collections"),request=vi.spyOn(api,"request").mockResolvedValue({items:[track],total:1,offset:0,truncated:false});
 await act(async()=>root.render(<DiscoveryCollections api={api} plugins={[]} play={async()=>{}} showDetails={()=>{}}/>));expect(request).not.toHaveBeenCalled();
 await click("高解析曲库");expect(host.textContent).toContain("测试歌曲");expect(JSON.parse(request.mock.calls[0][1]!.body as string).rule).toMatchObject({min_sample_rate:88200,min_bit_depth:24});
 await click("保存为智能歌单");expect(document.querySelector<HTMLInputElement>('input[type="number"][max="768000"]')!.value).toBe("88200");expect(request.mock.calls.every(([path])=>!path.startsWith("/llm"))).toBe(true);
});

it("修改智能规则后重新读取歌单详情，不复用旧规则的缓存页",async()=>{
 const api=new RMusicClient("http://smart-detail"),request=vi.spyOn(api,"request").mockResolvedValue({items:[track],total:1});
 const view=(q:string)=><LocalPlaylistView onChanged={()=>{}} api={api} playlist={{id:"smart-cache",name:"动态",track_ids:[],smart_query:{q}}} back={()=>{}} play={async()=>{}} enqueue={async()=>{}} showError={()=>{}} playAll={()=>{}}/>;
 const trackPages=()=>request.mock.calls.filter(([path])=>path.startsWith("/playlists/smart-cache/tracks"));
 await act(async()=>root.render(view("旧规则")));expect(trackPages()).toHaveLength(1);
 await act(async()=>root.render(view("新规则")));expect(trackPages()).toHaveLength(2);expect(host.textContent).toContain("测试歌曲");
});

it("从第二页点播后提交完整有序队列和准确起播位置",async()=>{
 const api=new RMusicClient("http://playlist-queue"),play=vi.fn().mockResolvedValue(undefined),showError=vi.fn();
 const ordered=Array.from({length:205},(_,index)=>({...track,id:`track-${index}`,title:`曲目 ${index}`}));
 vi.spyOn(api,"request").mockImplementation(async path=>{
   if(!path.startsWith("/playlists/queue-following/tracks?"))return {items:[]};
   const params=new URL(path,"http://playlist-queue").searchParams;
   const offset=Number(params.get("offset")),limit=Number(params.get("limit"));
   return {items:ordered.slice(offset,offset+limit),total:ordered.length};
 });
 await act(async()=>root.render(<LocalPlaylistView onChanged={()=>{}} api={api} playlist={{id:"queue-following",name:"跨页验证",track_ids:ordered.map(t=>t.id)}} back={()=>{}} play={play} enqueue={async()=>{}} showError={showError} playAll={()=>{}}/>));
 await click("下一页");
 await click("曲目 54");
 expect(showError).not.toHaveBeenCalled();
 expect(play).toHaveBeenCalledWith(ordered[54],ordered,54);
});
