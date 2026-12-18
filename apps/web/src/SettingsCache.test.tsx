// @vitest-environment jsdom
import {act} from 'react';
import {createRoot} from 'react-dom/client';
import {it,expect,vi} from 'vitest';
import type {RMusicClient,User} from '@r-music/sdk';
import {SettingsView} from './Settings';
vi.mock('./BackgroundTasks',()=>({BackgroundTasks:()=>null,CoreResourceSettings:()=>null}));
vi.mock('./CacheRepair',()=>({CacheRepair:()=>null}));
it('缓慢首读不会被轮询作废，初始化真实预算，离页取消请求',async()=>{
 vi.useFakeTimers();vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT',true);let resolve:(value:unknown)=>void=()=>{};let signal:AbortSignal|undefined;
 const request=vi.fn((_path:string,options?:RequestInit)=>{signal=options?.signal as AbortSignal;return new Promise(done=>{resolve=done;});});
 const patch=vi.fn(async()=>({}));
 const api={get:vi.fn(async()=>({items:[]})),patch,request:(path:string,options?:RequestInit)=>path.startsWith('/cache?')?request(path,options):Promise.resolve({})} as unknown as RMusicClient;
 const host=document.createElement('div');document.body.append(host);const root=createRoot(host);
 try{
  await act(async()=>root.render(<SettingsView api={api} preferences={{theme:'graphite',mode:'dark',low_performance:false,custom_themes:[]}} savePreferences={async()=>{}} plugins={[]} user={{id:'qa',username:'qa',role:'admin'} as User} notify={()=>{}} onError={()=>{}} refreshLibrary={()=>{}} profiles={[]} connect={()=>{}} refreshZones={async()=>{}}/>));
  await act(async()=>Array.from(host.querySelectorAll('button')).find(button=>button.textContent==='音频存储')!.click());
  expect(request).toHaveBeenCalledTimes(1);expect(request.mock.calls[0][0]).toBe('/cache?limit=50&offset=0&scope=temporary');
  await act(async()=>vi.advanceTimersByTimeAsync(9000));expect(request).toHaveBeenCalledTimes(1);
  await act(async()=>resolve({limit_bytes:7*1024**3,used_bytes:0,entries:[],total:123,directory:'/qa/cache',portable_directory:'/qa/files',
    tiers:{memory:{used_bytes:0,limit_bytes:96*1024**2,available:false},ssd:{used_bytes:0,limit_bytes:7*1024**3},
      archive:{used_bytes:1024,limit_bytes:120*1024**3,reserved_bytes:0,protected_bytes:1024,reclaimable_bytes:0,available:true,free_bytes:90*1024**3}}}));
  expect((host.querySelector('input[type=number]') as HTMLInputElement).value).toBe('7');
  expect(host.textContent).toContain('123');
  expect(Array.from(host.querySelectorAll('input[type=number]')).map(input=>(input as HTMLInputElement).value)).toEqual(['7','96','120']);
  expect(host.textContent).toContain('回收中断任务残留');
  expect(host.textContent).toContain('磁盘可用 90');
  const save=Array.from(host.querySelectorAll('button')).find(button=>button.textContent==='保存缓存设置')!;
  await act(async()=>save.click());
  expect(patch).toHaveBeenCalledExactlyOnceWith('/cache',{
   limit_bytes:7*1024**3,memory_limit_bytes:96*1024**2,archive_limit_bytes:120*1024**3,eviction:'least_played',
  });
  await act(async()=>root.render(null));expect(signal?.aborted).toBe(true);
 }finally{await act(async()=>root.unmount());host.remove();vi.useRealTimers();vi.unstubAllGlobals();}
});
