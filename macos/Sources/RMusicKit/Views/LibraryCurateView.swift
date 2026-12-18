import SwiftUI

private let reviewFields: [(String, String)] = [
  ("title", "歌名"), ("artist", "艺人"), ("album", "专辑"), ("album_artist", "专辑艺人"),
  ("disc_number", "碟号"), ("track_number", "曲号"), ("start_track_number", "连续曲号起点"),
]

struct LibraryCurateView: View {
  let store: MusicStore
  @StoredState private var opened = false
  @StoredState private var filter = "incomplete"
  @StoredState private var offset = 0
  @StoredState private var refresh = UUID()
  @StoredState private var resource = ResourceStore()
  @StoredState private var action = WorkflowAction()
  @StoredState private var selected: [String] = []
  @StoredState private var draft: [String: String] = [:]
  @StoredState private var preview: [JSONValue] = []
  @StoredState private var writing: JSONValue = .null

  var body: some View {
    FeatureCard {
      DisclosureGroup("曲目资料校对与标签写回", isExpanded: $opened) {
        VStack(alignment: .leading, spacing: 12) {
          ResourceNotice(resource: resource)
          WorkflowNotice(action: action)
          HStack {
            Picker("筛选", selection: $filter) {
              Text("资料不全").tag("incomplete")
              Text("缺封面").tag("missing_cover")
              Text("未匹配").tag("unmatched")
              Text("资料冲突").tag("conflict")
              Text("全部曲目").tag("all")
            }.fixedSize()
            Button(selected.count == tracks.count && !selected.isEmpty ? "取消全选" : "全选本页") {
              selected = selected.count == tracks.count ? [] : tracks.map { $0["id"].text }
              preview = []
            }.disabled(tracks.isEmpty)
          }.disabled(action.busy)
          ForEach(Array(tracks.enumerated()), id: \.offset) { _, track in
            let id = track["id"].text
            HStack {
              Toggle(isOn: Binding(get: { selected.contains(id) }, set: { checked in
                if checked { selected.append(id) } else { selected.removeAll { $0 == id } }
                preview = []
              })) {
                VStack(alignment: .leading, spacing: 3) {
                  Text(track["title"].text)
                  Text("\(track["artist"].text) · \(track["album"].text)")
                    .font(.caption).foregroundStyle(.secondary)
                }
              }
              Spacer()
              if ["flac", "mp3", "mp4", "m4a", "alac"].contains(track["format"].text.lowercased()) {
                Button("写回音频标签") { writing = track }
              }
            }.disabled(action.busy)
          }
          OffsetPageControls(offset: $offset, total: resource.value["total"].integer, limit: 50)
          if !selected.isEmpty {
            Text("留空会保留原值。连续曲号按勾选顺序填写。").font(.caption).foregroundStyle(.secondary)
            ForEach(Array(reviewFields.enumerated()), id: \.offset) { _, field in
              TextField(field.1, text: Binding(get: { draft[field.0] ?? "" }, set: {
                draft[field.0] = $0
                preview = []
              })).disabled(action.busy)
            }
            Button("预览校对") { submit(previewOnly: true) }
              .disabled(action.busy || !draft.values.contains { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty })
            if !preview.isEmpty {
              ForEach(Array(preview.enumerated()), id: \.offset) { _, change in
                Text("\(summary(change["before"])) → \(summary(change["after"]))").font(.caption)
              }
              Button("应用到 Core 曲库") { submit(previewOnly: false) }.disabled(action.busy)
            }
          }
        }.padding(.top, 10)
      }
    }
    .task(id: "\(store.sessionID):\(opened):\(filter):\(offset):\(refresh)") {
      if opened { await resource.load("/library/metadata/review?filter=\(filter)&offset=\(offset)", store: store) }
    }
    .onChange(of: filter) { _, _ in offset = 0; clearSelection() }
    .onChange(of: offset) { _, _ in clearSelection() }
    .onDisappear { action.cancel() }
    .confirmationDialog("写回《\(writing["title"].text)》的资料、封面和可用歌词？",
      isPresented: Binding(get: { writing["id"].string != nil }, set: { if !$0 { writing = .null } }),
      titleVisibility: .visible) {
        Button("写回音频文件") {
          let id = writing["id"].text.pathComponentEncoded
          action.send("/library/tracks/\(id)/tags/write", store: store) { _ in
            action.notice = "写回已加入后台任务，可在日志中查看。"
          }
          writing = .null
        }
    }
  }

