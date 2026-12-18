import { useEffect, useState } from "react";
import type { ProviderManifest, RMusicClient, Settings } from "@r-music/sdk";
import { invalidateCoreLyrics, updateCoreLyricDefault } from "./lyricResource";

export function CoreLyricSettings({ api, plugins, onError, notify }: {
  api: RMusicClient;
  plugins: ProviderManifest[];
  onError: (error: unknown) => void;
  notify: (message: string) => void;
}) {
  const [source, setSource] = useState<string>();
  const [translation, setTranslation] = useState<string>();
  const [saving, setSaving] = useState(false);
  const providers = plugins.filter(plugin => plugin.capabilities.includes("lyric_lookup_v1"));

  useEffect(() => {
    const load = new AbortController();
    void api.request<Pick<Settings, "default_lyric_source"|"translation_lyric_source">>("/settings", { signal: load.signal })
      .then(value => {
        if (!load.signal.aborted) {
          setSource(value.default_lyric_source ?? "");
          if(value.translation_lyric_source!==undefined)setTranslation(value.translation_lyric_source??"");
        }
      })
      .catch(error => { if (!load.signal.aborted) onError(error); });
    return () => load.abort();
  }, [api, onError]);

  async function save(next: string) {
    setSaving(true);
    try {
      await api.patch("/settings", { default_lyric_source: next || null });
      setSource(next);
      updateCoreLyricDefault(api, next || null);
      notify("默认歌词源已保存");
    } catch (error) {
      onError(error);
    } finally {
      setSaving(false);
    }
  }
  async function saveTranslation(next:string){
    setSaving(true);
    try {
      await api.patch("/settings",{translation_lyric_source:next||null});
      setTranslation(next);
      invalidateCoreLyrics(api);
      notify("补充译文来源已保存");
    }catch(error){onError(error);}
    finally{setSaving(false);}
  }

  return <section className="settings-section">
    <h2>歌词</h2>
    <label>默认歌词源
      <select aria-label="默认歌词源" disabled={source === undefined || saving} value={source ?? ""}
        onChange={event => void save(event.target.value)}>
        <option value="">跟随歌曲音源</option>
        {source && !providers.some(provider => provider.id === source) &&
          <option value={source} disabled>{source}（暂不可用）</option>}
        {providers.map(provider => <option key={provider.id} value={provider.id}>{provider.name}</option>)}
      </select>
    </label>
    {translation!==undefined&&<label>补充译文来源
      <select aria-label="补充译文来源" disabled={saving} value={translation} onChange={event=>void saveTranslation(event.target.value)}>
        <option value="">使用原歌词自带译文</option>
        {translation&&!providers.some(provider=>provider.id===translation)&&<option value={translation} disabled>{translation}（暂不可用）</option>}
        {providers.map(provider=><option key={provider.id} value={provider.id}>{provider.name}</option>)}
      </select>
    </label>}
    <p className="fine-print">单曲设置优先。首选平台没有匹配时，依次尝试歌曲原来源和其他已启用的歌词来源。</p>
  </section>;
}
