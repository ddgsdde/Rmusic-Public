import {useEffect,useRef,useState} from "react";
import type {ProviderManifest,RMusicClient,PluginDevelopmentCatalog as Tools} from "@r-music/sdk";
import {errorMessage} from "../errorRecovery";
import {saveApiFile} from "../fileDownload";
export function PluginWorkbench({api,plugins}:{api:RMusicClient;plugins:ProviderManifest[]}) {
  const [tools,setTools]=useState<Tools|null>(null),[kind,setKind]=useState("extension"),[id,setId]=useState("my-plugin");
  const [target,setTarget]=useState(""),[error,setError]=useState(""),[notice,setNotice]=useState(""),[busy,setBusy]=useState(false);
  const pending=useRef<AbortController|null>(null);
  useEffect(()=>{const c=new AbortController();pending.current=c;api.request<Tools>("/plugins/development",{signal:c.signal}).then(v=>{if(!c.signal.aborted)setTools(v);}).catch(e=>{if(!c.signal.aborted)setError(errorMessage(e));});return()=>pending.current?.abort();},[api]);
  return <section className="settings-section plugin-workbench"><h2>插件开发工具</h2>
    {error&&<p role="alert">{error}</p>}{notice&&<p role="status">{notice}</p>}
    {tools&&<>
      <p className="fine-print">SDK {tools.sdk_version} · Core 插件 API {tools.api_version}。{tools.trust}</p>
      <div className="identity-editor-grid"><label>模板类型<select value={kind} onChange={e=>setKind(e.target.value)}><option value="extension">普通扩展 · 曲库统计示例</option><option value="source">音源插件 · 搜索示例</option></select></label><label>插件 ID<input maxLength={64} pattern="[a-z][a-z0-9_-]*" value={id} onChange={e=>setId(e.target.value)}/></label></div>
      <p className="fine-print">{kind === "source" ? "在清单中声明音源能力，用 @plugin.method 注册对应接口。模板附带能力与接口对照表。" : "用 @plugin.extension 注册动作，声明输入、输出和所需权限。示例只读取曲库统计。"}</p>
      <button disabled={busy||!/^[a-z][a-z0-9_-]{0,63}$/.test(id)} onClick={async()=>{setBusy(true);setError("");try{await saveApiFile(api,`/plugins/development/template?kind=${kind}&id=${encodeURIComponent(id)}`,`${id}.zip`,{preferRequestedFilename:true});setNotice("模板已下载，包含 Python SDK、清单和入口文件。");}catch(e){setError(errorMessage(e));}finally{setBusy(false);}}}>下载开发模板</button>
      <details><summary>创建、检查与打包命令</summary><div className="plugin-commands">{tools.commands.map(command=><pre key={command}><code>{command}</code></pre>)}</div><p className="fine-print">本地工具使用临时空数据目录，检查清单、RPC 一致性和健康状态。安装前仍由 Core 执行最终兼容性与权限合同检查。</p></details>
      <form className="contract-request" onSubmit={async e=>{e.preventDefault();const c=new AbortController();pending.current=c;setBusy(true);setError("");try{const result=await api.request<{passed:boolean;checks:string[]}>(`/plugins/${encodeURIComponent(target)}/contract-check`,{method:"POST",body:"{}",signal:c.signal});if(!c.signal.aborted)setNotice(result.passed ? "清单和健康检查通过。" + (result.checks.includes("source_methods") ? "音源接口与声明一致。" : result.checks.includes("extension_methods") ? "扩展动作与声明一致。" : "旧版插件未提供方法表。") : "插件检查未通过");}catch(e){if(!c.signal.aborted)setError(errorMessage(e));}finally{if(!c.signal.aborted)setBusy(false);}}}>
        <label>已安装插件<select disabled={busy} required value={target} onChange={e=>setTarget(e.target.value)}><option value="">选择要检查的插件</option>{plugins.map(p=><option key={p.id} value={p.id}>{p.name} · {p.version}</option>)}</select></label><button disabled={busy||!target}>检查插件</button>
      </form>
    </>}
  </section>;
}
