import SwiftUI

struct SleepTimerButton: View {
    @Bindable var store: MusicStore
    var compact = false
    @StoredState private var open = false

    var body: some View {
        Button { open.toggle() } label: {
            if let label = store.sleepTimerLabel, !compact {
                HStack(spacing: 5) {
                    Image(systemName: "moon.zzz.fill")
                        .font(.system(size: 12, weight: .semibold))
                    Text(label)
                        .font(.system(size: 11, weight: .medium).monospacedDigit())
                }
                .padding(.horizontal, 10)
                .frame(height: 30)
                .foregroundStyle(MusicStyle.accent)
                .background(MusicStyle.accent.opacity(0.14), in: Capsule())
                .overlay(Capsule().strokeBorder(MusicStyle.accent.opacity(0.32)))
            } else {
                Image(systemName: store.sleepTimerMode == .off ? "moon" : "moon.zzz.fill")
                    .font(.system(size: 14))
                    .foregroundStyle(store.sleepTimerMode == .off ? .secondary : MusicStyle.accent)
                    .frame(width: 30, height: 30)
                    .contentShape(Circle())
            }
        }
        .buttonStyle(.plain)
        .help(store.sleepTimerLabel.map { "睡眠定时：\($0)" } ?? "睡眠定时")
        .accessibilityLabel(store.sleepTimerLabel.map { "睡眠定时：\($0)" } ?? "睡眠定时")
        .popover(isPresented: $open, arrowEdge: .bottom) {
            SleepTimerPopover(store: store, close: { open = false })
        }
    }
}

private struct SleepTimerPopover: View {
    @Bindable var store: MusicStore
    let close: () -> Void
    @Environment(\.colorScheme) private var scheme
    private let presets = [15, 30, 45, 60, 90]

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("睡眠定时").font(.headline)
                Spacer()
                Button("关闭", systemImage: "xmark", action: close)
                    .labelStyle(.iconOnly).buttonStyle(MusicControlStyle())
            }
            HStack(spacing: 12) {
                Image(systemName: store.sleepTimerMode == .off ? "moon" : "moon.zzz.fill")
                    .font(.system(size: 20))
                    .foregroundStyle(store.sleepTimerMode == .off ? .secondary : MusicStyle.accent)
                    .frame(width: 36, height: 36)
                    .background(MusicStyle.accent.opacity(store.sleepTimerMode == .off ? 0.08 : 0.16), in: Circle())
                VStack(alignment: .leading, spacing: 3) {
                    Text(statusTitle).font(.callout.weight(.semibold))
                    Text(statusDetail).font(.caption).foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
            }
            .padding(12)
            .background(MusicStyle.elevated(scheme), in: RoundedRectangle(cornerRadius: 14))
            .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(MusicStyle.cardBorder(scheme)))

            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: 3), spacing: 8) {
                ForEach(presets, id: \.self) { minutes in
                    let active: Bool = {
                        if case .countdown(_, let m) = store.sleepTimerMode { return m == minutes }
                        return false
                    }()
                    presetButton("\(minutes) 分钟", active: active) {
                        store.startSleepTimer(minutes: minutes)
                        close()
                    }
                }
                let eotActive: Bool = {
                    if case .endOfTrack = store.sleepTimerMode { return true }
                    return false
                }()
                presetButton("播完当前这首", active: eotActive, disabled: store.zone?.track == nil) {
                    store.startSleepTimerEndOfTrack()
                    close()
                }
            }

            if store.sleepTimerMode != .off {
                Divider()
                HStack {
                    Spacer()
                    Button(role: .destructive) {
                        store.cancelSleepTimer()
                        close()
                    } label: {
                        Text("取消定时")
                            .font(.callout.weight(.medium))
                            .padding(.horizontal, 14).padding(.vertical, 6)
                            .foregroundStyle(.red)
                            .background(Color.red.opacity(0.09), in: Capsule())
                            .overlay(Capsule().strokeBorder(Color.red.opacity(0.28)))
                    }.buttonStyle(.plain)
                }
            }
        }
        .padding(18)
        .frame(width: 340)
    }

    private func presetButton(_ title: String, active: Bool, disabled: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 5) {
                Image(systemName: active ? "moon.zzz.fill" : "moon")
                    .font(.system(size: 11))
                Text(title).font(.system(size: 12, weight: .medium)).lineLimit(1)
            }
            .frame(maxWidth: .infinity)
            .frame(height: 36)
            .foregroundStyle(active ? MusicStyle.accent : .primary)
            .background(active ? MusicStyle.accent.opacity(0.14) : Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 11))
            .overlay(RoundedRectangle(cornerRadius: 11).strokeBorder(active ? MusicStyle.accent.opacity(0.45) : Color.primary.opacity(0.08)))
        }
        .buttonStyle(.plain)
        .disabled(disabled)
        .opacity(disabled ? 0.45 : 1)
    }

    private var statusTitle: String {
        switch store.sleepTimerMode {
        case .off: "尚未开启睡眠定时"
        case .endOfTrack(_, let title): "《\(title)》播完后暂停"
        case .countdown: "将于 \(store.sleepTimerLabel ?? "") 后暂停"
        }
    }

    private var statusDetail: String {
        switch store.sleepTimerMode {
        case .off: "选定预设时长后，到达时间将轻柔暂停当前播放。"
        case .endOfTrack: "当前曲目自然结束后自动停止继续播放。"
        case .countdown: "定时器运行期间可随时延长或取消。"
        }
    }
}
