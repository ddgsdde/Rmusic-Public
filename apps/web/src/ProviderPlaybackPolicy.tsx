import { useEffect, useState } from "react";
import type { CacheRetention, PlaybackStartMode, ProviderManifest, ProviderPlaybackPolicy as Policy, RMusicClient } from "@r-music/sdk";

const streamPolicies: Record<CacheRetention, Policy> = {
  manual: "stream_manual", after_listening: "stream_after_listening", always: "stream_all",
};
const retentionLabels: Record<CacheRetention, string> = {
  manual: "仅手动入库", after_listening: "实际听满 30% 后入库", always: "完整获取后自动入库",
};
type Selection = {start: PlaybackStartMode; retention: CacheRetention};

type Props = {
  api: RMusicClient;
  provider: ProviderManifest;
  onError: (error: unknown) => void;
};

function OriginalDownloadConcurrency({ api, provider, onError }: Props) {
  const [options, setOptions] = useState<{concurrency: number; max: number} | null>(null);
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    const controller = new AbortController();
    void api.providerDownloadConcurrency(provider.id, controller.signal).then(result => {
      if (!controller.signal.aborted) setOptions(result);
    }).catch(error => {
      if (!controller.signal.aborted) onError(error);
    });
    return () => controller.abort();
  }, [api, provider.id, onError]);

  return <label className="provider-quality">完整下载并发
    <select aria-label={`${provider.name}完整下载并发`} value={options?.concurrency ?? ""} disabled={!options || saving} onChange={event => {
      setSaving(true);
      void api.setProviderDownloadConcurrency(provider.id, Number(event.target.value))
        .then(setOptions).catch(onError).finally(() => setSaving(false));
    }}>
      {!options && <option value="">正在读取…</option>}
      {options && Array.from({length: options.max}, (_, index) => index + 1).map(limit =>
        <option key={limit} value={limit}>{limit === 1 ? "1 首（串行）" : `最多 ${limit} 首`}</option>)}
    </select>
    <small>当前曲优先。空闲时预下载下一首，音源繁忙会自动切回串行。</small>
  </label>;
}

export function ProviderPlaybackPolicy({ api, provider, onError }: Props) {
  const [selection, setSelection] = useState<Selection | null>(null);
  const [saving, setSaving] = useState(false);
  const options = provider.playback_policies ?? [];
  useEffect(() => {
    const controller = new AbortController();
    void api.providerPlaybackPolicy(provider.id, controller.signal).then(result => {
      if (controller.signal.aborted) return;
      setSelection({
        start: result.start ?? (result.policy === "download_first" ? "download_first" : "stream"),
        retention: result.retention ?? (result.policy === "stream_all" ? "always"
          : result.policy === "stream_after_listening" ? "after_listening" : "manual"),
      });
    }).catch(error => {
      if (!controller.signal.aborted) onError(error);
    });
    return () => controller.abort();
  }, [api, provider.id, onError]);

  const retentions = Object.keys(retentionLabels) as CacheRetention[];
  const stream = retentions.filter(retention => options.includes(streamPolicies[retention]));
  const change = (next: Selection) => {
    setSaving(true);
    void api.setProviderCachePolicy(provider.id, next.start, next.retention)
      .then(result => setSelection({start: result.start, retention: result.retention}))
      .catch(onError).finally(() => setSaving(false));
  };
  return <><label className="provider-quality">起播方式
    <select aria-label={`${provider.name}起播方式`} disabled={!selection || saving} value={selection?.start ?? ""} onChange={event => {
      if (!selection) return;
      const start = event.target.value as PlaybackStartMode;
      change({start,retention:start === "stream" && !stream.includes(selection.retention) ? stream[0] : selection.retention});
    }}>
      {!selection && <option value="">正在读取…</option>}
      {(stream.length > 0 || selection?.start === "stream") && <option value="stream">边下载边播</option>}
      {(options.includes("download_first") || selection?.start === "download_first") && <option value="download_first">完整下载后播放</option>}
    </select>
  </label>
  <label className="provider-quality">长期保留
    <select aria-label={`${provider.name}长期保留`} disabled={!selection || saving} value={selection?.retention ?? ""} onChange={event => {
      if (selection) change({...selection,retention:event.target.value as CacheRetention});
    }}>
      {!selection && <option value="">正在读取…</option>}
      {retentions.filter(retention => selection?.start === "download_first" || stream.includes(retention)
        || selection?.retention === retention).map(retention => <option key={retention} value={retention}>{retentionLabels[retention]}</option>)}
    </select>
    <small>配置长期入库目录和配额后生效。</small>
  </label>
  {provider.original_download_concurrency && <OriginalDownloadConcurrency api={api} provider={provider} onError={onError}/>}
  </>;
}
