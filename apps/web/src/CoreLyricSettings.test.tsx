// @vitest-environment jsdom
import { RMusicClient, type LyricDocument, type ProviderManifest } from "@r-music/sdk";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { CoreLyricSettings } from "./CoreLyricSettings";
import { invalidateTrackLyricSelection, originalLyricSource, updateCoreLyricDefault, useLyricDocument, useLyricSource } from "./lyricResource";

it("保存或重置 Core 默认歌词源时，只刷新跟随默认的歌词", async () => {
  const api = new RMusicClient("https://core-lyrics.test", "session");
  let source: string | null = null;
  vi.spyOn(api, "request").mockResolvedValue({ default_lyric_source: null });
  const save = vi.spyOn(api, "patch").mockImplementation(async (_, body) => {
    source = (body as { default_lyric_source: string | null }).default_lyric_source;
  });
  const lyrics = vi.spyOn(api, "trackLyrics").mockImplementation(async (_, selected) => ({
    format: "plain", offset_ms: 0, text: "Lyric",
    source: selected === originalLyricSource ? "local" : selected || source || "local",
  } satisfies LyricDocument));
  const plugins = [
    { id: "public-caption", name: "公开歌词", capabilities: ["lyric_lookup_v1"], enabled: false, authenticated: false },
    { id: "streaming", name: "在线播放", capabilities: ["search"], enabled: true },
  ] as ProviderManifest[];
  function Lyrics({ selected }: { selected: string }) {
    const { document } = useLyricDocument(api, "track", selected);
    return <output data-source={selected}>{document?.source}</output>;
  }
  const host = document.createElement("div");
  const root = createRoot(host);
  const onError = vi.fn();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  try {
    await act(async () => root.render(<>
      <CoreLyricSettings api={api} plugins={plugins} onError={onError} notify={vi.fn()} />
      <Lyrics selected="" />
      <Lyrics selected={originalLyricSource} />
    </>));
    const select = host.querySelector<HTMLSelectElement>("select")!;
    const selectSource = (value: string) => act(async () => {
      select.value = value;
      select.dispatchEvent(new Event("change", { bubbles: true }));
    });
    const displayedSource = () => host.querySelector('output[data-source=""]')?.textContent;
    expect(Array.from(select.options, option => option.value)).toEqual(["", "public-caption"]);
    expect(displayedSource()).toBe("local");
    await selectSource("public-caption");
    expect(save).toHaveBeenLastCalledWith("/settings", { default_lyric_source: "public-caption" });
    expect(displayedSource()).toBe("public-caption");
    await act(async () => updateCoreLyricDefault(api, "public-caption"));
    expect(lyrics).toHaveBeenCalledTimes(3);
    await selectSource("");
    expect(save).toHaveBeenLastCalledWith("/settings", { default_lyric_source: null });
    expect(displayedSource()).toBe("local");
    expect(lyrics.mock.calls.filter(([, selected]) => selected === originalLyricSource)).toHaveLength(1);
    expect(host.querySelector('output[data-source="@original"]')?.textContent).toBe("local");
    expect(onError).not.toHaveBeenCalled();
  } finally {
    await act(async () => root.unmount());
    vi.unstubAllGlobals();
  }
});

it("收到账号的录音选择时，旧的浏览器来源偏好不会覆盖 Core", async () => {
  const api = new RMusicClient("https://core-lyrics.test", "session");
  const choice = `rmusic.lyric-source:${api.baseUrl}:shared-track`;
  localStorage.setItem(choice, originalLyricSource);
  vi.spyOn(api, "trackLyrics").mockImplementation(async (_, source) => ({
    format: "plain", offset_ms: 0, text: source ? "旧来源" : "手机选中的录音", source: source ? "local" : "qqmusic",
  }));
  function Lyrics() {
    const [source] = useLyricSource(api, "shared-track");
    const { document } = useLyricDocument(api, "shared-track", source);
    return <output>{document?.text}</output>;
  }
  const host = document.createElement("div");
  const root = createRoot(host);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  try {
    await act(async () => root.render(<Lyrics />));
    expect(host.textContent).toBe("旧来源");
    await act(async () => invalidateTrackLyricSelection(api, "shared-track"));
    expect(localStorage.getItem(choice)).toBeNull();
    expect(host.textContent).toBe("手机选中的录音");
  } finally {
    await act(async () => root.unmount());
    localStorage.removeItem(choice);
    vi.unstubAllGlobals();
  }
});
