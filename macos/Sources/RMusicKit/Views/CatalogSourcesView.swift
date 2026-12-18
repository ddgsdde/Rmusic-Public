import SwiftUI

struct CatalogSourcesView: View {
    let store: MusicStore
    let kind: String
    let id: String
    let changed: () -> Void
    @StoredState private var resource = ResourceStore()
    @StoredState private var action = WorkflowAction()
    @StoredState private var onlineSearch = WorkflowAction()
    @StoredState private var online = [JSONValue]()
    @StoredState private var query = ""
    @StoredState private var refresh = UUID()
    @StoredState private var preview: JSONValue = .null
    @StoredState private var previewRevision: JSONValue = .null
    @StoredState private var link = true
    private var path: String { "/library/catalog/\(kind)/\(id.pathComponentEncoded)/links" }
    private var editable: Bool { store.user["role"].text == "admin" || store.user["scopes"].array.contains { $0.text == "library" } }
    private var candidates: [JSONValue] {
        let local = resource.value["candidates"].array
        let known = Set((local + resource.value["items"].array).map { $0["id"].text } + [id])
        return local + online.filter { !known.contains($0["id"].text) }.prefix(20)
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            ResourceNotice(resource: resource); WorkflowNotice(action: action)
            ForEach(Array(resource.value["items"].array.enumerated()), id: \.offset) { _, person in
                HStack { Text("\(person["name"].text) · \(person["source"].text)"); Spacer(); if editable && person["direct"].boolean { Button("预览解除") { prepare(person, linking: false) } } }
            }
            if editable {
                HStack {
                    TextField("手动匹配\(kind == "artist" ? "歌手" : "专辑")", text: $query)
                    Button("搜索在线音源", action: searchOnline)
                        .disabled(query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || onlineSearch.busy)
                }
                WorkflowNotice(action: onlineSearch)
                ForEach(Array(candidates.enumerated()), id: \.offset) { _, person in
                    HStack {
                        VStack(alignment: .leading) {
                            Text(person["name"].text)
                            Text([store.sourceName(person["source"].text), person["artist"].text]
                                .filter { !$0.isEmpty }.joined(separator: " · ")).font(.caption).foregroundStyle(.secondary)
                        }
                        Spacer()
                        Button("预览关联") { prepare(person, linking: true) }.disabled(resource.value["revision"] == .null)
                    }
                }
                if !preview.object.isEmpty {
                    FeatureCard {
                        Text("\(link ? "确认同一实体" : "解除关联") · \(preview["name"].text) · \(preview["source"].text)")
                        Text("请确认两个条目对应同一歌手或发行版本。曲目、播放列表和聆听历史会保留。").font(.caption).foregroundStyle(.secondary)
                        HStack { Button(link ? "确认关联" : "确认解除") { action.send(path, method: "PUT", body: payload(preview, previewOnly: false), store: store) { _ in preview = .null; refresh = UUID(); changed() } }; Button("取消") { preview = .null } }
                    }
                }
            }
        }.disabled(action.busy).task(id: "\(store.sessionID):\(id):\(query):\(refresh)") {
            do { try await Task.sleep(for: .milliseconds(250)) } catch { return }
            preview = .null
            await resource.load(apiQuery(path, ["q": query]), store: store)
        }.onChange(of: id) { action.cancel(); clearSearch(); preview = .null; query = "" }
            .onChange(of: query) { clearSearch(); preview = .null }
            .onDisappear { action.cancel(); onlineSearch.cancel() }
    }
    private func clearSearch() { onlineSearch.cancel(); onlineSearch.error = nil; onlineSearch.notice = nil; online = [] }
    private func searchOnline() {
        let term = String(query.trimmingCharacters(in: .whitespacesAndNewlines).prefix(200))
        let path = apiQuery("/search", ["q": term, "online_only": "true"])
        onlineSearch.run(store: store, operation: { try await store.api(path) }) { result in
            online = kind == "artist" ? result["artists"].array : result["albums"].array.map { album in
                .object(album.object.merging(["name": album["title"]]) { _, title in title })
            }
            onlineSearch.notice = online.isEmpty ? "没有在线候选" : result["notice"].string
        }
    }
    private func payload(_ person: JSONValue, previewOnly: Bool) -> JSONValue { .object(["other_id": person["id"], "linked": .bool(link), "expected_revision": previewOnly ? resource.value["revision"] : previewRevision, "preview_only": .bool(previewOnly)]) }
    private func prepare(_ person: JSONValue, linking: Bool) { link = linking; let revision = resource.value["revision"]; action.send(path, method: "PUT", body: payload(person, previewOnly: true), store: store) { _ in preview = person; previewRevision = revision; action.notice = "预览完成，尚未保存" } }
}
