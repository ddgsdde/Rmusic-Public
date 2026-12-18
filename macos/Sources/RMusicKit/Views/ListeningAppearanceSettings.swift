import SwiftUI

struct ListeningAppearanceSettings: View {
    @AppStorage("nativePlayerView") private var layout = "coast"
    @AppStorage("listeningTheme") private var theme = "silk"
    var body: some View {
        Divider().padding(.vertical, 6)
        Text("沉浸播放").font(.headline)
        ThemePicker("布局", selection: $layout) { ForEach(ListeningLayout.allCases) { Text($0.name).tag($0.rawValue) } }
    }
}
