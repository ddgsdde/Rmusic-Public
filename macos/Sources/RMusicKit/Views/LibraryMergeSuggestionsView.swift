import SwiftUI

struct LibraryMergeSuggestionsView: View {
    let store: MusicStore
    @StoredState private var resource = ResourceStore()
    @StoredState private var action = WorkflowAction()
    @StoredState private var expanded = false
    @StoredState private var status = "pending"
    @StoredState private var refresh = 0
    @StoredState private var page = 0
    @StoredState private var preview = JSONValue.null
    @StoredState private var history = JSONValue.null
    private let path = "/library/merge-suggestions"

    var body: some View {
        DisclosureGroup("跨源合并建议", isExpanded: $expanded) {
            HStack {
                Picker("状态", selection: $status) {
                    Text("待确认").tag("pending")
                    Text("已确认").tag("confirmed")
                    Text("已忽略").tag("ignored")
                }.frame(width: 210)
                Button("扫描候选") {
                    action.send(path + "/refresh", store: store) { _ in action.notice = "扫描已排队"; refresh += 1 }
                }
                Button("刷新列表") { refresh += 1 }
            }
            ResourceNotice(resource: resource)
            WorkflowNotice(action: action)
            ForEach(Array(resource.value["items"].array.enumerated()), id: \.offset) { _, item in
                let id = item["id"].text
                let endpoint = path + "/" + id.pathComponentEncoded
                VStack(alignment: .leading, spacing: 7) {
                    Text(item["left"]["name"].text + " · " + item["right"]["name"].text).font(.headline)
                    Text(store.sourceName(item["left"]["source"].text) + " / " + store.sourceName(item["right"]["source"].text)).font(.caption)
                    Text(evidence(item["evidence"])).font(.caption).foregroundStyle(.secondary)
                    HStack {
                        if status == "pending" {
                            Button("预览") { decide(item, "preview") }
                            if preview["suggestion"]["id"].text == id {
                                Text("关联 \(preview["preview"]["members"].array.count) 个实体").font(.caption)
                                Button("确认合并") { decide(item, "confirm") }
                            }
                            Button("忽略") { decide(item, "ignore") }
                        } else {
                            Button("撤销") { decide(item, "undo") }
                        }
                        Button("操作记录") {
                            action.send(endpoint, method: "GET", store: store) { value in
                                history = value
                                action.notice = nil
                            }
                        }
                    }.disabled(action.busy)
                    if history["suggestion"]["id"].text == id {
                        ForEach(Array(history["history"].array.enumerated()), id: \.offset) { _, entry in
                            Text(entry["action"].text + " · " + Date(timeIntervalSince1970: entry["created_at"].number).formatted()).font(.caption)
                        }
                    }
                }.padding(.vertical, 6)
                Divider()
            }
            HStack {
                Button("上一页") { page -= 1 }.disabled(page == 0)
                Button("下一页") { page += 1 }.disabled((page + 1) * 30 >= resource.value["total"].integer)
            }
        }.onChange(of: status) { page = 0; preview = .null; history = .null }
        .task(id: "\(store.sessionID):\(expanded):\(status):\(page):\(refresh)") {
            if expanded { await resource.load(apiQuery(path, ["status": status, "limit": "30", "offset": String(page * 30)]), store: store) }
        }.onDisappear { action.cancel() }
    }

    private func evidence(_ value: JSONValue) -> String {
        switch value["basis"].text {
        case "barcode": "相同发行条码 " + value["identifier"].text
        case "musicbrainz-release-group": "相同 MusicBrainz 发行组"
        case "single_performer_isrc": "\(value["matching_recordings"].integer) 首共同录音（ISRC）"
        default: "\(value["matching_recordings"].integer) 首录音的 ISRC、曲序和时长匹配"
        }
    }

    private func decide(_ row: JSONValue, _ decision: String) {
        action.send(path + "/" + row["id"].text.pathComponentEncoded,
                    body: .object(["action": .string(decision), "revision": row["revision"]]), store: store) { value in
            if decision == "preview" { preview = value; action.notice = nil }
            else { preview = .null; history = .null; refresh += 1 }
        }
    }
}
