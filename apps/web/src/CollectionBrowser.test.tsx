// @vitest-environment jsdom
import {act} from 'react';
import {createRoot} from 'react-dom/client';
import {expect,it,vi} from 'vitest';
import {RMusicClient} from '@r-music/sdk';
import {CollectionBrowser} from './CollectionBrowser';
it('未归属专辑歌曲有独立入口，不再伪造未知专辑卡片',async()=>{
 vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT',true);const host=document.createElement('div'),root=createRoot(host),api=new RMusicClient('http://core','token'),open=vi.fn();
 vi.spyOn(api,'request').mockResolvedValue({items:[],total:0,unassigned_total:2});
 try{await act(async()=>root.render(<CollectionBrowser api={api} kind="albums" source="" revision={0} select={vi.fn()} onError={vi.fn()} selectUnassigned={open}/>));expect(host.textContent).toContain('未归属专辑 · 2 首');expect(host.querySelectorAll('.album-item').length).toBe(0);await act(async()=>host.querySelector<HTMLButtonElement>('.collection-count button')!.click());expect(open).toHaveBeenCalledOnce();await act(async()=>root.unmount());}finally{host.remove();vi.restoreAllMocks();vi.unstubAllGlobals();}
});

it("多选专辑先预览，再使用返回的版本确认合并", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const api = new RMusicClient("http://core.test", "token");
  const records = [{id:"a",title:"专辑 A",artist:"歌手",track_count:1},{id:"b",title:"专辑 B",artist:"歌手",track_count:1}];
  vi.spyOn(api,"request").mockResolvedValue({items:records,total:2});
  const post = vi.spyOn(api,"post").mockResolvedValue({revision:12,items:records.map(record=>({id:record.id,name:record.title,source:"local"}))});
  const select = vi.fn();
  const click = async (label:string) => { await act(async()=>[...host.querySelectorAll<HTMLButtonElement>("button")].find(button=>button.textContent===label)!.click()); };
  try {
    await act(async()=>root.render(<CollectionBrowser api={api} kind="albums" source="" revision={0} select={select} onError={vi.fn()} canMerge/>));
    await click("多选");
    await click("全选本页");
    expect(host.querySelectorAll(".album-item[aria-pressed=true]")).toHaveLength(2);
    expect(select).not.toHaveBeenCalled();
    await click("合并专辑");
    expect(post).toHaveBeenNthCalledWith(1,"/library/catalog/album/a/merge",{other_ids:["b"]});
    await click("确认合并");
    expect(post).toHaveBeenNthCalledWith(2,"/library/catalog/album/a/merge",{other_ids:["b"],expected_revision:12});
    expect(host.textContent).toContain("已合并 2 个专辑条目");
  } finally {
    await act(async()=>root.unmount()); host.remove(); vi.restoreAllMocks(); vi.unstubAllGlobals();
  }
});
