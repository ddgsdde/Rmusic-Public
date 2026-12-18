import SwiftUI

struct AccountMenuButton: View {
    @Bindable var store: MusicStore
    @Binding var section: String
    @StoredState private var open = false

    private var initial: String {
        let raw = store.user["username"].string ?? store.username
        return String(raw.trimmingCharacters(in: .whitespaces).prefix(1)).uppercased().ifEmpty("U")
    }

    var body: some View {
        Button { open.toggle() } label: {
            Text(initial)
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(MusicStyle.onAccent)
                .frame(width: 30, height: 30)
                .background(MusicStyle.accent, in: Circle())
                .overlay(Circle().strokeBorder(.primary.opacity(0.12)))
        }
        .buttonStyle(.plain)
        .help("账号信息、统计与外观设置")
        .accessibilityLabel("账号与个人数据")
        .popover(isPresented: $open, arrowEdge: .bottom) {
            AccountMenuPopover(store: store, section: $section, close: { open = false })
        }
    }
}

private struct AccountMenuPopover: View {
    @Bindable var store: MusicStore
    @Binding var section: String
    let close: () -> Void
    @Bindable private var appearance = AppearanceStore.shared
    @Environment(\.colorScheme) private var scheme

    @StoredState private var tab = "stats"
    @StoredState private var allStats = ResourceStore()
    @StoredState private var todayStats = ResourceStore()
    @StoredState private var usernameInput = ""
    @StoredState private var currentPassword = ""
    @StoredState private var newPassword = ""
    @StoredState private var confirmPassword = ""
    @StoredState private var totpCode = ""
    @StoredState private var action = WorkflowAction()
    @StoredState private var formError = ""
    @StoredState private var formSuccess = ""

    private var displayName: String {
        let value = store.user["username"].string ?? store.username
        return value.isEmpty ? "用户" : value
    }

    private var roleLabel: String {
        switch store.user["role"].text {
        case "admin": "管理员"
        case "external": "外部账号"
        default: "家庭成员"
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 12) {
                Text(String(displayName.prefix(1)).uppercased())
                    .font(.system(size: 16, weight: .bold))
                    .foregroundStyle(MusicStyle.onAccent)
                    .frame(width: 40, height: 40)
                    .background(MusicStyle.accent, in: Circle())
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 6) {
                        Text(displayName).font(.headline).lineLimit(1)
                        Text(roleLabel)
                            .font(.caption2.weight(.semibold))
                            .padding(.horizontal, 7).padding(.vertical, 2)
                            .background(MusicStyle.accent.opacity(0.14), in: Capsule())
                            .foregroundStyle(MusicStyle.accent)
                    }
                    HStack(spacing: 5) {
                        Circle()
                            .fill(store.connected && store.coreReachable ? Color.green : Color.orange)
                            .frame(width: 6, height: 6)
                        Text(store.outputs.roaming ? "外出模式 · \(store.profile.name)" : store.connectionLabel)
                            .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                }
                Spacer(minLength: 0)
            }

            if !store.bridgeOnly {
                HStack(spacing: 6) {
                    tabChip("个人数据", value: "stats", icon: "chart.bar.xaxis")
                    tabChip("账号与密码", value: "account", icon: "key.fill")
                }
                .padding(3)
                .background(.primary.opacity(0.05), in: Capsule())

                if tab == "stats" {
                    statsTab
                } else {
                    accountTab
                }
            }

            HStack {
                Text("外观模式").font(.caption).foregroundStyle(.secondary)
                Spacer()
                ThemePicker("显示模式", selection: $appearance.mode) {
                    Text("跟随系统").tag("system")
                    Text("浅色").tag("light")
                    Text("深色").tag("dark")
                }.pickerStyle(.segmented).labelsHidden().frame(width: 196)
            }
            .padding(.top, 2)

