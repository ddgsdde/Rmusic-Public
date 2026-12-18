// @vitest-environment jsdom
import {act} from "react";
import {createRoot} from "react-dom/client";
import {expect,it,vi} from "vitest";
import type {ProviderLoginSession,ProviderManifest,RMusicClient} from "@r-music/sdk";
import {SettingsView} from "./Settings";

const provider:ProviderManifest={
  id:"music-source", name:"测试音源", version:"1.0", api_version:"1", enabled:true, status:"ready",
  capabilities:["login_challenge_v1"],
  authentication:[{id:"login",mode:"credential_form",label:"登录账号",fields:[
    {id:"address",label:"音源地址",kind:"url"},
    {id:"username",label:"账号",kind:"text"},
    {id:"password",label:"密码",kind:"secret"},
  ]}],
};

it("登录等待与验证码共用一个弹窗，失败原地重试且密码已清空",async()=>{
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT",true);
  const host=document.createElement("div");
  document.body.append(host);
  const root=createRoot(host);
  let finishLogin!:(value:ProviderLoginSession)=>void;
  const waiting=new Promise<ProviderLoginSession>(resolve=>{finishLogin=resolve;});
  const post=vi.fn()
    .mockReturnValueOnce(waiting)
    .mockRejectedValueOnce(new Error("账号或密码错误"))
    .mockResolvedValueOnce({status:"authenticated"});
  const submitCode=vi.fn().mockResolvedValue({status:"cancelled"});
  const api={get:vi.fn(async()=>({items:[]})),request:vi.fn(async()=>({authenticated:false})),
    post,providerLoginChallenge:submitCode} as unknown as RMusicClient;
  const dialog=()=>host.querySelector('.anchored-panel');
  const button=(text:string)=>Array.from(host.querySelectorAll("button")).find(button=>button.textContent===text)!;
  const submit=async()=>{
    const form=dialog()!.querySelector("form")!;
    await act(async()=>form.dispatchEvent(new Event("submit",{bubbles:true,cancelable:true})));
  };
  try {
    await act(async()=>root.render(<SettingsView api={api}
      preferences={{theme:"graphite",mode:"dark",low_performance:false,custom_themes:[]}}
      savePreferences={async()=>{}} plugins={[provider]} user={{id:"test",username:"test",role:"admin"}}
      notify={()=>{}} onError={()=>{}} refreshLibrary={()=>{}} profiles={[]} connect={()=>{}} refreshZones={async()=>{}} />));
    await act(async()=>button("登录账号").click());
    const modal=dialog();
    expect(modal).not.toBeNull();
    const address=modal!.querySelector<HTMLInputElement>('input[name="address"]')!;
    const username=modal!.querySelector<HTMLInputElement>('input[name="username"]')!;
    const password=modal!.querySelector<HTMLInputElement>('input[name="password"]')!;
    address.value="http://127.0.0.1:8080";
    username.value="example";
    password.value="placeholder";
    await submit();
    expect(dialog()).toBe(modal);
    expect(modal!.querySelector('[role="status"]')?.textContent).toBe("正在连接账号…");
    expect(modal!.querySelector('input[name="code"]')).toBeNull();
    expect(password.value).toBe("");
    expect(modal!.querySelector<HTMLButtonElement>('header button')?.disabled).toBe(true);
    await act(async()=>finishLogin({status:"verification_required",session_id:"test-session"}));
    expect(dialog()).toBe(modal);
    const code=modal!.querySelector<HTMLInputElement>('input[name="code"]');
    expect(code?.autocomplete).toBe("one-time-code");
    expect(document.activeElement).toBe(code);
    await act(async()=>modal!.querySelector<HTMLButtonElement>('header button')!.click());
    expect(submitCode).toHaveBeenCalledWith("music-source","test-session","");
    expect(dialog()).toBeNull();

    await act(async()=>button("登录账号").click());
    const retry=dialog()!;
    retry.querySelector<HTMLInputElement>('input[name="username"]')!.value="example";
    retry.querySelector<HTMLInputElement>('input[name="password"]')!.value="wrong";
    await submit();
    expect(dialog()).toBe(retry);
    expect(retry.querySelector('[role="alert"]')?.textContent).toBe("账号或密码错误");
    expect(retry.querySelector<HTMLInputElement>('input[name="username"]')?.value).toBe("example");
    expect(retry.querySelector<HTMLInputElement>('input[name="password"]')?.value).toBe("");
    retry.querySelector<HTMLInputElement>('input[name="password"]')!.value="retry";
    await submit();
    expect(dialog()).toBe(retry);
    expect(retry.querySelector('[role="status"]')?.textContent).toBe("登录成功");
    expect(retry.querySelector('input[name="code"]')).toBeNull();
  } finally {
    await act(async()=>root.unmount());
    host.remove();
    vi.unstubAllGlobals();
  }
});
