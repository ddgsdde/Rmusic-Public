import SwiftUI

struct PlaybackModeControl: View {
    let store: MusicStore
    var shuffle = false
    @StoredState private var action = WorkflowAction()

    private var repeatMode: PlaybackRepeat { PlaybackRepeat(rawValue: store.zone?.repeat ?? "") ?? .off }
    private var active: Bool { shuffle ? store.zone?.shuffle == true : repeatMode != .off }
    private var label: String { shuffle ? "随机播放" : repeatMode.label }
    private var symbol: String { shuffle ? "shuffle" : repeatMode == .one ? "repeat.1" : "repeat" }

    var body: some View {
        Button(label, systemImage: symbol) {
            guard let zone = store.zone else { return }
            let fields: [String: JSONValue] = shuffle
                ? ["shuffle": .bool(!active)]
                : ["repeat": .string(repeatMode.next.rawValue)]
            action.run(store: store, preflight: { try await store.requireUngrouped(zone.id) }, operation: {
                guard store.zone?.id == zone.id else { throw CancellationError() }
                let result = try await store.api("/zones/\(zone.id.pathComponentEncoded)", method: "PATCH", body: .object(fields))
                try Task.checkCancellation()
                try await store.refreshZones()
                return result
            })
        }
        .labelStyle(.iconOnly).buttonStyle(MusicControlStyle())
        .foregroundStyle(active ? MusicStyle.accent : Color.secondary)
        .help(label)
        .accessibilityValue(shuffle ? (active ? "开启" : "关闭") : repeatMode.label)
        .disabled(!store.canPlay || store.zone == nil || action.busy)
        .onChange(of: action.error) { _, error in if let error { store.error = error } }
    }
}

enum PlaybackRepeat: String {
    case off, all, one

    var next: Self {
        switch self {
        case .off: .all
        case .all: .one
        case .one: .off
        }
    }

    var label: String {
        switch self {
        case .off: "循环：关闭"
        case .all: "循环：列表"
        case .one: "循环：单曲"
        }
    }
}
