// @vitest-environment jsdom
import {act,useState} from "react";
import {createRoot} from "react-dom/client";
import {expect,it,vi} from "vitest";
import type {Route} from "../App";
import {ProfilePage,StudioShell} from "./StudioShell";

it("手机的我的音乐独立打开，旧皮肤的底栏设置替换为音乐入口",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
 const offline=vi.fn(),logout=vi.fn();
 function Mobile(){
  const [route,setRoute]=useState<Route>("discover");
  const [menu,setMenu]=useState(false);
  return <><StudioShell mobile legacyAndroid layout="studio" route={route} user="listener" device="Android" online
    tabs={["discover","search","library-home","settings"]} query="" search={()=>{}} navigate={setRoute}
    menu={menu} setMenu={setMenu} offline={offline} logout={logout}/>
   {route==="profile"&&<main><ProfilePage user="listener" device="Android" online navigate={setRoute} offline={offline} logout={logout}/></main>}
   {route==="core-connection"&&<main>连接详情</main>}
  </>;
 }
 const host=document.createElement("div"),root=createRoot(host);
 try {
  await act(async()=>root.render(<Mobile/>));
  expect(host.querySelector('nav button[aria-label="设置"]')).toBeNull();
  expect(host.querySelectorAll("nav button")).toHaveLength(5);
  await act(async()=>host.querySelector<HTMLButtonElement>('button[aria-label="我的"]')!.click());
  expect(host.querySelector("main h1")?.textContent).toBe("我的音乐");
  expect(host.querySelector('[role="dialog"]')).toBeNull();
  const core=[...host.querySelectorAll<HTMLButtonElement>("main button")].find(button=>button.textContent?.startsWith("Core"));
  await act(async()=>core!.click());
  expect(host.querySelector("main")?.textContent).toBe("连接详情");
 } finally {
  await act(async()=>root.unmount());vi.unstubAllGlobals();
 }
});


it("Web 底部导航使用定稿的五个入口，并将搜索留在顶栏",async()=>{
 vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
 const host=document.createElement("div"),root=createRoot(host),navigate=vi.fn();
 try {
  await act(async()=>root.render(<StudioShell mobile route="online-media" user="listener" device="Web" online
    query="" search={vi.fn()} navigate={navigate} menu={false} setMenu={vi.fn()} offline={vi.fn()} logout={vi.fn()}/>));
  expect([...host.querySelectorAll("#mob-nav button")].map(button=>button.getAttribute("aria-label"))).toEqual(["首页","曲库","在线媒体","歌单与收藏","播放设备"]);
  expect(host.querySelector('#mob-nav [aria-current="page"]')?.getAttribute("aria-label")).toBe("在线媒体");
  await act(async()=>host.querySelector<HTMLButtonElement>('header button[aria-label="搜索"]')!.click());
  expect(host.querySelector('header input[type="search"]')).not.toBeNull();
 } finally {
  await act(async()=>root.unmount());vi.unstubAllGlobals();
 }
});
