// @vitest-environment jsdom
import {act} from "react";
import {createRoot} from "react-dom/client";
import {RMusicClient,type ProviderManifest,type Track} from "@r-music/sdk";
import {expect,it,vi} from "vitest";
import {OnlineMedia} from "./OnlineMedia";
import {CatalogNavigation} from "./CatalogLinks";

it("uses capability-based snapshots without double loading or crossing account contexts",async()=>{
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
  const host=document.createElement("div"),root=createRoot(host),api=new RMusicClient("http://core","test");
  const provider={id:"independent",name:"新音源",enabled:true,capabilities:["recommendations","recommendation_snapshot_v1"]} as ProviderManifest;
  const request=vi.spyOn(api,"providerRecommendations").mockResolvedValue({cached:true,refresh_due:false,source:provider.id,page:1,next_page:null,sections:[]});
  const show=(account_context:string)=>act(async()=>root.render(<OnlineMedia api={api} plugins={[{...provider,account_context}]} canPlay external={false} revision={0} query="" play={vi.fn()} showDetails={vi.fn()} onError={vi.fn()} openSettings={vi.fn()}/>));
  try{
    await show("a");expect(request).toHaveBeenCalledTimes(1);
    await show("b");expect(request).toHaveBeenCalledTimes(2);
    expect(request.mock.calls.map(c=>c[3])).toEqual([{cached:true},{cached:true}]);
  }finally{await act(async()=>root.unmount());vi.restoreAllMocks();vi.unstubAllGlobals();}
});

it("shows the saved Apple Music page before the background refresh finishes",async()=>{
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
  const host=document.createElement("div"),root=createRoot(host),api=new RMusicClient("http://core","token");
  const provider={id:"applemusic",name:"Apple Music",enabled:true,capabilities:["recommendations","recommendation_snapshot_v1"]} as ProviderManifest;
  const saved={source:provider.id,page:1,next_page:null,sections:[{id:"picks",title:"上次的推荐",source:provider.id,items:[]}]};
  const fresh={...saved,sections:[{...saved.sections[0],title:"最新的推荐"}]};
  let finish!:(value:typeof saved)=>void;
  const refresh=new Promise<typeof saved>(resolve=>{finish=resolve;});
  const recommendations=vi.spyOn(api,"providerRecommendations").mockResolvedValueOnce({...saved,cached:true}).mockReturnValueOnce(refresh);
  try{
    await act(async()=>root.render(<OnlineMedia api={api} plugins={[provider]} canPlay external={false} revision={0} query="" play={vi.fn()} showDetails={vi.fn()} onError={vi.fn()} openSettings={vi.fn()}/>));
    expect(recommendations.mock.calls.map(([,page,,options])=>[page,options])).toEqual([[1,{cached:true}],[1,{refresh:true}]]);
    expect(host.textContent).toContain("上次的推荐");
    expect(host.textContent).not.toContain("正在读取");
    await act(async()=>finish(fresh));
    expect(host.textContent).toContain("最新的推荐");
  }finally{
    await act(async()=>root.unmount());
    vi.restoreAllMocks();vi.unstubAllGlobals();
  }
});

it("keeps previous online results during refresh, hides unknown totals, and opens the next browse page",async()=>{
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
  const host=document.createElement("div"),root=createRoot(host),api=new RMusicClient("http://core","token");
  const provider={id:"source",name:"测试音源",enabled:true,capabilities:["recommendations","playlists","playlist_tracks","browse_tracks_v1"]} as ProviderManifest;
  const list={id:"p.1",name:"收藏歌单",source:"source",kind:"collected",track_count:0,track_count_known:false,cover_url:null} as const;
  const feed={source:"source",page:1,next_page:null,sections:[{id:"picks",title:"热门歌曲",source:"source",track_count:53,items:[]} ]};
  const recommendations=vi.spyOn(api,"providerRecommendations").mockResolvedValueOnce(feed).mockImplementation(()=>new Promise(()=>{}));
  vi.spyOn(api,"providerPlaylists").mockResolvedValue({items:[list],next_page:null});
  const browse=vi.spyOn(api,"providerBrowse").mockImplementation(async(_provider,page)=>({items:[],next_page:page===1?2:null}));
  const choose=async(label:string)=>{await act(async()=>[...host.querySelectorAll("button")].find(button=>button.textContent===label)!.click());};
  try{
    await act(async()=>root.render(<OnlineMedia api={api} plugins={[provider]} canPlay external={false} revision={0} query="" play={vi.fn()} showDetails={vi.fn()} onError={vi.fn()} openSettings={vi.fn()}/>));
    expect(host.textContent).toContain("53 首");
    await choose("平台歌单");
    expect(host.textContent).toContain("收藏歌单");
    expect(host.textContent).not.toContain("0 首");
    await choose("平台推荐");
    expect(recommendations).toHaveBeenCalledTimes(1);
    await choose("刷新");
    expect(recommendations).toHaveBeenCalledTimes(2);
    expect(host.textContent).toContain("53 首");
    expect(host.textContent).not.toContain("正在读取");
    await choose("在线浏览");
    await choose("下一页");
    expect(browse.mock.calls.map(([,page])=>page)).toEqual([1,2]);
  }finally{
    await act(async()=>root.unmount());
    vi.restoreAllMocks();vi.unstubAllGlobals();
  }
});

it("opens an online track's album without playing the song",async()=>{
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
  const host=document.createElement("div"),root=createRoot(host),api=new RMusicClient("http://core","token");
  const play=vi.fn(),navigate=vi.fn(),onError=vi.fn();
  const provider={id:"example",name:"平台",enabled:true,capabilities:["browse_tracks_v1"]} as ProviderManifest;
  const track={id:"example:song",title:"同路",artist:"艺人",album:"在线专辑",source:"example",available:true,provider_data:{release_id:"album"}} as Track;
  vi.spyOn(api,"providerBrowse").mockResolvedValue({items:[track],next_page:null});
  vi.spyOn(api,"request").mockImplementation(async path=>path==="/library/links"
    ?{resolved:true,artists:[],album:{id:"release:example:album",title:"在线专辑"}}:{items:{[track.id]:"online"}});
  try{
    await act(async()=>root.render(<CatalogNavigation api={api} location="online-media" navigate={navigate} onError={onError}>
      <OnlineMedia api={api} plugins={[provider]} canPlay external={false} revision={0} query="" play={play} showDetails={vi.fn()} onError={onError} openSettings={vi.fn()}/>
    </CatalogNavigation>));
    const browse=[...host.querySelectorAll('button')].find(button=>button.textContent==='在线浏览');
    if(browse)await act(async()=>browse.click());
    await act(async()=>host.querySelector<HTMLElement>('[title="打开专辑 在线专辑"]')!.click());
    expect(navigate).toHaveBeenCalledWith('album','release:example:album','在线专辑');
    expect(play).not.toHaveBeenCalled();
  }finally{await act(async()=>root.unmount());vi.restoreAllMocks();vi.unstubAllGlobals();}
});
