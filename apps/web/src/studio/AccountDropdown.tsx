import { useEffect, useState, type FormEvent } from "react";
import type { ListeningStats, RMusicClient, User } from "@r-music/sdk";
import {
  ArrowDownToLine,
  ChartNoAxesColumn,
  CheckCircle2,
  ChevronRight,
  Disc3,
  HardDrive,
  Headphones,
  KeyRound,
  ListMusic,
  LogOut,
  Radio,
  Settings,
  ShieldCheck,
  Users,
} from "lucide-react";
import type { Route } from "../App";
import { errorMessage } from "../errorRecovery";
import { cachedResource, loadResource } from "../resourceCache";

function formatListeningDuration(seconds: number) {
  if (seconds < 60) return `${Math.floor(seconds)} 秒`;
  return seconds >= 3600 ? `${(seconds / 3600).toFixed(1)} 小时` : `${Math.floor(seconds / 60)} 分钟`;
}

type PanelTab = "stats" | "account";

const roleLabels: Record<User["role"], string> = {
  admin: "管理员",
  family: "家庭成员",
  external: "外部账号",
};

const sourceLabels: Record<string, string> = {
  local: "本地曲库",
  applemusic: "Apple Music",
  qqmusic: "QQ 音乐",
  unknown: "其他音源",
};