            Divider()
            HStack {
                Button("Core 连接详情") { section = "connection"; close() }
                    .buttonStyle(.plain).font(.caption).foregroundStyle(.secondary)
                Spacer()
                Button {
                    close()
                    Task { await store.disconnect() }
                } label: {
                    Label("退出登录", systemImage: "rectangle.portrait.and.arrow.right")
                        .font(.caption.weight(.medium))
                        .padding(.horizontal, 11).padding(.vertical, 6)
                        .foregroundStyle(.red)
                        .background(Color.red.opacity(0.09), in: Capsule())
                        .overlay(Capsule().strokeBorder(Color.red.opacity(0.24)))
                }.buttonStyle(.plain)
            }
        }
        .padding(16)
        .frame(width: 344)
        .onAppear { usernameInput = displayName }
        .onDisappear {
            action.cancel()
            currentPassword = ""
            newPassword = ""
            confirmPassword = ""
            totpCode = ""
        }
        .task(id: "\(store.sessionID):\(store.connected):\(tab)") {
            guard store.connected, !store.bridgeOnly, tab == "stats" else { return }
            async let a: Bool = allStats.load("/stats", store: store)
            async let t: Bool = todayStats.load(apiQuery("/stats", ["period_days": "1"]), store: store)
            _ = await (a, t)
        }
    }

    private func tabChip(_ title: String, value: String, icon: String) -> some View {
        let selected = tab == value
        return Button {
            formError = ""; formSuccess = ""; tab = value
        } label: {
            Label(title, systemImage: icon)
                .font(.caption.weight(.medium))
                .frame(maxWidth: .infinity)
                .padding(.vertical, 6)
                .foregroundStyle(selected ? Color.primary : .secondary)
                .background(selected ? MusicStyle.panel(scheme) : .clear, in: Capsule())
        }.buttonStyle(.plain)
    }

    @ViewBuilder private var statsTab: some View {
        let s = allStats.value["summary"]
        let ts = todayStats.value["summary"]
        let totalHours = (s["listened_seconds"].number / 3600)
        let todayMinutes = Int(ts["listened_seconds"].number / 60)
        LazyVGrid(columns: [GridItem(.flexible(), spacing: 8), GridItem(.flexible(), spacing: 8)], spacing: 8) {
            metricCard("累计聆听", String(format: "%.1f 小时", totalHours), sub: "今日 \(todayMinutes) 分钟")
            metricCard("有效播放", "\(s["play_count"].integer) 次", sub: "跳过 \(s["skip_count"].integer) 次")
            metricCard("曲目涉猎", "\(s["unique_tracks"].integer) 首", sub: "\(s["unique_artists"].integer) 位歌手")
            metricCard("活跃天数", "\(s["active_days"].integer) 天", sub: "最长连续 \(s["longest_streak"].integer) 天")
        }
        VStack(spacing: 4) {
            quickRow("完整聆听统计", icon: "chart.bar.xaxis") { section = "stats"; close() }
            quickRow("我的歌单与收藏", icon: "music.note.list") { section = "playlists"; close() }
            quickRow("离线缓存播放器", icon: "arrow.down.circle") { close(); store.openOfflineSheet = true }
            quickRow("设置与账号安全", icon: "gearshape") { section = "settings"; close() }
        }
    }

    private func metricCard(_ title: String, _ value: String, sub: String) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(title).font(.caption2).foregroundStyle(.secondary)
            Text(value).font(.callout.weight(.semibold).monospacedDigit())
            Text(sub).font(.caption2).foregroundStyle(.tertiary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(10)
        .background(MusicStyle.elevated(scheme), in: RoundedRectangle(cornerRadius: 11))
        .overlay(RoundedRectangle(cornerRadius: 11).strokeBorder(MusicStyle.cardBorder(scheme)))
    }

    private func quickRow(_ title: String, icon: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 8) {
                Image(systemName: icon).font(.caption).foregroundStyle(.secondary).frame(width: 16)
                Text(title).font(.callout)
                Spacer()
                Image(systemName: "chevron.right").font(.caption2).foregroundStyle(.tertiary)
            }
            .padding(.horizontal, 10).padding(.vertical, 7)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .background(.primary.opacity(0.03), in: RoundedRectangle(cornerRadius: 9))
    }

    private var accountTab: some View {
        VStack(alignment: .leading, spacing: 8) {
            field("用户名") { TextField("用户名", text: $usernameInput).textFieldStyle(.roundedBorder) }
            field("当前密码") { SecureField("验证当前密码", text: $currentPassword).textFieldStyle(.roundedBorder) }
            field("新密码（不改可留空）") { SecureField("至少 10 个字符", text: $newPassword).textFieldStyle(.roundedBorder) }
            if !newPassword.isEmpty {
                field("确认新密码") { SecureField("再次输入新密码", text: $confirmPassword).textFieldStyle(.roundedBorder) }
            }
            if store.user["totp_enabled"].boolean {
                field("两步验证码") { TextField("6 位动态码", text: $totpCode).textFieldStyle(.roundedBorder) }
            }
            let displayError = formError.isEmpty ? (action.error ?? "") : formError
            if !displayError.isEmpty {
                Text(displayError).font(.caption).foregroundStyle(.red)
            } else if !formSuccess.isEmpty {
                Label(formSuccess, systemImage: "checkmark.circle.fill").font(.caption).foregroundStyle(.green)
            }
            HStack {
                Button("高级安全设置") { section = "settings"; close() }
                    .buttonStyle(.plain).font(.caption).foregroundStyle(.secondary)
                Spacer()
                Button(action.busy ? "保存中…" : "保存账号与密码") { submitCredentials() }
                    .buttonStyle(WorkspacePrimaryButton())
                    .disabled(action.busy || currentPassword.isEmpty || (!newPassword.isEmpty && newPassword.utf8.count < 10) || (newPassword.isEmpty && usernameInput.trimmingCharacters(in: .whitespacesAndNewlines) == displayName))
            }.padding(.top, 4)
        }
    }

    private func field<Content: View>(_ label: String, @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(label).font(.caption2).foregroundStyle(.secondary)
            content()
        }
    }

    private func submitCredentials() {
        formError = ""; formSuccess = ""
        let trimmed = usernameInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { formError = "用户名不能为空"; return }
        if !newPassword.isEmpty && newPassword != confirmPassword {
            formError = "两次输入的新密码不一致"; return
        }
        var body: [String: JSONValue] = ["current_password": .string(currentPassword), "username": .string(trimmed)]
        if !newPassword.isEmpty { body["new_password"] = .string(newPassword) }
        if !totpCode.isEmpty { body["totp"] = .string(totpCode) }
        action.send("/auth/credentials", method: "POST", body: .object(body), store: store) { response in
            store.username = response["user"]["username"].text
            store.user = response["user"]
            currentPassword = ""; newPassword = ""; confirmPassword = ""; totpCode = ""
            formSuccess = "账号信息已更新"
        }
    }
}

private extension String {
    func ifEmpty(_ fallback: String) -> String { isEmpty ? fallback : self }
}
