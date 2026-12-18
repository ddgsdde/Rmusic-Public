// @vitest-environment jsdom
import {act} from 'react';
import {createRoot} from 'react-dom/client';
import {it,expect,vi} from 'vitest';
import {RMusicClient} from '@r-music/sdk';
import {Cover} from './components';
import {acquireArtwork} from './artworkCache';

vi.mock('./artworkCache',()=>({acquireArtwork:vi.fn(),cachedArtwork:(_api:unknown,path:string)=>path}));

it('切页复用已解码封面时不重播渐入，切歌和更换账号仍渐入',async()=>{
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT',true);
  vi.stubGlobal('Image',class {src='';async decode(){}});
  vi.mocked(acquireArtwork).mockImplementation(async(_,src)=>({src,release:vi.fn(),invalidate:vi.fn()}));
  const host=document.createElement('div'),root=createRoot(host);
  const api=new RMusicClient('http://fixture','token');
  const render=(src:string,page:number)=>act(async()=>root.render(
    <Cover key={page} track={{title:src,album:src,cover_url:src}} api={api}/>));
  const instant=()=>host.querySelector('.cover-current')!.classList.contains('cover-instant');
  try{
    await render('a',0);expect(instant()).toBe(false);
    await render('a',1);expect(instant()).toBe(true);
    api.artworkRevision++;
    await render('a',1);expect(instant()).toBe(true);
    await render('b',1);expect(instant()).toBe(false);
    await render('a',1);expect(instant()).toBe(false);
    api.token='other';
    await render('a',2);expect(instant()).toBe(false);
  }finally{
    await act(async()=>root.unmount());
    vi.unstubAllGlobals();
  }
});

it('封面解码后渐入，旧图保留到动画结束，迟到的请求不覆盖当前歌曲',async()=>{
  vi.stubGlobal('IS_REACT_ACT_ENVIRONMENT',true);
  const ready = new Map<string,()=>void>();
  vi.stubGlobal('Image',class {
    src = '';
    decode(){return new Promise<void>(resolve=>ready.set(this.src,resolve));}
  });
  const released:string[]=[];
  vi.mocked(acquireArtwork).mockImplementation(async(_,src)=>({
    src, release:()=>{released.push(src)}, invalidate:vi.fn()
  }));
  const host=document.createElement('div'),root=createRoot(host);
  const api=new RMusicClient('http://fixture','token');
  const render=(src:string)=>act(async()=>root.render(<Cover track={{title:src,album:src,cover_url:src}} api={api}/>));
  const decode=(src:string)=>act(async()=>{ready.get(src)!()});
  const images=()=>Array.from(host.querySelectorAll('img'),img=>img.getAttribute('src'));
  try{
    await render('a');
    expect(images()).toEqual([]);
    await decode('a');
    const original=host.querySelector('img');
    await render('b');
    await render('c');
    expect(images()).toEqual(['a']);
    await decode('c');
    await decode('b');
    expect(images()).toEqual(['a','c']);
    expect(host.querySelector('img')).toBe(original);
    expect(released).toEqual(['b']);
    const end=Object.assign(new Event('animationend',{bubbles:true}),{animationName:'cover-arrive'});
    await act(async()=>{host.querySelector('.cover-current')!.dispatchEvent(end)});
    expect(images()).toEqual(['c']);
    expect(released).toEqual(['b','a']);
  }finally{
    await act(async()=>root.unmount());
    vi.unstubAllGlobals();
  }
});
