// @vitest-environment jsdom
import {act} from "react";
import {createRoot} from "react-dom/client";
import {afterEach,expect,it,vi} from "vitest";
import {RMusicClient} from "@r-music/sdk";
import {HomeDashboard} from "./HomeDashboard";
import {readableModules} from "./Player";
afterEach(()=>vi.unstubAllGlobals());
it("首页可编排且专辑点击浏览，不抢占播放",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);vi.stubGlobal("matchMedia",()=>({matches:false}));const api=new RMusicClient("http://core","session");
 const existing={theme:"graphite",home_layout:{order:["albums","artists"],hidden:["summary","daily","featured"],columns:{},layouts:{}}};
 vi.spyOn(api,"request").mockImplementation(async <T,>(path:string)=>(path==="/preferences"?existing:
  path.startsWith("/stats/history")?{items:[]}:{albums:[{id:"album",title:"夜航",artist:"艺人",track_count:8}],artists:[],tracks:[]}) as T);
 const browse=vi.fn(),play=vi.fn(),save=vi.spyOn(api,"patch").mockResolvedValue(undefined),host=document.createElement("div");document.body.append(host);const root=createRoot(host);
 try{await act(async()=>root.render(<HomeDashboard api={api} revision={0} canPlay={true} play={play} browse={browse} openDaily={vi.fn()} onError={vi.fn()}/>));
 await act(async()=>[...host.querySelectorAll("button")].find(b=>b.textContent?.includes("夜航"))!.click());expect(browse).toHaveBeenCalledWith("album","album","夜航",true,expect.objectContaining({origin:expect.anything()}));expect(play).not.toHaveBeenCalled();
 await act(async()=>[...host.querySelectorAll("button")].find(b=>b.textContent==="编排首页")!.click());
 await act(async()=>host.querySelector<HTMLButtonElement>('[aria-label="下移最新入库专辑"]')!.click());
 expect(save).toHaveBeenCalledWith("/preferences",{home_layout:expect.objectContaining({order:expect.arrayContaining(["artists","albums"])})});
 expect((save.mock.calls[0]?.[1] as typeof existing).home_layout.order.slice(0,2)).toEqual(["artists","albums"]);
 }finally{await act(async()=>root.unmount());host.remove();}
});
it("旧的过矮信息模块自动增高，并将冲突的控制区下移",()=>{
 const fixed=readableModules([{id:"info",x:0,y:380,w:40,h:100,visible:true},{id:"controls",x:0,y:500,w:40,h:100,visible:true},{id:"lyrics",x:44,y:0,w:56,h:470,visible:true}]);
 const info=fixed.find(v=>v.id==="info")!,controls=fixed.find(v=>v.id==="controls")!;expect(info.h).toBeGreaterThanOrEqual(200);expect(controls.y).toBeGreaterThan(info.y+info.h);expect(fixed.find(v=>v.id==="lyrics")!.y).toBe(0);
});

it("首页换一批只换推荐，点播放按可见顺序启动完整每日歌单",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
 vi.stubGlobal("matchMedia",()=>({matches:false}));
 const api=new RMusicClient("http://core","session");
 const items=Array.from({length:7},(_,i)=>({id:String(i),title:"歌曲"+i,artist:"歌手",available:true,source:"local"}));
 const request=vi.spyOn(api,"request").mockImplementation(async <T,>(path:string)=>(path==="/recommendations/daily"?{items,reasons:{}}:
  path==="/preferences"?{home_layout:{order:["daily"],hidden:[],columns:{},layouts:{}}}:{items:[],albums:[],artists:[],tracks:[]}) as T);
 const play=vi.fn().mockResolvedValue(undefined),host=document.createElement("div");
 document.body.append(host);
 const root=createRoot(host);
 try{
  await act(async()=>root.render(<HomeDashboard api={api} revision={0} canPlay play={play} browse={vi.fn()} openDaily={vi.fn()} onError={vi.fn()}/>));
  expect(host.querySelectorAll(".recTile")).toHaveLength(3);
  await act(async()=>host.querySelector<HTMLButtonElement>(".swapSongs")!.click());
  expect(play).not.toHaveBeenCalled();
  expect(request.mock.calls.filter(([path])=>path==="/recommendations/daily")).toHaveLength(1);
  await act(async()=>host.querySelector<HTMLButtonElement>(".startAll")!.click());
  expect(play).toHaveBeenCalledWith(items[3],[...items.slice(3),...items.slice(0,3)]);
 }finally{await act(async()=>root.unmount());host.remove();}
});
