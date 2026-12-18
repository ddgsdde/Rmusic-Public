import SwiftUI
import UniformTypeIdentifiers

struct SharedDspPresetsView: View {
    let store: MusicStore
    let zone: Zone
    let config: JSONValue
    let load: (JSONValue) -> Void
    @StoredState private var resource = ResourceStore()
    @StoredState private var action = WorkflowAction()
    @StoredState private var expanded = false
    @StoredState private var importing = false
    @StoredState private var name = ""
    @StoredState private var selected = ""
    @StoredState private var refresh = 0

    private let path = "/dsp/presets"
    private var preset: JSONValue? { resource.value["items"].array.first { $0["id"].text == selected } }

    var body: some View {
        DisclosureGroup("共享 DSP 预设", isExpanded: $expanded) {
            ResourceNotice(resource: resource)
            WorkflowNotice(action: action)
            HStack {
                Picker("预设", selection: $selected) {
                    Text("选取预设").tag("")
                    ForEach(resource.value["items"].array, id: \.presetID) {
                        Text($0["name"].text).tag($0["id"].text)
                    }
                }.frame(maxWidth: 230)
                if let preset {
                    Button("载入") { load(preset["config"]) }
                    Button("应用到音区") {
                        action.send(path + "/" + selected.pathComponentEncoded + "/apply",
                                    body: .object(["zone_id": .string(zone.id)]), store: store) { _ in load(preset["config"]) }
                    }
                }
            }
            HStack {
                TextField("预设名称", text: $name).frame(maxWidth: 190)
                Button("保存为新预设") { save(config, id: nil) }.disabled(!canSave)
                Button("更新所选") { save(config, id: selected) }.disabled(!canSave || preset == nil)
                Button("导入 JSON") { importing = true }
            }.disabled(action.busy)
        }.task(id: "\(store.sessionID):\(expanded):\(refresh)") {
            if expanded { await resource.load(path, store: store) }
        }.onChange(of: selected) { if let preset { name = preset["name"].text } }
        .fileImporter(isPresented: $importing, allowedContentTypes: [.json]) { result in
            action.run(store: store, operation: {
                let file = try result.get()
                let scope = file.startAccessingSecurityScopedResource()
                defer { if scope { file.stopAccessingSecurityScopedResource() } }
                let value = try JSONDecoder().decode(JSONValue.self, from: Data(contentsOf: file))
                let content = value["config"] == .null ? value : value["config"]
                let title = value["name"].string ?? file.deletingPathExtension().lastPathComponent
                return try await store.api(path, method: "POST", body: .object(["config": content, "name": .string(title)]))
            }) { value in selected = value["id"].text; refresh += 1 }
        }.onDisappear { action.cancel() }
    }

    private var canSave: Bool { !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && config != .null }
    private func save(_ config: JSONValue, id: String?) {
        action.send(id.map { path + "/" + $0.pathComponentEncoded } ?? path, method: id == nil ? "POST" : "PUT",
                    body: .object(["name": .string(name), "config": config]), store: store) { value in
            selected = value["id"].text; refresh += 1
        }
    }
}

private extension JSONValue {
    var presetID: String { self["id"].text }
}
