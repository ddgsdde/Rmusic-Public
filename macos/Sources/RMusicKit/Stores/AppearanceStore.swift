import SwiftUI
import Observation

enum MusicTheme: String, CaseIterable, Identifiable {
    case coast, press, grove, signal

    var id: String { rawValue }
    var name: String {
        switch self {
        case .coast: "海风来信"
        case .press: "黑胶暗室"
        case .grove: "暖纸画册"
        case .signal: "极夜银蓝"
        }
    }

    func palette(_ scheme: ColorScheme) -> EditorialPalette {
        switch self {
        case .coast: scheme == .dark ? .coastNight : .coast
        case .press: scheme == .dark ? .vinyl : .paper
        case .grove: scheme == .dark ? .groveDark : .paper
        case .signal: scheme == .dark ? .silver : .signalLight
        }
    }

    func canvas(_ scheme: ColorScheme) -> Color {
        EditorialPalette.color(palette(scheme).background)
    }

    func rail(_ scheme: ColorScheme) -> Color {
        let value: UInt32
        switch (self, scheme) {
        case (.coast, _): value = palette(scheme).surface
        case (.grove, .dark): value = 0x110f0d
        case (.signal, .dark): value = 0x090b11
        case (.signal, .light): value = 0xe4ebf6
        case (_, .light): value = 0xede8dd
        default: value = 0x0a0a0c
        }
        return EditorialPalette.color(value)
    }

    var accent: Color {
        EditorialPalette.adaptive(palette(.light).accent, palette(.dark).accent)
    }
}
@MainActor @Observable
final class AppearanceStore {
    static let shared = AppearanceStore()
    static let themes = MusicTheme.allCases
    var theme: MusicTheme { didSet { defaults.set(theme.rawValue, forKey: "appearance.theme") } }
    var mode: String { didSet { defaults.set(mode, forKey: "appearance.mode") } }
    @ObservationIgnored private let defaults: UserDefaults
    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        theme = Self.themes.first { $0.rawValue == defaults.string(forKey: "appearance.theme") } ?? Self.themes[0]
        mode = ["system", "light", "dark"].first { $0 == defaults.string(forKey: "appearance.mode") } ?? "system"
    }
    var scheme: ColorScheme? {
        return mode == "dark" ? .dark : mode == "light" ? .light : nil
    }
}

/// Apply the same appearance to the hosting window and the entire view tree.
struct MusicWindowAppearance: ViewModifier {
    @Environment(\.colorScheme) private var inheritedScheme

    func body(content: Content) -> some View {
        let preference = AppearanceStore.shared.scheme
        let scheme = preference ?? inheritedScheme
        content
            .tint(MusicStyle.accent)
            .background { MusicStyle.canvas(scheme).ignoresSafeArea() }
            .environment(\.colorScheme, scheme)
            .preferredColorScheme(preference)
    }
}
