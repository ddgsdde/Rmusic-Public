// @vitest-environment jsdom
import {act} from 'react';
import {createRoot, type Root} from 'react-dom/client';
import {afterEach,beforeEach,expect,it,vi} from 'vitest';
import {RMusicClient,type Track} from '@r-music/sdk';
import {CatalogLink,CatalogNavigation,artistNames} from './CatalogLinks';
import {SearchPage} from './Search';
let host:HTMLDivElement,root:Root;
beforeEach(()=>{(globalThis as typeof globalThis & {IS_REACT_ACT_ENVIRONMENT:boolean}).IS_REACT_ACT_ENVIRONMENT=true;host=document.createElement('div');document.body.append(host);root=createRoot(host);});
afterEach(async()=>{await act(async()=>root.unmount());host.remove();vi.restoreAllMocks();vi.useRealTimers();});
const track={id:'qqmusic:song',title:'Song',artist:'Crush / IU',album:'Album',source:'qqmusic',provider_data:{artist_ids:['crush','iu']},duration:100,format:"unknown",sample_rate:0,bit_depth:0,channels:2,bitrate:0,available:true,recording_id:"recording"} as Track;
it('拆分合作歌手且保留固定乐队名与缓存身份',()=>{
 expect(artistNames(track)).toEqual(['Crush','IU']);expect(artistNames({...track,source:'local',provider_data:{}})).toEqual(['Crush','IU']);expect(artistNames({...track,artist:'AC/DC',provider_data:{}})).toEqual(['AC/DC']);expect(artistNames({...track,artist:'Earth, Wind & Fire',provider_data:{}})).toEqual(['Earth, Wind & Fire']);
 expect(artistNames({...track,source:'local',provider_data:{...track.provider_data,cached_from:{source:'qqmusic'}}})).toEqual(['Crush','IU']);
});
it('点击参与歌手打开独立身份且不触发父级播放',async()=>{
 const api=new RMusicClient('http://core.test','token'),navigate=vi.fn(),play=vi.fn();vi.spyOn(api,'request').mockResolvedValue({resolved:true,artists:[{id:'a',name:'Crush'},{id:'b',name:'IU'}]});
 await act(async()=>root.render(<CatalogNavigation api={api} location="library" navigate={navigate} onError={vi.fn()}><button onClick={play}><CatalogLink track={track}/></button></CatalogNavigation>));
 await act(async()=>host.querySelectorAll<HTMLElement>('[role=link]')[1].click());expect(navigate).toHaveBeenCalledWith('artist','b','IU');expect(play).not.toHaveBeenCalled();
});
it('查询摘要先解析独立名字，直接点击哪个歌手就打开哪个歌手',async()=>{
 const api=new RMusicClient('http://core.test','token'),navigate=vi.fn();vi.spyOn(api,'request').mockResolvedValue({resolved:true,artists:[{id:'a',name:'Crush'},{id:'b',name:'IU'}]});
 await act(async()=>root.render(<CatalogNavigation api={api} location="stats" navigate={navigate} onError={vi.fn()}><CatalogLink track={{id:track.id,artist:track.artist,album:''}}/></CatalogNavigation>));
 expect(host.querySelectorAll('[role=link]').length).toBe(2);await act(async()=>host.querySelectorAll<HTMLElement>('[role=link]')[1].click());expect(navigate).toHaveBeenCalledWith('artist','b','IU');expect(document.body.textContent).not.toContain('选择对应资料');
});
it('本地化署名不影响打开 Core 唯一返回的歌手', async()=>{
 const api=new RMusicClient('http://core.test','token'),navigate=vi.fn();
 vi.spyOn(api,'request').mockResolvedValue({resolved:true,artists:[{id:'sawano',name:'泽野弘之'}]});
 await act(async()=>root.render(<CatalogNavigation api={api} location="library" navigate={navigate} onError={vi.fn()}>
  <CatalogLink track={{...track,artist:'澤野弘之',provider_data:{}}}/>
 </CatalogNavigation>));
 await act(async()=>host.querySelector<HTMLElement>('[role=link]')!.click());
 expect(navigate).toHaveBeenCalledWith('artist','sawano','泽野弘之');
});
it('分类切换复用结果且离开页面取消搜索',async()=>{
 vi.useFakeTimers();const api=new RMusicClient('http://core.test','token');const signals:AbortSignal[]=[];
 const request=vi.spyOn(api,'request').mockImplementation(async(_path,options)=>{signals.push(options?.signal as AbortSignal);return {items:[track],artists:[{id:'iu',name:'IU',source:'qqmusic',track}],albums:[]};});
 const props={api,query:'IU',play:vi.fn(),browse:vi.fn(),details:vi.fn()};
 await act(async()=>root.render(<SearchPage {...props}/>));await act(async()=>vi.advanceTimersByTimeAsync(301));
 expect(host.textContent).toContain('Song');await act(async()=>Array.from(host.querySelectorAll('nav button')).find(x=>x.textContent==='艺术家')!.dispatchEvent(new MouseEvent('click',{bubbles:true})));
 expect(request.mock.calls.map(([path])=>path)).toEqual(['/library/search?q=IU','/search?q=IU']);
 expect(host.textContent).not.toContain('Song');
 await act(async()=>root.unmount());expect(signals.map(signal=>signal.aborted)).toEqual([true,true]);root=createRoot(host);
});
it('快速输入丢弃前一个请求的迟到结果',async()=>{
 vi.useFakeTimers();const api=new RMusicClient('http://core.test','token');let finish!:(v:unknown)=>void;
 vi.spyOn(api,'request').mockImplementation((path)=>path.includes('first')?new Promise(resolve=>{finish=resolve;}):Promise.resolve({items:[{...track,title:'Current'}],artists:[],albums:[]}));
 const props={api,play:vi.fn(),browse:vi.fn(),details:vi.fn()};
 await act(async()=>root.render(<SearchPage {...props} query="first"/>));await act(async()=>vi.advanceTimersByTimeAsync(301));
 await act(async()=>root.render(<SearchPage {...props} query="second"/>));await act(async()=>vi.advanceTimersByTimeAsync(301));
 await act(async()=>finish({items:[{...track,title:'Stale'}],artists:[],albums:[]}));expect(host.textContent).toContain('Current');expect(host.textContent).not.toContain('Stale');
});


