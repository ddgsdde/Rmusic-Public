import SwiftUI

struct MetadataPriorityView: View {
    enum Scope { case music, artistProfile }
    private struct Field {
        let title: String
        let order: String
        var enabled: String? = nil
    }
    let store: MusicStore
    var scope: Scope = .music
    @StoredState private var resource = ResourceStore()
    @StoredState private var orders: [String: [String]] = [:]
    @StoredState private var enabled: [String: Bool] = [:]
    @StoredState private var action = WorkflowAction()
    @StoredState private var maintenance = WorkflowAction()

    private var fields: [Field] {
        scope == .music ? [.init(title: "平台资料优先级", order: "metadata_provider_priority")] : [
            .init(title: "歌手头像", order: "artist_image_priority", enabled: "artist_image_enabled"),
            .init(title: "歌手简介", order: "artist_description_priority", enabled: "artist_description_enabled"),
        ]
    }
    private var providers: [JSONValue] {
        resource.value[scope == .music ? "metadata_providers" : "artist_profile_providers"].array
    }
    var body: some View {
        FeatureCard {
            if scope == .artistProfile { Text("歌手资料").font(.headline) }
            ResourceNotice(resource: resource)
            if scope == .artistProfile {
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .top, spacing: 24) { ForEach(fields, id: \.order) { column($0).frame(minWidth: 220) } }
                    VStack(alignment: .leading, spacing: 14) { ForEach(fields, id: \.order) { column($0) } }
                }
            } else if let field = fields.first { column(field) }
            HStack(spacing: 12) {
                Button(scope == .music ? "保存优先级" : "保存歌手资料设置") {
                    var payload = orders.mapValues { JSONValue.array($0.map(JSONValue.string)) }
                    for (key, value) in enabled { payload[key] = .bool(value) }
                    action.send("/settings", method: "PATCH", body: .object(payload), store: store)
                }.disabled(action.busy || resource.loading || orders.isEmpty || !store.coreReachable)
                if scope == .artistProfile {
                    Button("补齐缺失资料") { maintain("backfill", message: "已安排补齐缺失资料") }
                    Button("更新过期歌手资料") { maintain("refresh-artists", message: "已安排更新过期的歌手头像和简介") }
                }
            }
            WorkflowNotice(action: action)
            WorkflowNotice(action: maintenance)
        }.task(id: store.sessionID) {
            if await resource.load("/settings", store: store) {
                for field in fields {
                    let value = resource.value[field.order]
                    orders[field.order] = (value == .null ? resource.value["artist_profile_priority"] : value).array.compactMap(\.string)
                    if let key = field.enabled { enabled[key] = resource.value[key] != .bool(false) }
                }
            }
        }.onDisappear { action.cancel(); maintenance.cancel() }
    }
    private func column(_ field: Field) -> some View {
        let order = orders[field.order] ?? []
        return VStack(alignment: .leading, spacing: 6) {
            Text(field.title).font(scope == .music ? .headline : .subheadline.weight(.semibold))
            if let key = field.enabled, enabled[key] != nil {
                Toggle("自动获取\(field.title)", isOn: Binding(get: { enabled[key] ?? true }, set: { enabled[key] = $0 }))
                    .toggleStyle(.switch).controlSize(.small).disabled(action.busy)
            }
            ForEach(Array(order.enumerated()), id: \.element) { index, id in
                HStack(spacing: 7) {
                    Text("\(index + 1)").font(.caption.monospacedDigit()).foregroundStyle(.secondary).frame(width: 18)
                    Text(providers.first { $0["id"].text == id }?["name"].string ?? id).lineLimit(1)
                    Spacer(minLength: 4)
                    Button { move(field, order, index, -1) } label: { Image(systemName: "arrow.up") }
                        .accessibilityLabel("提高\(field.title)的\(id)优先级").disabled(index == 0 || action.busy)
                    Button { move(field, order, index, 1) } label: { Image(systemName: "arrow.down") }
                        .accessibilityLabel("降低\(field.title)的\(id)优先级").disabled(index == order.count - 1 || action.busy)
                }.controlSize(.small)
            }
            if order.isEmpty && !resource.loading { Text("尚无已启用的资料平台").font(.caption).foregroundStyle(.secondary) }
        }
    }
    private func move(_ field: Field, _ order: [String], _ index: Int, _ delta: Int) {
        var next = order
        next.swapAt(index, index + delta)
        orders[field.order] = next
    }
    private func maintain(_ operation: String, message: String) {
        guard !maintenance.busy else { return }
        maintenance.send("/library/metadata/" + operation, body: .object([:]), store: store) { _ in maintenance.notice = message }
    }
}
