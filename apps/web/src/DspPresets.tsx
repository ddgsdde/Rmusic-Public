import {useEffect,useRef,useState} from "react";
import type {DspConfig,DspPreset,DspPresetInput,RMusicClient,Zone} from "@r-music/sdk";

export function DspPresets({api,zoneId,config,disabled,onApplied,onError}:{
  api:RMusicClient;zoneId:string;config:DspConfig;disabled:boolean;
  onApplied:(zone:Zone)=>void;onError:(error:unknown)=>void;
}) {
  const [open,setOpen]=useState(false),[items,setItems]=useState<DspPreset[]>([]);
  const [selected,setSelected]=useState(""),[name,setName]=useState("");
  const [busy,setBusy]=useState(false),[message,setMessage]=useState("");
  const input=useRef<HTMLInputElement>(null);

  useEffect(()=>{
    if(!open)return;
    const controller=new AbortController();
    void api.listDspPresets(controller.signal).then(value=>{
      if(!controller.signal.aborted)setItems(value.items);
    }).catch(error=>{if(!controller.signal.aborted){onError(error);setMessage("预设加载失败");}});
    return ()=>controller.abort();
  },[api,onError,open]);

  async function run(work:()=>Promise<void>) {
    setMessage("");setBusy(true);
    try{await work();}catch(error){onError(error);setMessage("操作失败");}finally{setBusy(false);}
  }

  async function save(value:DspPresetInput,id?:string) {
    const preset=await api.saveDspPreset(value,id);
    setItems(current=>[...current.filter(item=>item.id!==preset.id),preset].sort((a,b)=>a.name.localeCompare(b.name)));
    setSelected(preset.id);setName(preset.name);setMessage("已保存共享预设");
  }

  function imported(file:File) {
    void run(async()=>{
      const value=JSON.parse(await file.text()) as Partial<DspPresetInput>|null;
      if(typeof value?.name!=="string"||!value.config||typeof value.config!=="object"||Array.isArray(value.config)){
        throw new Error("请选择包含 name 和 config 的 DSP 预设 JSON 文件");
      }
      await save({name:value.name,config:value.config});
    });
  }

  return <details className="dsp-shared-presets" onToggle={event=>setOpen(event.currentTarget.open)}>
    <summary>共享 DSP 预设</summary>
    {open&&<div className="file-actions">
      <label>预设<select value={selected} disabled={busy} onChange={event=>{
        setSelected(event.target.value);setName(items.find(item=>item.id===event.target.value)?.name??"");
      }}>
        <option value="">新建预设</option>
        {items.map(item=><option key={item.id} value={item.id}>{item.name}</option>)}
      </select></label>
      <label>预设名称<input type="text" maxLength={100} value={name} disabled={busy} onChange={event=>setName(event.target.value)}/></label>
      <button type="button" disabled={busy||!name.trim()} onClick={()=>void run(()=>save({name,config},selected||undefined))}>{selected?"更新为当前配置":"保存当前配置"}</button>
      <button type="button" disabled={busy||disabled||!selected} onClick={()=>void run(async()=>{
        onApplied(await api.applyDspPreset(selected,zoneId));setMessage("共享预设已应用");
      })}>应用预设</button>
      {selected&&<button type="button" disabled={busy} onClick={()=>void run(async()=>{
        await api.deleteDspPreset(selected);setItems(current=>current.filter(item=>item.id!==selected));
        setSelected("");setName("");setMessage("已删除共享预设");
      })}>删除预设</button>}
      <button type="button" disabled={busy} onClick={()=>input.current?.click()}>导入 JSON</button>
      <input hidden ref={input} type="file" accept="application/json,.json" onChange={event=>{
        const file=event.target.files?.[0];event.target.value="";if(file)imported(file);
      }}/>
      {message&&<span role="status">{message}</span>}
    </div>}
  </details>;
}
