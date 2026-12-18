import SwiftUI

/// Shared spacing, color and typography for the listening workspace.
@MainActor
enum MusicStyle {
    static var accent: Color {
        let appearance = AppearanceStore.shared
        if let scheme = appearance.scheme {
            return EditorialPalette.color(appearance.theme.palette(scheme).accent)
        }
        return appearance.theme.accent
    }
    static var onAccent: Color {
        let theme = AppearanceStore.shared.theme
        if let scheme = AppearanceStore.shared.scheme { return EditorialPalette.color(theme.palette(scheme).onAccent) }
        return EditorialPalette.adaptive(theme.palette(.light).onAccent, theme.palette(.dark).onAccent)
    }
    static func canvas(_ scheme: ColorScheme) -> Color { AppearanceStore.shared.theme.canvas(scheme) }
    static func rail(_ scheme: ColorScheme) -> Color { AppearanceStore.shared.theme.rail(scheme) }
    static func panel(_ scheme: ColorScheme) -> Color { scheme == .dark ? Color.white.opacity(0.055) : Color.white.opacity(0.80) }
    static func elevated(_ scheme: ColorScheme) -> Color {
        EditorialPalette.color(AppearanceStore.shared.theme.palette(scheme).raised)
    }
    static func cardBorder(_ scheme: ColorScheme) -> Color {
        EditorialPalette.color(AppearanceStore.shared.theme.palette(scheme).border).opacity(scheme == .dark ? 0.85 : 0.9)
    }
}
struct BrandMark: View {
    var compact = false
    var body: some View {
        HStack(spacing: 10) {
            ZStack {
                Circle().fill(MusicStyle.accent.gradient)
                Image(systemName: "waveform").font(.system(size: 18, weight: .bold))
                    .rotationEffect(.degrees(18)).foregroundStyle(MusicStyle.onAccent)
            }.frame(width: 32, height: 32)
            if !compact { Text("R-Music").font(.system(size: 21, weight: .bold)).tracking(-0.7) }
        }.accessibilityLabel("R-Music")
    }
}

struct CoreSidebarCard: View {
    let store: MusicStore
    let active: Bool
    var compact = false
    let action: () -> Void
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        Button(action: action) {
            HStack(spacing: compact ? 0 : 11) {
                ZStack {
                    RoundedRectangle(cornerRadius: 10)
                        .fill(
                            LinearGradient(
                                colors: [MusicStyle.accent.opacity(0.22), MusicStyle.accent.opacity(0.08)],
                                startPoint: .topLeading,
                                endPoint: .bottomTrailing
                            )
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 10)
                                .strokeBorder(MusicStyle.accent.opacity(0.30), lineWidth: 1)
                        )
                    Circle()
                        .strokeBorder(MusicStyle.accent.opacity(0.42), style: StrokeStyle(lineWidth: 1.3, dash: [3, 2]))
                        .frame(width: 20, height: 20)
                    Circle()
                        .strokeBorder(MusicStyle.accent, lineWidth: 1.5)
                        .frame(width: 12, height: 12)
                    Circle()
                        .fill(MusicStyle.accent)
                        .frame(width: 4.5, height: 4.5)
                }
                .frame(width: 34, height: 34)

                if !compact {
                    VStack(alignment: .leading, spacing: 3) {
                        Text(store.connected ? "Core" : "连接 Core")
                            .font(.system(size: 12.5, weight: .semibold))
                            .lineLimit(1)
                        HStack(spacing: 5) {
                            Circle()
                                .fill(store.connected && store.coreReachable ? Color(red: 0.31, green: 0.58, blue: 0.44) : MusicStyle.accent)
                                .frame(width: 6, height: 6)
                            Text(store.connected ? (store.profile.name.isEmpty ? store.connectionLabel : "\(store.profile.name) · \(store.connectionLabel)") : store.connectionLabel)
                                .font(.system(size: 11))
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                        }
                    }
                    Spacer(minLength: 0)
                }
            }
            .padding(.horizontal, compact ? 6 : 11)
            .padding(.vertical, compact ? 6 : 10)
            .background(
                RoundedRectangle(cornerRadius: 14)
                    .fill(MusicStyle.elevated(scheme).opacity(active ? 1 : (compact ? 0.35 : 0.72)))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 14)
                    .strokeBorder(active ? MusicStyle.accent.opacity(0.45) : (compact ? .clear : MusicStyle.cardBorder(scheme)), lineWidth: 1)
            )
            .contentShape(RoundedRectangle(cornerRadius: 14))
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Core 连接状态")
    }
}
struct WorkspacePrimaryButton: ButtonStyle {
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    func makeBody(configuration: Configuration) -> some View {
        configuration.label.font(.system(size: 13, weight: .semibold)).foregroundStyle(MusicStyle.onAccent)
            .padding(.horizontal, 18).padding(.vertical, 10)
            .background(MusicStyle.accent, in: Capsule())
            .shadow(color: MusicStyle.accent.opacity(isEnabled ? 0.24 : 0), radius: 10, y: 4)
            .opacity(isEnabled ? (configuration.isPressed ? 0.82 : 1) : 0.42)
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.98 : 1)
            .animation(reduceMotion ? nil : .spring(response: 0.25), value: configuration.isPressed)
    }
}
struct Eyebrow: View {
    let text: String
    var body: some View { Text(text).font(.system(size: 10, weight: .semibold)).tracking(2.5).foregroundStyle(.secondary) }
}