it("Web 将拥有曲目与启用插件的搜索结果分栏",async()=>{
 vi.useFakeTimers();
 const api=new RMusicClient("http://core.test","token");
 const owned={...track,id:"cached",title:"已缓存曲目",source:"local"};
 const online={...track,id:"source-test:online",title:"在线曲目",source:"source-test"};
 const request=vi.spyOn(api,"request").mockImplementation(async path=>{
  if(path.startsWith("/library/search"))return {items:[owned],albums:[],artists:[]};
  if(path.startsWith("/providers"))return {items:[online]};
  return {items:{cached:"cache","source-test:online":"online"}};
 });
 const providers=[{id:"source-test",name:"测试音源",enabled:true,capabilities:["search","original_cache"]},
  {id:"off",name:"已停用",enabled:false,capabilities:["search"]}] as Parameters<typeof SearchPage>[0]["providers"];
 await act(async()=>root.render(<SearchPage api={api} query="曲目" localOnly providers={providers} play={vi.fn()} browse={vi.fn()} details={vi.fn()}/>));
 await act(async()=>vi.advanceTimersByTimeAsync(301));
 expect(host.querySelector('[aria-label="我的曲库（含已缓存）"]')?.textContent).toContain("已缓存曲目");
 expect(host.querySelector('[aria-label="在线媒体"]')?.textContent).toContain("在线曲目");
 expect(host.querySelector('[aria-label="缓存入库 在线曲目"]')).not.toBeNull();
 expect(request.mock.calls.some(([path])=>path.includes("storage=owned"))).toBe(true);
 expect(request.mock.calls.filter(([path])=>path.startsWith("/providers")).map(([path])=>path)).toEqual(["/providers/source-test/search?q=%E6%9B%B2%E7%9B%AE"]);
});

it("Web 搜索的曲库专辑和艺术家卡使用各自的图并保留独立详情入口",async()=>{
 vi.useFakeTimers();
 vi.stubGlobal("Image",class { decode(){return Promise.resolve();} });
 try {
  const api=new RMusicClient("http://core.test","token"), browse=vi.fn(), play=vi.fn();
  const albumCover="https://images.test/album.jpg", portrait="https://images.test/artist.jpg";
  vi.spyOn(api,"librarySearch").mockResolvedValue({source:"local",items:[],albums:[
   {id:"album",title:"夜航",source:"local",track,cover_url:albumCover}
  ],artists:[{id:"artist",name:"林间",source:"local",track,image_url:portrait}]});
  await act(async()=>root.render(<SearchPage api={api} query="夜航" localOnly play={play} browse={browse} details={vi.fn()}/>));
  await act(async()=>vi.advanceTimersByTimeAsync(301));
  expect(host.querySelector('[aria-label="专辑"] img')?.getAttribute("src")).toBe(albumCover);
  expect(host.querySelector('[aria-label="艺术家"] img')?.getAttribute("src")).toBe(portrait);
  await act(async()=>host.querySelector<HTMLButtonElement>('button[aria-label="夜航"]')!.click());
  await act(async()=>host.querySelector<HTMLButtonElement>('button[aria-label="林间"]')!.click());
  expect(browse).toHaveBeenNthCalledWith(1,"album","album","夜航",true,expect.objectContaining({cover:albumCover}));
  expect(browse).toHaveBeenNthCalledWith(2,"artist","artist","林间",true,undefined);
  expect(play).not.toHaveBeenCalled();
 } finally { vi.unstubAllGlobals(); }
});

it("把 Sideways 的逗号与 & 署名拆成三个可点击歌手",async()=>{
 const api=new RMusicClient('http://core.test','token'),navigate=vi.fn();
 const side={...track,source:"applemusic",title:"Sideways",artist:"ILLENIUM, Valerie Broussard & Nurko",provider_data:{artist_ids:["old-one-id"]}};
 const artists=["ILLENIUM","Valerie Broussard","Nurko"].map((name,index)=>({name,id:String(index)}));
 vi.spyOn(api,"request").mockResolvedValue({resolved:true,artists});
 await act(async()=>root.render(<CatalogNavigation api={api} location="library" navigate={navigate} onError={vi.fn()}><CatalogLink track={side}/></CatalogNavigation>));
 const names=[...host.querySelectorAll<HTMLElement>('[role="link"]')];
 expect(names.map(link=>link.textContent)).toEqual(artists.map(artist=>artist.name));
 await act(async()=>names[1].click());
 expect(navigate).toHaveBeenCalledWith("artist","1","Valerie Broussard");
 expect(artistNames({...track,artist:"Earth, Wind & Fire & Guest",provider_data:{}})).toEqual(["Earth, Wind & Fire","Guest"]);
});
