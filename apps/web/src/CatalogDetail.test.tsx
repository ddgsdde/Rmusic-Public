// @vitest-environment jsdom
import {act} from 'react';
import {createRoot,type Root} from 'react-dom/client';
import {afterEach,beforeEach,expect,it,vi} from 'vitest';
import {RMusicClient,type Track} from '@r-music/sdk';
import {CatalogDetail} from './CatalogDetail';
import {MetadataPriority} from './MetadataPriority';
import {CatalogNavigation} from './CatalogLinks';
import {TrackDetails} from './TrackDetails';
let host:HTMLDivElement,root:Root;
beforeEach(()=>{vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT',true);host=document.createElement('div');document.body.append(host);root=createRoot(host);});
afterEach(async()=>{await act(async()=>root.unmount());host.remove();vi.restoreAllMocks();vi.unstubAllGlobals();});
const track={id:'qqmusic:song',title:'Song',artist:'Crush / IU',album:'Album',source:'qqmusic',provider_data:{artist_ids:['crush','iu']},duration:100,format:'unknown',sample_rate:0,bit_depth:0,channels:2,bitrate:0,available:true,recording_id:'rec'} as Track;
const props=(api:RMusicClient)=>({api,id:'iu',kind:'artist' as const,play:vi.fn(async()=>{}),enqueue:vi.fn(async()=>{}),details:vi.fn()});
it("后台补齐头像后只刷新当前艺人的资料",async()=>{
 const api=new RMusicClient('http://core.test','token');
 const request=vi.spyOn(api,'request').mockImplementation(async path=>{
  if(path.endsWith('/sources?cached=true'))return {profile:{description:'已更新的艺人资料'},cached_image_url:'/api/v1/covers/fixture'};
  if(path.endsWith('/sources'))return {profile:{}};
  return {id:'canonical-iu',name:'IU',profile:{},anchor:track,local:{items:[track],total:1,page:1},platforms:[]};
 });
 await act(async()=>root.render(<CatalogDetail {...props(api)}/>));
 const event=(id:string)=>window.dispatchEvent(new CustomEvent('rmusic-artist-profile-changed',{detail:{api,id}}));
 const before=request.mock.calls.length;
 await act(async()=>event('another-artist'));
 expect(request.mock.calls).toHaveLength(before);
 await act(async()=>event('canonical-iu'));
 expect(request.mock.calls.slice(before).map(([path])=>path)).toEqual(['/library/catalog/artist/iu/sources?cached=true']);
 expect(host.querySelector('.artist-portrait-frame')).not.toBeNull();
 expect(host.textContent).toContain('已更新的艺人资料');
 expect(host.textContent).toContain('Song');
});
it("歌手在线电台从当前平台的曲目起播，本地库可另开电台",async()=>{
 const api=new RMusicClient("http://core.test","token"),startRadio=vi.fn(async()=>{});
 const local={...track,id:"local-song",source:"local"};
 const online={...track,id:"applemusic:1",source:"applemusic"};
 vi.spyOn(api,"request").mockResolvedValue({name:"IU",anchor:local,profile:{},provenance:{},
  local:{items:[local],total:1,page:1},platforms:[{source:"applemusic",items:[online],sorts:["default","hot","release_new","release_old"]}]});
 await act(async()=>root.render(<CatalogDetail {...props(api)} startRadio={startRadio}/>));
 const click=async(label:string)=>await act(async()=>[...host.querySelectorAll("button")].find(button=>button.textContent===label)!.click());
 await click("启动在线电台");
 expect(startRadio).toHaveBeenLastCalledWith(online,[online]);
 await click("本地曲库 · 1");
 await click("启动本地电台");
 expect(startRadio).toHaveBeenLastCalledWith(local,undefined);
});
it('首屏优先曲目，简介和来源从资料入口展开',async()=>{
 const api=new RMusicClient('http://core.test','token');let signal:AbortSignal|undefined;
 vi.spyOn(api,'request').mockImplementation(async(_p,o)=>{signal=o?.signal as AbortSignal;return {name:'IU',profile:{description:'Verified biography',genre:'Pop'},provenance:{description:'qqmusic'},anchor:track,local:{items:[track],total:1,page:1},platforms:[{source:'qqmusic',name:'QQ 音乐',sorts:['default','hot','release_new','release_old'],items:[{...track,id:'qqmusic:other',title:'Cloud song'}],total:64,page:1,next_page:2}]};});
 await act(async()=>root.render(<CatalogDetail {...props(api)}/>));expect(host.querySelector('.artist-hero-bio-text')?.textContent).toBe('Verified biography');expect(host.textContent).toContain('Cloud song');expect(host.textContent).toContain('本地曲库');expect(host.textContent).not.toContain('Core 曲库');expect([...host.querySelectorAll('.entity-catalog-section h2')].map(h=>h.textContent)).toEqual(['本地曲库','QQ 音乐']);expect(host.textContent).not.toContain('完整专辑');
 await act(async()=>host.querySelector<HTMLButtonElement>('[aria-label="展开完整歌手简介"]')!.click());expect(document.body.querySelector('.detail-modal-layout .entity-full-biography')?.textContent).toBe('Verified biography');await act(async()=>document.querySelector<HTMLButtonElement>('[aria-label="关闭"]')!.click());
 await act(async()=>host.querySelector<HTMLButtonElement>('[aria-label="查看资料与来源"]')!.click());expect(document.body.textContent).toContain('Verified biography');await act(async()=>document.querySelector<HTMLButtonElement>('[aria-label="关闭"]')!.click());
 const next=[...host.querySelectorAll('button')].find(b=>b.textContent==='下一页')!;await act(async()=>next.click());expect(api.request).toHaveBeenLastCalledWith(expect.stringContaining('page=2'),expect.anything());
 await act(async()=>root.unmount());expect(signal?.aborted).toBe(true);root=createRoot(host);
});
it('切换实体取消旧请求且迟到结果不覆盖新歌手',async()=>{
 const api=new RMusicClient('http://core.test','token');let finish!:(v:unknown)=>void,first:AbortSignal|undefined;
 vi.spyOn(api,'request').mockImplementation((path,o)=>path.includes('/iu?')?new Promise(resolve=>{finish=resolve;first=o?.signal as AbortSignal;}):Promise.resolve({name:'Crush',profile:{},provenance:{},anchor:track,local:{items:[],total:0,page:1},platforms:[]}));
 await act(async()=>root.render(<CatalogDetail key="iu" {...props(api)}/>));await act(async()=>root.render(<CatalogDetail key="crush" {...props(api)} id="crush"/>));expect(first?.aborted).toBe(true);
 await act(async()=>finish({name:'Stale IU',profile:{},local:{items:[],total:0},platforms:[]}));expect(host.textContent).toContain('Crush');expect(host.textContent).not.toContain('Stale IU');
});
it('资料优先级调整后保存显式顺序',async()=>{
 const api=new RMusicClient('http://core.test','token');vi.spyOn(api,'request').mockResolvedValue({metadata_provider_priority:['qqmusic','other'],metadata_providers:[{id:'qqmusic',name:'QQ 音乐'},{id:'other',name:'Other'}]});
 await act(async()=>root.render(<MetadataPriority api={api}/>));await act(async()=>host.querySelector<HTMLButtonElement>('[aria-label="提高 other 优先级"]')!.click());await act(async()=>[...host.querySelectorAll('button')].find(b=>b.textContent==='保存优先级')!.click());
 expect(api.request).toHaveBeenLastCalledWith('/settings',{method:'PATCH',body:JSON.stringify({metadata_provider_priority:['other','qqmusic']})});expect(host.textContent).toContain('已保存');
});

it('曲目排序靠近列表，编辑收进资料，切换本地范围不拉平台目录',async()=>{
 const api=new RMusicClient('http://core.test','token');const snapshot={name:'IU',profile:{},provenance:{},anchor:track,local:{items:[track],total:1,page:1},platforms:[{source:'qqmusic',name:'QQ 音乐',sorts:['default','hot','release_new','release_old'],items:[track],total:1,page:1}]};
 const request=vi.spyOn(api,'request').mockResolvedValue(snapshot);
 await act(async()=>root.render(<CatalogDetail {...props(api)} canEdit/>));
 expect(host.textContent).not.toContain('平台目录');expect(host.querySelectorAll('.entity-track')).toHaveLength(1);
 const toolbar=host.querySelector('.entity-actions')!;expect(toolbar.textContent).not.toContain('编辑资料');const select=toolbar.querySelector('select')!;select.value='release_new';await act(async()=>select.dispatchEvent(new Event('change',{bubbles:true})));
 expect(request).toHaveBeenLastCalledWith(expect.stringContaining('platform_sort=release_new'),expect.anything());
 await act(async()=>[...host.querySelectorAll<HTMLButtonElement>('nav button')].find(b=>b.textContent?.startsWith('本地曲库'))!.click());
 expect(request).toHaveBeenLastCalledWith(expect.stringContaining('remote=false'),expect.anything());
 await act(async()=>host.querySelector<HTMLButtonElement>('[aria-label="查看资料与来源"]')!.click());expect(document.body.textContent).toContain('编辑资料');await act(async()=>[...document.querySelectorAll<HTMLButtonElement>('button')].find(b=>b.textContent==='更新资料')!.click());expect(request).toHaveBeenCalledWith(expect.stringMatching(/remote=true.+refresh=true/),expect.anything());expect(request).toHaveBeenCalledWith("/library/catalog/artist/iu/sources?refresh=true",expect.anything());
});

it("分别切换流媒体目录与歌手头像来源，并保留自定义简介",async()=>{
 const api=new RMusicClient('http://core.test','token');
 const platforms=[
  {source:"stream-a",name:"平台一",items:[{...track,id:"stream-a:track",title:"平台一的歌曲"}],page:1},
  {source:"stream-b",name:"平台二",items:[{...track,id:"stream-b:track",title:"平台二的歌曲"}],page:1},
 ];
 const snapshot={name:"IU",profile:{},provenance:{},anchor:track,local:{items:[{...track,id:"local-track",source:"local",title:"本地歌曲"}],total:1,page:1},platforms};
 let source="manual";
 const request=vi.spyOn(api,"request").mockImplementation(async(path,options)=>{
  if(options?.method==="PATCH"){source=JSON.parse(String(options.body)).sources.image_url;return {};}
  if(path.endsWith("/sources"))return {
   sources:[{id:"stream-a",name:"平台一",profile:{image_url:"https://example.test/a.jpg"}},
     {id:"stream-b",name:"平台二",profile:{image_url:"https://example.test/b.jpg"}}],
   profile:{description:"自定简介",image_url:`https://example.test/${source==="stream-b"?"b":"a"}.jpg`},
   provenance:{image_url:source,description:"manual"},selected_sources:{image_url:source},
   revision:2,manual:{description:"自定简介",image_url:"https://example.test/a.jpg"}
  };
  if(path.includes("/albums?"))return {local:{total:1,items:[{id:"local-album",title:"本地专辑",source:"local"}]},platforms:[{source:"stream-b",items:[{source:"stream-b",id:"release:stream-b:1",title:"平台二专辑"}]}]};
  return path.includes("provider=stream-b")?{...snapshot,platforms:[platforms[1]]}:snapshot;
 });
 await act(async()=>root.render(<CatalogDetail {...props(api)} canEdit/>));
 expect(host.textContent).toContain("本地歌曲");
 expect(host.textContent).toContain("平台一的歌曲");
 expect(host.textContent).not.toContain("平台二的歌曲");
 const tabs=host.querySelector('[aria-label="流媒体平台"]')!;
 await act(async()=>[...tabs.querySelectorAll("button")].find(b=>b.textContent==="平台二")!.click());
 expect(host.textContent).not.toContain("平台一的歌曲");
 expect(host.textContent).toContain("平台二的歌曲");
 await act(async()=>[...host.querySelectorAll("button")].find(b=>b.textContent==="专辑")!.click());
 expect(host.textContent).toContain("本地专辑");
 expect(host.textContent).toContain("平台二专辑");
 expect([...host.querySelectorAll('.artist-discography h2')].map(h=>h.textContent)).toEqual(['本地曲库专辑','stream-b']);
 await act(async()=>host.querySelector<HTMLButtonElement>('[aria-label="查看资料与来源"]')!.click());
 const portrait=document.querySelector<HTMLSelectElement>('[aria-label="头像来源"]')!;
 portrait.value="stream-b";
 await act(async()=>portrait.dispatchEvent(new Event("change",{bubbles:true})));
 expect(request).toHaveBeenCalledWith("/library/catalog/artist/iu/profile",
   expect.objectContaining({method:"PATCH",body:JSON.stringify({expected_revision:2,fields:{},sources:{image_url:"stream-b"}})}));
 expect(document.body.textContent).toContain("自定简介");
 expect(request).toHaveBeenCalledWith(expect.stringContaining("provider=stream-b"),expect.anything());
});

it('合作曲目使用独立歌手简介和链接，即使没有歌曲背景资料',async()=>{
 const api=new RMusicClient('http://core.test','token'),navigate=vi.fn(),close=vi.fn();
 vi.spyOn(api,'request').mockImplementation(async path=>{
  if(path==='/library/links')return {artists:[{id:'crush',name:'Crush'},{id:'iu',name:'IU'}]};
  if(path.includes('/qualities'))return {items:[],track_specific:false};
  if(path==='/library/catalog/artist/crush/sources')return {profile:{description:'Crush 的简介'}};
  if(path==='/library/catalog/artist/iu/sources')return {profile:{description:'IU 的简介'}};
  return {matched:false};
 });
 await act(async()=>root.render(<CatalogNavigation api={api} location="track" navigate={navigate} onError={vi.fn()}>
  <TrackDetails api={api} track={track} close={close} play={vi.fn()} enqueue={vi.fn()}/>
 </CatalogNavigation>));
 const artists=[...document.querySelectorAll('.artist-background')];
 expect(artists.map(item=>item.querySelector('p')?.textContent)).toEqual(['Crush 的简介','IU 的简介']);
 await act(async()=>artists[1].querySelector('button')!.click());
 expect(navigate).toHaveBeenCalledWith('artist','iu','IU');
 expect(close).toHaveBeenCalledOnce();
});

it('歌手精选横栏最多六张，点击专辑或查看全部时复用专辑页快照',async()=>{
 const api=new RMusicClient('http://core.test','token'),navigate=vi.fn();
 const request=vi.spyOn(api,'request').mockImplementation(async path=>{
  if(path.includes('/albums?'))return {local:{items:[],total:0,page:1},platforms:[{source:'stream',
   items:Array.from({length:8},(_,i)=>({id:`release:stream:${i}`,title:`精选 ${i+1}`,source:'stream'}))}]};
  return {name:'IU',profile:{},anchor:track,local:{items:[],total:0,page:1},platforms:[]};
 });
 await act(async()=>root.render(<CatalogNavigation api={api} location="artist" navigate={navigate} onError={vi.fn()}>
  <CatalogDetail {...props(api)}/>
 </CatalogNavigation>));
 const rail=host.querySelector('.artist-featured-rail')!;
 expect(rail.children).toHaveLength(6);
 await act(async()=>rail.querySelector<HTMLButtonElement>('[aria-label="打开专辑 精选 1"]')!.click());
 expect(navigate).toHaveBeenCalledWith('album','release:stream:0','精选 1',expect.objectContaining({origin:expect.anything()}));
 await act(async()=>[...host.querySelectorAll('button')].find(button=>button.textContent==='查看全部专辑 →')!.click());
 expect(host.querySelector('.artist-featured-rail')).toBeNull();
 expect(host.querySelector('.artist-album-grid')?.children).toHaveLength(8);
 expect(request.mock.calls.filter(([path])=>path.includes('/albums?'))).toHaveLength(1);
});

it('明确的录音 ID 或 ISRC 关联本地和在线版本，保留本地文件与不同录音',async()=>{
 const api=new RMusicClient('http://core.test','token');
 const local={...track,id:'disk',source:'local',title:'本地录音',recording_id:'local:disc',provider_data:{identifiers:{isrc:'US-ABC-23-00001'}}};
 const stream={...track,id:'stream:a',source:'stream',title:'平台录音',recording_id:'stream:a',provider_data:{identifiers:{isrc:'usabc2300001'}}};
 const other={...stream,id:'stream:b',recording_id:'stream:b',provider_data:{identifiers:{isrc:'USABC2300002'}}};
 const sameIDLocal={...track,id:'local:second',source:'local',title:'另一首',recording_id:'shared-id'};
 const sameIDStream={...track,id:'stream:second',source:'stream',title:'另一首',recording_id:'shared-id'};
 vi.spyOn(api,'request').mockImplementation(async path=>path.includes('/albums?')
  ?{local:{items:[],total:0},platforms:[]}
  :{name:'IU',profile:{},anchor:local,local:{items:[local,sameIDLocal],total:2,page:1},
    platforms:[{source:'stream',name:'流媒体',items:[stream,other,sameIDStream],page:1}]});
 const p=props(api);
 await act(async()=>root.render(<CatalogDetail {...p}/>));
 const sections=host.querySelectorAll('.entity-catalog-section');
 expect(sections[0].querySelectorAll('.entity-track')).toHaveLength(2);
 expect(sections[1].querySelectorAll('.entity-track')).toHaveLength(3);
 expect(sections[1].querySelectorAll('.entity-recording-versions')).toHaveLength(2);
 const firstBadge=sections[0].querySelector<HTMLButtonElement>('.entity-recording-versions')!;
 expect(firstBadge.getAttribute('aria-label')).toBe('查看 本地录音 的录音版本（本地 + 流媒体）');
 await act(async()=>firstBadge.click());
 const list=host.querySelector('.entity-version-list')!;
 expect(list.children).toHaveLength(2);
 expect(list.textContent).toContain('平台录音');
 await act(async()=>list.querySelector<HTMLButtonElement>('[aria-label="播放 流媒体版本"]')!.click());
 expect(p.play).toHaveBeenCalledWith(stream);
});

it("头像与简介的获取开关和来源顺序可独立保存", async () => {
  const api = new RMusicClient("http://core.test", "token");
  vi.spyOn(api, "request").mockResolvedValue({
    artist_image_priority: ["first", "second"], artist_description_priority: ["first", "second"],
    artist_image_enabled: true, artist_description_enabled: true,
    artist_profile_providers: [{id:"first",name:"首选"},{id:"second",name:"备选"}],
  });
  await act(async()=>root.render(<MetadataPriority api={api} artist/>));
  await act(async()=>host.querySelector<HTMLInputElement>("label.metadata-acquire input")!.click());
  await act(async()=>host.querySelector<HTMLButtonElement>('[aria-label="提高歌手简介的 second 优先级"]')!.click());
  await act(async()=>[...host.querySelectorAll("button")].find(button=>button.textContent==="保存歌手资料设置")!.click());
  const call = vi.mocked(api.request).mock.calls.at(-1)!;
  expect(JSON.parse(String(call[1]?.body))).toEqual({
    artist_image_priority:["first","second"], artist_description_priority:["second","first"],
    artist_image_enabled:false, artist_description_enabled:true,
  });
});

it("歌手页从点选的曲目起播并把后续平台分页交给 Core", async()=>{
 const api=new RMusicClient("http://core.test","token");
 const playArtist=vi.fn(async()=>{});
 const first={...track,id:"applemusic:first",source:"applemusic",title:"First"};
 const selected={...track,id:"applemusic:selected",source:"applemusic",title:"Selected"};
 vi.spyOn(api,"request").mockResolvedValue({
  id:"iu",name:"IU",profile:{},anchor:first,local:{items:[],total:0,page:1},
  platforms:[{source:"applemusic",name:"Apple Music",items:[first,selected],page:1,next_page:2}],
 });
 await act(async()=>root.render(<CatalogDetail {...props(api)} playArtist={playArtist}/>));
 await act(async()=>host.querySelector<HTMLButtonElement>('button[aria-label="播放 Selected"]')!.click());
 expect(playArtist).toHaveBeenCalledWith(selected,[first,selected],{
  artist_id:"iu",provider:"applemusic",sort:"default",next_page:2,
 },1);
});
