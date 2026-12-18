import {useEffect,useState} from "react";
import type {RMusicClient} from "@r-music/sdk";
import {QuickSettings} from "./WorkspacePanels";

export function LoginArtwork({api}:{api:RMusicClient}){
 const [open,setOpen]=useState(false),[busy,setBusy]=useState(false),[draft,setDraft]=useState<File>(),[error,setError]=useState("");
 const [url,setUrl]=useState(""),[revision,setRevision]=useState(0);
 const reset=()=>{setDraft(undefined);setError("");setOpen(false)};
 useEffect(()=>{
   if(!draft){setUrl("");return}
   const preview=URL.createObjectURL(draft);setUrl(preview);
   return ()=>URL.revokeObjectURL(preview);
 },[draft]);
 async function save(remove=false){
   if(busy)return;
   setBusy(true);setError("");
   try{
    if(remove)await api.request("/login-art",{method:"DELETE"});
    else if(draft)await api.request("/login-art",{method:"PUT",body:draft,headers:{"Content-Type":draft.type}});
    else return;
    setDraft(undefined);setRevision(v=>v+1);
   }catch(e){setError(e instanceof Error?e.message:"图片未能保存")}
   finally{setBusy(false)}
 }
 return <section className="settings-section"><h3>登录页图片</h3>
 <p>所有访问此 Core 登录页的人都能看到这张图片。</p>
 <button onClick={()=>setOpen(!open)}>更换登录图</button>
 {open&&<QuickSettings title="登录页图片" closeDisabled={busy} onClose={reset}>
 <img key={url+revision} alt="登录图预览" style={{width:"100%",height:168,objectFit:"cover",borderRadius:12}}
 src={url||api.baseUrl+"/api/v1/login-art?v="+revision} onError={e=>{if(url){setError("图片无法读取");setDraft(undefined)}else if(!e.currentTarget.src.endsWith("/coast/sea.jpg"))e.currentTarget.src="/coast/sea.jpg"}}/>
 <label>选择 JPEG、PNG 或 WebP，最大 6 MiB<input type="file" accept="image/jpeg,image/png,image/webp" disabled={busy} onChange={e=>{
   const file=e.target.files?.[0];e.target.value="";if(!file)return;
   const invalid=file.size>6*1024*1024||!["image/jpeg","image/webp","image/png"].includes(file.type);
   setError(invalid?"请检查图片的格式和大小":"");setDraft(invalid?undefined:file);
 }}/></label>
 {error?<span role="alert">{error}</span>:revision>0&&!draft&&<span role="status">已更新登录图</span>}
 <div style={{display:"flex",gap:10}}><button className="primary" disabled={busy||!draft} onClick={()=>void save()}>保存</button>
 <button disabled={busy} onClick={()=>void save(true)}>恢复默认图</button></div>
 </QuickSettings>}</section>;
}
