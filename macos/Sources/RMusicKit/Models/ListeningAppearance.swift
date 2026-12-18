import SwiftUI

enum ListeningTheme {
    case silk, midnight, paper, aurora
}
enum ListeningLayout: String, CaseIterable, Identifiable {
    case coast, record, album, lyrics, custom
    var id: String { rawValue }
    var name: String { switch self { case .coast: "海风"; case .record: "唱片与歌词"; case .album: "封面与歌词"; case .lyrics: "专注歌词"; case .custom: "自定义模块" } }
}
