import type {MobileUI} from "../mobileAppearance";
import {androidDefaultTabs,defaultTabs,tabNames,type Tab} from "./skins";
import {useEffect,useRef,useState} from "react";
import {useSlidingIndicator} from "./SlidingTabs";
import {ArrowDownToLine,BookOpen,ChevronDown,ChevronRight,Globe2,ChartNoAxesColumn,CircleUserRound,Compass,Disc3,Heart,House,Keyboard,LibraryBig,ListMusic,LogOut,PanelLeftClose,PanelLeftOpen,Search,Settings,SlidersHorizontal,Speaker} from "lucide-react";
import type {RMusicClient,User} from "@r-music/sdk";
import type {Route} from "../App";
import {AccountDropdown} from "./AccountDropdown";

const libraryRoutes:Route[]=["library","albums","artists","library-folders","library-manage"];
const primary=[
 {id:"library-home",name:"首页",icon:House},{id:"library",name:"曲库",icon:LibraryBig},
 {id:"online-media",name:"在线媒体",icon:Globe2},{id:"playlists",name:"歌单与收藏",icon:ListMusic},
 {id:"favorites",name:"我喜欢",icon:Heart},
 {id:"zones",name:"播放设备",icon:Speaker},{id:"dsp",name:"DSP 声学",icon:SlidersHorizontal},{id:"stats",name:"聆听统计",icon:ChartNoAxesColumn},
 {id:"settings",name:"设置与插件",icon:Settings},
] as const;
export function routeTitle(route:Route){
  if(libraryRoutes.includes(route))return "曲库";
  return primary.find(r=>r.id===route)?.name||({discover:"发现",favorites:"歌单与收藏","daily-playlist":"每日歌单",profile:"我的音乐","core-connection":"Core 连接",search:"搜索",zones:"播放设备",quality:"音质与缓存",player:"正在播放"} as Record<string,string>)[route]||"音乐";
}
export function Mark(){
  return <img className="record-mark" width="31" height="31" src="./coast/mark.svg" alt=""/>;
}
function CoreNodeIcon(){
  return <svg viewBox="0 0 24 24" width="18" height="18" fill="none" aria-hidden="true">
    <circle cx="12" cy="12" r="8.2" stroke="currentColor" strokeWidth="1.5" strokeOpacity="0.32" strokeDasharray="3.2 2.4"/>
    <circle cx="12" cy="12" r="5.2" stroke="currentColor" strokeWidth="1.6"/>
    <circle cx="12" cy="12" r="2.2" fill="currentColor"/>
  </svg>;
}
export function ProfilePage({user, online, device, navigate, offline, logout}:{
 user:string;online:boolean;device:string;navigate:(route:Route)=>void;offline?:()=>void;logout:()=>void;
}){
 const groups=[
  {title:"音乐",items:[
   {label:"我喜欢",icon:Heart,action:()=>navigate("favorites")},
   ...(offline?[{label:"本机离线音乐",icon:ArrowDownToLine,action:offline}]:[]),
   {label:"播放列表",icon:ListMusic,action:()=>navigate("playlists")},
   {label:"聆听统计",icon:ChartNoAxesColumn,action:()=>navigate("stats")},
  ]},
  {title:"设备与应用",items:[
   {label:"播放设备",icon:Speaker,action:()=>navigate("zones")},
   {label:"设置",icon:Settings,action:()=>navigate("settings")},
  ]},
 ];
 return <div className="mobile-profile-page">
  <header className="mobile-profile-account">
   <div><h1>我的音乐</h1><p><strong>{user}</strong><span aria-hidden="true">·</span>{device}</p></div>
   <span aria-hidden="true">{user.slice(0,1).toUpperCase()}</span>
  </header>
  <button type="button" className="mobile-profile-core" onClick={()=>navigate("core-connection")}>
   <span className="mobile-profile-core-icon"><CoreNodeIcon/></span>
   <span><strong>Core</strong><small>{online?"已连接":"正在重连"}<span aria-hidden="true"> · </span>链路与备用地址</small></span>
   <ChevronRight size={17} aria-hidden="true"/>
  </button>
  {groups.map(group=><section className="mobile-profile-group" key={group.title}>
   <h2>{group.title}</h2>
   <div className="mobile-profile-links">
    {group.items.map(({label,icon:Icon,action})=><button type="button" key={label} onClick={action}>
     <Icon size={18} aria-hidden="true"/><span>{label}</span><ChevronRight size={16} aria-hidden="true"/>
    </button>)}
   </div>
  </section>)}
  <button type="button" className="mobile-profile-signout" onClick={logout}><LogOut size={16}/>退出登录</button>
 </div>;
}
const tabIcons={discover:Compass,"online-media":Globe2,search:Search,"library-home":House,library:BookOpen,playlists:ListMusic,favorites:Heart,stats:ChartNoAxesColumn,zones:Speaker,settings:Settings};
export function StudioShell({mobile,railHidden=false,toggleRail,inert=false,layout="studio",legacyAndroid=false,route,user,api,account,onUserChange,notify,onError,tabs=legacyAndroid?androidDefaultTabs:defaultTabs,online,device,output,mode,onModeChange,showZones,onShortcuts,query,search,navigate,menu,setMenu,offline,openCache,logout}:{
 mobile:boolean;railHidden?:boolean;toggleRail?:()=>void;inert?:boolean;layout?:MobileUI;legacyAndroid?:boolean;route:Route;user:string;api?:RMusicClient;account?:User|null;onUserChange?:(user:User)=>void;notify?:(message:string)=>void;onError?:(error:unknown)=>void;tabs?:Tab[];online:boolean;device:string;output?:string;mode?:"system"|"light"|"dark";onModeChange?:(mode:"system"|"light"|"dark")=>void;
 showZones?:()=>void;onShortcuts?:()=>void;query:string;search:(v:string)=>void;navigate:(r:Route)=>void;menu:boolean;setMenu:(v:boolean)=>void;offline?:()=>void;openCache?:()=>void;logout:()=>void;
}){
 const searchInput=useRef<HTMLInputElement>(null);
 const profileAnchor=useRef<HTMLDivElement>(null);
 const [searchOpen,setSearchOpen]=useState(false);
 const {group,indicator}=useSlidingIndicator(`${mobile}:${route}`);
 useEffect(()=>{if(mobile&&!legacyAndroid&&searchOpen)searchInput.current?.focus();},[mobile,legacyAndroid,searchOpen]);
 useEffect(()=>{
  if(mobile||!menu)return;
  const onPointerDown=(event:PointerEvent)=>{
   if(!profileAnchor.current?.contains(event.target as Node))setMenu(false);
  };
  const onKeyDown=(event:KeyboardEvent)=>{
   if(event.key==="Escape")setMenu(false);
  };
  document.addEventListener("pointerdown",onPointerDown);
  window.addEventListener("keydown",onKeyDown);
  return()=>{
   document.removeEventListener("pointerdown",onPointerDown);
   window.removeEventListener("keydown",onKeyDown);
  };
 },[mobile,menu,setMenu]);
 useEffect(()=>{
  if(mobile&&legacyAndroid)return;
  const shortcut=(event:KeyboardEvent)=>{
   if((event.metaKey||event.ctrlKey)&&event.key.toLowerCase()==="k"){event.preventDefault();if(mobile)setSearchOpen(true);else searchInput.current?.focus();}
  };
  window.addEventListener("keydown",shortcut);
  return()=>window.removeEventListener("keydown",shortcut);
 },[mobile,legacyAndroid]);
 const mobileTabs=legacyAndroid?tabs.map(id=>id==="settings"?([...defaultTabs,"playlists","zones"] as Tab[]).find(tab=>!tabs.includes(tab))??"zones":id):[...defaultTabs,"zones"] as Tab[];
 const profileActive=route==="profile"||route==="core-connection"||route==="settings";
 const active=(id:Route)=>id===route||id==="library"&&libraryRoutes.includes(route);
 const go=(r:Route)=>{setMenu(false);setSearchOpen(false);navigate(r);};
 if(mobile&&route==="player")return null;
 const searchBox=<label className="studio-search"><Search size={18}/><input ref={searchInput} type="search" autoFocus={mobile&&!legacyAndroid} value={query} placeholder="搜索歌曲、专辑、艺术家" aria-label="搜索歌曲、专辑、艺术家" onChange={e=>search(e.target.value)} onKeyDown={e=>{if(e.key==="Escape"||e.key==="Enter"&&!e.nativeEvent.isComposing)e.currentTarget.blur();}}/>{!mobile&&<kbd>⌘ K</kbd>}</label>;
 return <>
  {!mobile&&<>
   <aside id="music-navigation" data-collapsed={railHidden} className="record-rail" aria-label="音乐导航">
    <button className="studio-brand" aria-label="R-Music 首页" onClick={()=>go("library-home")}><Mark/><b>R-Music</b></button>
    <nav aria-label="主导航" ref={group}>
      <span className="rail-indicator" ref={indicator} aria-hidden="true"/>
      {primary.map(({id,name,icon:Icon},index)=><div className="rail-entry" key={id}>
        {(index===0||index===5)&&<div className="rail-group-label">{index===0?"聆听空间":"声学与核心"}</div>}
        <button aria-label={name} title={name} aria-current={active(id)?"page":undefined} onClick={()=>go(id)}><Icon size={17}/><span>{name}</span></button></div>)}
    </nav>
    <button className="record-core" data-online={online} onClick={()=>go("core-connection")} aria-label="Core 连接状态" title={online?"Core · 已连接":"Core · 正在重连"}><span className="record-core-badge"><CoreNodeIcon/></span><div><strong>Core</strong><small><i data-online={online}/>{online?"已连接":"正在重连"}</small></div></button>
   </aside>
   <header className="studio-mast">
    <div className="mast-search-group">
      <button className="studio-tool" aria-label={railHidden?"展开左侧导航":"收起左侧导航"} title={railHidden?"展开左侧导航":"收起左侧导航"} aria-expanded={!railHidden} aria-controls="music-navigation" onClick={toggleRail}>
        {railHidden?<PanelLeftOpen/>:<PanelLeftClose/>}
      </button>
      {searchBox}
    </div>
    <div className="studio-mast-end">{onShortcuts&&<button className="studio-tool" aria-label="快捷键 (?)" title="键盘快捷键 (?)" onClick={onShortcuts}><Keyboard size={16}/></button>}<button className="record-output" onClick={showZones??(()=>go("zones"))} aria-label="选择播放设备" title={output}><Speaker size={18}/><span>{output||"选择播放设备"}</span><ChevronDown size={14}/></button>
    <div className="studio-profile-anchor" ref={profileAnchor}>
     <button className="studio-profile" aria-label="打开账号与导航" aria-expanded={menu} aria-haspopup="dialog" onClick={()=>setMenu(!menu)}>{user.slice(0,1).toUpperCase()}</button>
     {menu&&<AccountDropdown api={api} account={account} onUserChange={onUserChange} notify={notify} onError={onError} username={user} online={online} device={device} mode={mode} onModeChange={onModeChange} navigate={navigate} offline={offline} openCache={openCache} logout={logout} onClose={()=>setMenu(false)}/>}
    </div></div>
   </header>
  </>}
  {mobile&&!legacyAndroid&&<header className="editorial-phone-mast" inert={inert||undefined}>
    <div><button className="studio-brand" aria-label="R-Music 首页" onClick={()=>go("library-home")}><Mark/><b>R-Music</b></button>
      <button className="studio-tool" aria-label="搜索" aria-expanded={searchOpen||route==="search"} onClick={()=>{if(route==="search"){search("");go("library-home");}else setSearchOpen(!searchOpen);}}><Search size={17}/></button>
      <button className="record-output" aria-label="选择播放设备" onClick={showZones??(()=>go("zones"))}><Speaker size={15}/><span>{output||"设备"}</span></button>
      <button className="studio-tool" aria-label="设置与插件" onClick={()=>go("settings")}><Settings size={17}/></button>
    </div>
    {(searchOpen||route==="search")&&<div className="editorial-phone-search">{searchBox}</div>}
  </header>}
  {mobile&&legacyAndroid&&route==="search"&&<div inert={inert||undefined} className="studio-phone-search">{searchBox}</div>}
  {mobile&&<nav id={legacyAndroid?undefined:"mob-nav"} inert={inert||undefined} className={legacyAndroid&&(layout==="classic"||layout==="liser")?"music-mobile-dock":"studio-dock"} style={{gridTemplateColumns:`repeat(${mobileTabs.length+(legacyAndroid?1:0)}, minmax(0,1fr))`}} aria-label="主导航">{mobileTabs.map(id=>{
    const Icon=legacyAndroid&&id==="discover"?Disc3:tabIcons[id],name=legacyAndroid&&id==="discover"?"发现":tabNames[id];
    const compactName=!legacyAndroid?({playlists:"歌单","online-media":"在线",zones:"设备"} as Partial<Record<Tab,string>>)[id]??name:name;
    return <button key={id} aria-label={name} aria-current={active(id)?"page":undefined} onClick={()=>go(id)}><Icon size={19}/><span>{compactName}</span></button>;
  })}{legacyAndroid&&<button aria-label="我的" aria-current={profileActive?"page":undefined} onClick={()=>go("profile")}><CircleUserRound size={21}/><span>我的</span></button>}</nav>}
 </>;
}
