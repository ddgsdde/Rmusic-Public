import Foundation

struct NativeHomeLayout: Codable, Equatable {
    static let labels: [(String, String)] = [
        ("albums","最新入库专辑"), ("recent_tracks","最近播放"), ("summary","聆听摘要"),
        ("artists","常听艺术家"), ("recent_albums","最近听过的专辑"), ("daily","每日歌单"),
        ("tracks","常听曲目"), ("rediscover_albums","久未重听"), ("featured","在线媒体精选")
    ]

    var order = Self.labels.map(\.0)
    var hidden = ["featured", "rediscover_albums", "tracks"]
    var columns = [String: Int]()
    var layouts = [String: String]()

    init() {}
    init(_ value: JSONValue) {
        let keys = Self.labels.map(\.0)
        let incoming = value["order"].array.map(\.text).filter(keys.contains)
        order = (incoming + keys).reduce(into: []) { if !$0.contains($1) { $0.append($1) } }
        if value["hidden"] != .null { hidden = value["hidden"].array.map(\.text).filter(keys.contains) }
        columns = value["columns"].object.mapValues(\.integer).filter { keys.contains($0.key) && (2...6).contains($0.value) }
        layouts = value["layouts"].object.mapValues(\.text).filter { keys.contains($0.key) && ["list","grid"].contains($0.value) }
    }

    mutating func setVisible(_ id: String, _ visible: Bool) {
        hidden.removeAll { $0 == id }
        if !visible { hidden.append(id) }
    }

    mutating func move(_ id: String, by offset: Int) {
        guard let current = order.firstIndex(of: id), order.indices.contains(current + offset) else { return }
        order.swapAt(current, current + offset)
    }
}
