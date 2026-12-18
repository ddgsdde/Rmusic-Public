import {useEffect, useState} from "react";
import type {RMusicClient} from "@r-music/sdk";
import {errorMessage} from "./errorRecovery";

type Priority = {label: string; order: string; enabled?: string};
const music: Priority[] = [{label: "平台资料优先级", order: "metadata_provider_priority"}];
const artistProfiles: Priority[] = [
  {label: "歌手头像", order: "artist_image_priority", enabled: "artist_image_enabled"},
  {label: "歌手简介", order: "artist_description_priority", enabled: "artist_description_enabled"},
];

type Provider = {id: string; name: string};
type Settings = Record<string, string[] | Provider[] | boolean | undefined>;

export function MetadataPriority({api, artist = false}: {api: RMusicClient; artist?: boolean}) {
  const [draft, setDraft] = useState<Settings>(), [providers, setProviders] = useState<Provider[]>([]);
  const [error, setError] = useState(""), [busy, setBusy] = useState(false), [saved, setSaved] = useState(false);
  const fields = artist ? artistProfiles : music;
  useEffect(() => {
    const request = new AbortController();
    setDraft(undefined);
    setError("");
    void api.request<Settings>("/settings", {signal: request.signal}).then(value => {
      if (request.signal.aborted) return;
      setProviders(value[artist ? "artist_profile_providers" : "metadata_providers"] as Provider[] ?? []);
      const next: Settings = {};
      for (const field of fields) {
        next[field.order] = value[field.order] ?? (artist ? value.artist_profile_priority : undefined) ?? [];
        if (field.enabled) next[field.enabled] = value[field.enabled] ?? true;
      }
      setDraft(next);
    }).catch(error => { if (!request.signal.aborted) setError(errorMessage(error)); });
    return () => request.abort();
  }, [api, artist, fields]);
  async function save() {
    setBusy(true);
    setError("");
    try { await api.patch("/settings", draft); setSaved(true); }
    catch (error) { setError(errorMessage(error)); }
    finally { setBusy(false); }
  }
  function change(key: string, value: boolean | string[]) {
    setDraft(previous => ({...previous, [key]: value}));
    setSaved(false);
  }
  return <section className="settings-section metadata-priority">
    {artist && <h2>歌手资料</h2>}
    <div className={artist ? "metadata-priority-columns" : undefined}>
      {fields.map(field => {
        const order = draft?.[field.order] as string[] | undefined;
        const move = (index: number, step: number) => {
          const next = [...(order ?? [])];
          [next[index], next[index + step]] = [next[index + step], next[index]];
          change(field.order, next);
        };
        return <div key={field.order} className="metadata-priority-group">
          {artist ? <h3>{field.label}</h3> : <h2>{field.label}</h2>}
          {field.enabled && draft && <label className="metadata-acquire"><input type="checkbox" checked={draft[field.enabled] === true} disabled={busy}
            onChange={e => change(field.enabled!, e.target.checked)}/>自动获取{field.label}</label>}
          {order?.map((id, index) => <div className="metadata-priority-row" key={id}>
            <small>{index + 1}</small><strong>{providers.find(provider => provider.id === id)?.name ?? id}</strong>
            <button aria-label={`提高${artist ? `${field.label}的` : ""} ${id} 优先级`} disabled={index === 0 || busy} onClick={() => move(index, -1)}>↑</button>
            <button aria-label={`降低${artist ? `${field.label}的` : ""} ${id} 优先级`} disabled={index === order.length - 1 || busy} onClick={() => move(index, 1)}>↓</button>
          </div>)}
          {order?.length === 0 && <p className="fine-print">暂无已启用的来源</p>}
        </div>;
      })}
    </div>
    {error && <p role="alert">{error}</p>}
    <button disabled={busy || !draft} onClick={() => void save()}>{saved ? "已保存" : artist ? "保存歌手资料设置" : "保存优先级"}</button>
  </section>;
}