export function AccountDropdown({
  api,
  account,
  onUserChange,
  notify,
  onError,
  username,
  online,
  device,
  mode,
  onModeChange,
  navigate,
  offline,
  openCache,
  logout,
  onClose,
}: {
  api?: RMusicClient;
  account?: User | null;
  onUserChange?: (user: User) => void;
  notify?: (message: string) => void;
  onError?: (error: unknown) => void;
  username: string;
  online: boolean;
  device: string;
  mode?: "system" | "light" | "dark";
  onModeChange?: (mode: "system" | "light" | "dark") => void;
  navigate: (route: Route) => void;
  offline?: () => void;
  openCache?: () => void;
  logout: () => void;
  onClose: () => void;
}) {
  const [tab, setTab] = useState<PanelTab>("stats");
  const [profile, setProfile] = useState<User | null>(account ?? null);
  const [name, setName] = useState(account?.username ?? username);
  const [current, setCurrent] = useState("");
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [formError, setFormError] = useState("");
  const [formSaved, setFormSaved] = useState("");

  const keyAll = "stats:core:0";
  const keyToday = "stats:core:1";
  const [allStats, setAllStats] = useState<ListeningStats | null>(() =>
    api ? cachedResource<ListeningStats>(api, keyAll) ?? null : null,
  );
  const [todayStats, setTodayStats] = useState<ListeningStats | null>(() =>
    api ? cachedResource<ListeningStats>(api, keyToday) ?? null : null,
  );
  const [statsLoading, setStatsLoading] = useState(false);
  const [statsError, setStatsError] = useState("");

  useEffect(() => {
    setProfile(account ?? null);
    setName(account?.username ?? username);
  }, [account, username]);

  // Refresh /auth/me to keep totp_enabled & role accurate inside the dropdown.
  useEffect(() => {
    if (!api) return;
    let active = true;
    const controller = new AbortController();
    void api
      .request<User>("/auth/me", { signal: controller.signal })
      .then((value) => {
        if (active && value && typeof value.username === "string") {
          setProfile(value);
          setName(value.username);
        }
      })
      .catch(() => {});
    return () => {
      active = false;
      controller.abort();
    };
  }, [api, account?.id]);

  // Load personal listening summary silently while the dropdown is open.
  useEffect(() => {
    if (!api || tab !== "stats") return;
    let active = true;
    setStatsLoading(true);
    setStatsError("");
    void Promise.all([
      loadResource(api, keyAll, () => api.request<ListeningStats>("/stats?period_days=0"), 30000),
      loadResource(api, keyToday, () => api.request<ListeningStats>("/stats?period_days=1"), 30000),
    ])
      .then(([all, today]) => {
        if (!active) return;
        setAllStats(all?.summary ? all : null);
        setTodayStats(today?.summary ? today : null);
      })
      .catch((cause) => {
        if (!active || (cause instanceof Error && cause.name === "AbortError")) return;
        setStatsError(errorMessage(cause));
      })
      .finally(() => {
        if (active) setStatsLoading(false);
      });
    return () => {
      active = false;
    };
  }, [api, tab]);

  const effectiveUser = profile ?? account;
  const displayName = effectiveUser?.username || username;
  const roleLabel = effectiveUser?.role ? roleLabels[effectiveUser.role] : "成员";
  const isAdmin = effectiveUser?.role === "admin";

  const go = (route: Route) => {
    onClose();
    navigate(route);
  };

  async function saveAccount(event: FormEvent) {
    event.preventDefault();
    if (!api || !effectiveUser || busy) return;
    setFormError("");
    setFormSaved("");
    if (password !== confirm) {
      setFormError("两次输入的新密码不一致");
      return;
    }
    const trimmed = name.trim();
    if (isAdmin && !trimmed) {
      setFormError("登录账号不能为空");
      return;
    }
    setBusy(true);
    try {
      const result = await api.patch<{ user: User }>("/auth/account", {
        current_password: current,
        totp: code || undefined,
        ...(isAdmin && trimmed !== effectiveUser.username ? { username: trimmed } : {}),
        ...(password ? { new_password: password } : {}),
      });
      setProfile(result.user);
      setName(result.user.username);
      onUserChange?.(result.user);
      setCurrent("");
      setPassword("");
      setConfirm("");
      setCode("");
      const msg = "账号信息已更新，其他设备需重新登录";
      setFormSaved(msg);
      notify?.(msg);
    } catch (cause) {
      setFormError(errorMessage(cause));
      onError?.(cause);
    } finally {
      setBusy(false);
    }
  }

  const totalSec = allStats?.summary?.listened_seconds ?? 0;
  const todaySec = todayStats?.summary?.listened_seconds ?? 0;
  const activeDays =
    allStats?.summary?.active_days ??
    allStats?.days?.filter((day) => day.listened_seconds > 0).length ??
    0;
  const topSources = (allStats?.sources ?? [])
    .filter((item) => item.listened_seconds > 0)
    .slice(0, 3);

  return (
    <div className="account-dropdown" role="dialog" aria-label="账号与个人数据">
      <div className="account-dropdown-head">
        <div className="account-dropdown-avatar" aria-hidden="true">
          {displayName.slice(0, 1).toUpperCase()}
        </div>
        <div className="account-dropdown-identity">
          <div className="account-dropdown-name-row">
            <strong>{displayName}</strong>
            <span className="account-role-pill">{roleLabel}</span>
          </div>
          <small className="account-dropdown-status">
            <i data-online={online} aria-hidden="true" />
            {online ? "核心已连接" : "正在重新连接"} · {device}
          </small>
        </div>
      </div>

      <div className="account-dropdown-tabs" role="tablist" aria-label="账号面板栏目">
        <button
          type="button"
          role="tab"
          aria-selected={tab === "stats"}
          aria-pressed={tab === "stats"}
          onClick={() => setTab("stats")}
        >
          <ChartNoAxesColumn size={14} />
          个人数据
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === "account"}
          aria-pressed={tab === "account"}
          onClick={() => {
            setFormError("");
            setFormSaved("");
            setTab("account");
          }}
        >
          <KeyRound size={14} />
          账号与密码
        </button>
      </div>

      {tab === "stats" ? (
        <div className="account-dropdown-body">
          {api ? (
            allStats?.summary ? (
              <>
                <div className="account-stats-grid">
                  <div className="account-stat-card">
                    <span className="account-stat-label">
                      <Headphones size={12} />
                      累计聆听
                    </span>
                    <strong>{formatListeningDuration(totalSec)}</strong>
                    <small>今日 {formatListeningDuration(todaySec)}</small>
                  </div>
                  <div className="account-stat-card">
                    <span className="account-stat-label">
                      <Radio size={12} />
                      有效播放
                    </span>
                    <strong>{(allStats.summary.play_count ?? 0).toLocaleString()} 次</strong>
                    <small>跳过 {(allStats.summary.skip_count ?? 0).toLocaleString()} 次</small>
                  </div>
                  <div className="account-stat-card">
                    <span className="account-stat-label">
                      <Disc3 size={12} />
                      常听涉猎
                    </span>
                    <strong>{(allStats.summary.unique_tracks ?? 0).toLocaleString()} 首</strong>
                    <small>{(allStats.summary.unique_artists ?? 0).toLocaleString()} 位歌手</small>
                  </div>
                  <div className="account-stat-card">
                    <span className="account-stat-label">
                      <Users size={12} />
                      活跃习惯
                    </span>
                    <strong>{activeDays.toLocaleString()} 天</strong>
                    <small>最长连续 {allStats.summary.longest_streak ?? 0} 天</small>
                  </div>
                </div>
                {topSources.length > 0 && (
                  <div className="account-source-summary">
                    <div className="account-source-summary-head">
                      <span>聆听音源构成</span>
                      <small>
                        {topSources
                          .map(
                            (item) =>
                              `${sourceLabels[item.source] || item.source} ${totalSec ? Math.round((item.listened_seconds / totalSec) * 100) : 0}%`,
                          )
                          .join(" · ")}
                      </small>
                    </div>
                    <div className="account-source-bar" aria-hidden="true">
                      {topSources.map((item) => (
                        <span
                          key={item.source}
                          data-source={item.source}
                          style={{ width: `${totalSec ? (item.listened_seconds / totalSec) * 100 : 0}%` }}
                        />
                      ))}
                    </div>
                  </div>
                )}
              </>
            ) : statsLoading ? (
              <p className="account-dropdown-note">正在读取个人聆听数据…</p>
            ) : (
              <p className="account-dropdown-note">
                {statsError || "暂无个人聆听数据，开始播放后会自动累计。"}
              </p>
            )
          ) : (
            <p className="account-dropdown-note">连接到 Core 后可在此查看个人聆听数据。</p>
          )}

          <div className="account-quick-links">
            <button type="button" onClick={() => go("stats")}>
              <ChartNoAxesColumn size={15} />
              <span>完整聆听统计</span>
              <ChevronRight size={14} className="chevron" />
            </button>
            <button type="button" onClick={() => go("playlists")}>
              <ListMusic size={15} />
              <span>我的歌单与收藏</span>
              <ChevronRight size={14} className="chevron" />
            </button>
            {offline&&<button
              type="button"
              onClick={() => {
                onClose();
                offline();
              }}
            >
              <ArrowDownToLine size={15} />
              <span>本机离线音乐</span>
              <ChevronRight size={14} className="chevron" />
            </button>}
            {openCache&&<button
              type="button"
              onClick={() => {
                onClose();
                openCache();
              }}
            >
              <HardDrive size={15} />
              <span>核心共享缓存</span>
              <ChevronRight size={14} className="chevron" />
            </button>}
            <button type="button" onClick={() => go("settings")}>
              <Settings size={15} />
              <span>设置与插件</span>
              <ChevronRight size={14} className="chevron" />
            </button>
          </div>
        </div>
      ) : (
        <div className="account-dropdown-body">
          <div className="account-info-pills">
            <span className="account-info-chip">
              <ShieldCheck size={13} />
              两步验证：{effectiveUser?.totp_enabled ? "已启用" : "未启用"}
            </span>
            {effectiveUser?.id && (
              <span className="account-info-chip" title={effectiveUser.id}>
                ID：{effectiveUser.id.slice(0, 8)}
              </span>
            )}
          </div>

          {api && effectiveUser ? (
            <form className="account-inline-form" onSubmit={(e) => void saveAccount(e)}>
              {isAdmin && (
                <label>
                  <span>登录账号</span>
                  <input
                    required
                    autoComplete="username"
                    maxLength={80}
                    value={name}
                    onChange={(event) => setName(event.target.value)}
                  />
                </label>
              )}
              <label>
                <span>当前密码</span>
                <input
                  required
                  type="password"
                  autoComplete="current-password"
                  maxLength={1024}
                  value={current}
                  onChange={(event) => setCurrent(event.target.value)}
                />
              </label>
              <label>
                <span>新密码{isAdmin ? "（仅修改账号可留空）" : ""}</span>
                <input
                  required={!isAdmin}
                  type="password"
                  autoComplete="new-password"
                  minLength={10}
                  maxLength={1024}
                  placeholder="至少 10 个字符"
                  value={password}
                  onChange={(event) => setPassword(event.target.value)}
                />
              </label>
              <label>
                <span>确认新密码</span>
                <input
                  required={!!password}
                  type="password"
                  autoComplete="new-password"
                  maxLength={1024}
                  value={confirm}
                  onChange={(event) => setConfirm(event.target.value)}
                />
              </label>
              {effectiveUser.totp_enabled && (
                <label>
                  <span>两步验证码或恢复码</span>
                  <input
                    required
                    autoComplete="one-time-code"
                    maxLength={128}
                    value={code}
                    onChange={(event) => setCode(event.target.value)}
                  />
                </label>
              )}
              {formError && (
                <p className="account-form-error" role="alert">
                  {formError}
                </p>
              )}
              {formSaved && (
                <p className="account-form-success" role="status">
                  <CheckCircle2 size={14} />
                  {formSaved}
                </p>
              )}
              <div className="account-inline-actions">
                <button
                  type="button"
                  className="text-button"
                  onClick={() => go("settings")}
                >
                  管理 2FA 与成员 →
                </button>
                <button
                  type="submit"
                  className="primary"
                  disabled={busy || (!password && name.trim() === effectiveUser.username)}
                >
                  {busy ? "正在保存…" : "保存账号与密码"}
                </button>
              </div>
            </form>
          ) : (
            <div className="account-dropdown-note">
              <p>登录后可在设置中管理账号密码和两步验证。</p>
              <button type="button" className="text-button" onClick={() => go("settings")}>
                前往设置与账号安全 →
              </button>
            </div>
          )}
        </div>
      )}

      {onModeChange && (
        <div className="account-dropdown-theme" role="group" aria-label="显示模式">
          <span>外观模式</span>
          <div className="account-theme-segments">
            {([
              ["system", "跟随系统"],
              ["light", "浅色"],
              ["dark", "深色"],
            ] as const).map(([value, label]) => (
              <button
                key={value}
                type="button"
                aria-pressed={(mode ?? "system") === value}
                onClick={() => onModeChange(value)}
              >
                {label}
              </button>
            ))}
          </div>
        </div>
      )}

      <div className="account-dropdown-footer">
        <button type="button" className="account-footer-link" onClick={() => go("core-connection")}>
          Core 连接详情
        </button>
        <button
          type="button"
          className="account-signout-btn"
          onClick={() => {
            onClose();
            logout();
          }}
        >
          <LogOut size={15} />
          退出登录
        </button>
      </div>
    </div>
  );
}