  private var tracks: [JSONValue] { resource.value["items"].array }

  private func clearSelection() {
    selected = []
    preview = []
  }

  private func summary(_ row: JSONValue) -> String {
    "\(row["title"].text) · \(row["artist"].text) · \(row["album"].text) · \(row["album_artist"].text) · 碟 \(row["disc_number"].integer) / 曲 \(row["track_number"].integer)"
  }

  private func submit(previewOnly: Bool) {
    var body: [String: JSONValue] = ["ids": .array(selected.map(JSONValue.string)), "preview": .bool(previewOnly)]
    var fields: [String: JSONValue] = [:]
    for (key, raw) in draft {
      let value = raw.trimmingCharacters(in: .whitespacesAndNewlines)
      if value.isEmpty { continue }
      if key == "start_track_number" { body[key] = .number(Double(Int(value) ?? 0)) }
      else { fields[key] = key.hasSuffix("_number") ? .number(Double(Int(value) ?? 0)) : .string(value) }
    }
    body["fields"] = .object(fields)
    action.send("/library/metadata/review", body: .object(body), store: store) { result in
      if previewOnly {
        preview = result["items"].array
        action.notice = nil
      } else {
        action.notice = "已在 Core 保存 \(result["items"].array.count) 首曲目的资料。"
        clearSelection()
        draft = [:]
        offset = 0
        refresh = UUID()
      }
    }
  }
}

struct OrphanArtworkView: View {
  let store: MusicStore
  var onClean: () -> Void
  @StoredState private var action = WorkflowAction()
  @StoredState private var preview: JSONValue = .null
  @StoredState private var confirm = false

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      WorkflowNotice(action: action)
      Button("预览可清理图片") {
        action.run(store: store, operation: { try await store.api("/artwork-cache/orphans") }) {
          preview = $0
          action.notice = nil
        }
      }.disabled(action.busy)
      if preview != .null {
        let rows = preview["items"].array
        if rows.isEmpty { Text("没有可清理的孤立图片").font(.caption).foregroundStyle(.secondary) }
        else {
          Text("可清理 \(rows.count) 张已被替换的图片 · \(bytes(preview["bytes"].integer))")
          DisclosureGroup("查看文件与大小") {
            ForEach(Array(rows.enumerated()), id: \.offset) { _, item in
              Text("\(item["id"].text.prefix(12)) · \(bytes(item["bytes"].integer))").font(.caption)
            }
          }
          Button("确认清理", role: .destructive) { confirm = true }.disabled(action.busy)
        }
      }
    }.confirmationDialog("清理预览中的图片？", isPresented: $confirm, titleVisibility: .visible) {
      Button("清理图片", role: .destructive) {
        action.send("/artwork-cache/orphans",
          body: .object(["ids": .array(preview["items"].array.map { $0["id"] })]), store: store) { result in
          action.notice = "已清理 \(result["removed"].integer) 张，释放 \(bytes(result["bytes"].integer))。跳过 \(result["skipped"].integer) 张，失败 \(result["failed"].integer) 张。"
          preview = .null
          onClean()
        }
      }
    }.onDisappear { action.cancel() }
  }

  private func bytes(_ value: Int) -> String {
    ByteCountFormatter.string(fromByteCount: Int64(value), countStyle: .file)
  }
}
