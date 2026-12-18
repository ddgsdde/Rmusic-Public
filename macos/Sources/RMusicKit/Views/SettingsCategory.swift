import SwiftUI

struct SettingsCategory: Identifiable {
    let id: String
    let title: String
    let symbol: String
}

extension SettingsCategory {
    static let client: [Self] = [
        .init(id: "appearance", title: "外观", symbol: "paintpalette"),
        .init(id: "streaming", title: "网络播放", symbol: "network"),
        .init(id: "metadata", title: "资料与封面", symbol: "photo.on.rectangle"),
        .init(id: "storage", title: "下载与缓存", symbol: "arrow.down.circle"),
        .init(id: "outputs", title: "声音设备", symbol: "hifispeaker")
    ]
    static let core: [Self] = [
        .init(id: "platforms", title: "音源与插件", symbol: "puzzlepiece.extension"),
        .init(id: "library", title: "曲库与资料", symbol: "music.note.house"),
        .init(id: "resources", title: "音频存储", symbol: "internaldrive"),
        .init(id: "account", title: "连接与访问", symbol: "person.crop.circle"),
        .init(id: "backups", title: "系统与恢复", symbol: "externaldrive"),
    ]
}
