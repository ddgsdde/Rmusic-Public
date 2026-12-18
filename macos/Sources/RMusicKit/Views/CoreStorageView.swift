import SwiftUI

/// Core paths and packaged files stay distinct from this client's cache and downloads.
struct CoreStorageView: View {
  let store: MusicStore
  @StoredState private var resource = ResourceStore()
  @StoredState private var action = WorkflowAction()
  @StoredState private var export = FileExportAction()
  @StoredState private var cacheDirectory = ""
  @StoredState private var portableDirectory = ""
  @StoredState private var memoryMiB = ""
  @StoredState private var archiveGiB = ""
  @StoredState private var offset = 0
  @StoredState private var scope = "temporary"
  @StoredState private var refresh = UUID()
  @StoredState private var drafted = false
  @StoredState private var deleteEntry: JSONValue = .null
  private static let protections = [
    "pinned": "固定置顶", "manual": "手动下载", "favorite": "我喜欢", "playlist": "歌单保留",
    "playing": "正在播放", "queued": "队列中", "active": "读取中",
  ]
  private var directoryChanges: [String: JSONValue] {
    var fields: [String: JSONValue] = [:]
    for (key, value) in [("directory", cacheDirectory), ("portable_directory", portableDirectory)] {
      let path = value.trimmingCharacters(in: .whitespacesAndNewlines)
      if !path.isEmpty && path != resource.value[key].text { fields[key] = .string(path) }
    }
    for (key, tier, draft, factor) in [
      ("memory_limit_bytes", "memory", memoryMiB, 1_048_576.0),
      ("archive_limit_bytes", "archive", archiveGiB, 1_073_741_824.0),
    ] {
      if let value = Double(draft), value.isFinite, value >= 0,
         value * factor != resource.value["tiers"][tier]["limit_bytes"].number {
        fields[key] = .number((value * factor).rounded())
      }
    }
    return fields
  }
  var body: some View {
    FeatureCard {
      FeatureHeader(title: "Core 音频存储", loading: resource.loading) {
        drafted = false
        refresh = UUID()
      }
      ResourceNotice(resource: resource)
      WorkflowNotice(action: action)
      if let error = export.error { Text(error).font(.caption).foregroundStyle(.orange) }
      if resource.value != .null {
        Fact(name: "SSD 活动缓存", value: "\(storageBytes(resource.value["used_bytes"])) / \(storageBytes(resource.value["limit_bytes"]))")
        Fact(name: "整理资料与副本", value: storageBytes(resource.value["portable_bytes"]))
        if resource.value["retired_bytes"].number > 0 {
          Fact(name: "待释放文件", value: storageBytes(resource.value["retired_bytes"]))
        }
        if resource.value["capacity_blocked"].boolean {
          Label("已达缓存容量上限", systemImage: "exclamationmark.circle").font(.caption).foregroundStyle(.orange)
        }
      }
      Text("SSD 活动缓存目录").font(.caption).foregroundStyle(.secondary)
      CoreDirectoryField(store: store, path: $cacheDirectory)
      Text("HDD 长期入库目录").font(.caption).foregroundStyle(.secondary)
      CoreDirectoryField(store: store, path: $portableDirectory)
      if resource.value["tiers"] != .null {
        let tiers = resource.value["tiers"]
        Fact(name: "完整音频内存占用", value: storageBytes(tiers["memory"]["used_bytes"]))
        TextField("完整音频内存上限（MiB）", text: $memoryMiB)
        Fact(name: "长期入库占用", value: storageBytes(tiers["archive"]["used_bytes"]))
        TextField("长期入库上限（GiB）", text: $archiveGiB)
        if !tiers["memory"]["available"].boolean {
          Text("当前 Core 的完整下载使用 SSD。").font(.caption).foregroundStyle(.secondary)
        }
      }
      Button("保存缓存目录与容量") {
        action.send("/cache", method: "PATCH", body: .object(directoryChanges), store: store) { _ in
          drafted = false
          refresh = UUID()
        }
      }.disabled(action.busy || resource.loading || resource.value == .null || directoryChanges.isEmpty || !store.coreReachable)
      HStack {
        Button("回收中断任务残留") {
          action.send("/maintenance/cache", body: .object(["action": .string("reclaim")]), store: store) { _ in refresh = UUID() }
        }
        Button("检查入库文件") {
          action.send("/maintenance/cache", body: .object(["action": .string("check")]), store: store) { data in
            action.notice = "检查 \(data["checked"].integer) 项，异常 \(data["missing"].integer) 项，目录不可用 \(data["unavailable"].integer) 项"
            refresh = UUID()
          }
        }
      }.disabled(action.busy || !store.coreReachable)
      Divider()
      Picker("音频文件范围", selection: $scope) {
        Text("RAM／SSD 临时缓存").tag("temporary")
        Text("HDD 长期入库").tag("archive")
      }.pickerStyle(.segmented).onChange(of: scope) { offset = 0 }
      CachePruneView(store: store, scope: scope) { offset = 0; refresh = UUID() }.id(scope)
      Divider()
      ForEach(Array(resource.value["entries"].array.enumerated()), id: \.offset) { _, item in
        VStack(alignment: .leading, spacing: 8) {
          HStack {
            Text(item["title"].string ?? item["track_id"].text).fontWeight(.medium)
            Spacer()
            Text("完整缓存 · \(storageBytes(item["size"]))").font(.caption).foregroundStyle(.secondary)
          }
          CatalogTextLink(track: catalogSummary(item), store: store).font(.caption).foregroundStyle(.secondary)
          let reasons = item["protected_reasons"].array.compactMap { $0.string }.map { Self.protections[$0] ?? $0 }
          if !reasons.isEmpty {
            Text("自动淘汰豁免 · \(reasons.joined(separator: " / "))").font(.caption).foregroundStyle(.secondary)
          }
          if let error = item["exports"]["error"].string {
            Text(error).font(.caption).foregroundStyle(.orange)
          }
          HStack {
            let path = "/cache/\(item["id"].text.pathComponentEncoded)"
            let pinned = item["pinned"].boolean
            Button(pinned ? "取消置顶" : "固定置顶") {
              action.send(path + "/pin", method: "PUT", body: .object(["pinned": .bool(!pinned)]), store: store) { _ in refresh = UUID() }
            }
            if !["pending", "writing", "ready"].contains(item["exports"]["status"].text) {
              Button("完善缓存资料") {
                action.send("/cache/\(item["id"].text.pathComponentEncoded)/export", store: store) {
                  _ in refresh = UUID()
                }
              }.disabled(action.busy)
            }
            if ["ready", "complete", "completed"].contains(item["exports"]["status"].text) {
              Button("导出完整歌曲") {
                export.save(
                  "/cache/\(item["id"].text.pathComponentEncoded)/file",
                  name: (item["exports"]["path"].string as NSString?)?.lastPathComponent
                    ?? "\(item["title"].text).\(item["format"].text)", store: store)
              }.disabled(export.busy)
              Menu("导出附加资料") {
                Button("元数据 JSON") {
                  export.save(
                    "/cache/\(item["id"].text.pathComponentEncoded)/file?asset=metadata",
                    name: "metadata.json", store: store)
                }
                Button("歌词 LRC") {
                  export.save(
                    "/cache/\(item["id"].text.pathComponentEncoded)/file?asset=lyrics",
                    name: "\(item["title"].text).lrc", store: store)
                }
              }.disabled(export.busy)
            }
            Button("删除缓存", role: .destructive) { deleteEntry = item }.disabled(pinned)
          }.disabled(action.busy || !store.coreReachable)
          Divider().opacity(0.3)
        }
      }
      OffsetPageControls(offset: $offset, total: resource.value["total"].integer, limit: 50)
    }.task(id: "\(store.sessionID):\(offset):\(scope):\(refresh)") {
      if await resource.load("/cache?limit=50&offset=\(offset)&scope=\(scope)", store: store),
        !drafted
      {
        cacheDirectory = resource.value["directory"].text
        portableDirectory = resource.value["portable_directory"].text
        if resource.value["tiers"] != .null {
          memoryMiB = String(resource.value["tiers"]["memory"]["limit_bytes"].number / 1_048_576)
          let limit = resource.value["tiers"]["archive"]["limit_bytes"]
          archiveGiB = limit == .null ? "" : String(limit.number / 1_073_741_824)
        }
        drafted = true
      }
    }.onDisappear {
      action.cancel()
      export.cancel()
    }
    .confirmationDialog("删除这首歌的 Core 缓存？", isPresented: Binding(
      get: { deleteEntry["id"].string != nil }, set: { if !$0 { deleteEntry = .null } }
    ), presenting: deleteEntry["id"].string) { id in
      Button("删除缓存", role: .destructive) {
        action.send("/cache/\(id.pathComponentEncoded)", method: "DELETE", store: store) { _ in
          offset = 0
          refresh = UUID()
        }
      }
    }
  }
}

private struct CachePruneView: View {
  let store: MusicStore
  let scope: String
  let didPrune: () -> Void
  @StoredState private var days = 90
  @StoredState private var preview: JSONValue = .null
  @StoredState private var action = WorkflowAction()
  @StoredState private var confirming = false

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      Text(scope == "archive" ? "清理长期未听的入库歌曲" : "清理长期未听的临时缓存").font(.headline)
      Text("置顶、手动下载、我喜欢、歌单和队列中的歌曲自动豁免。").font(.caption).foregroundStyle(.secondary)
      HStack {
        ThemePicker("未听时长", selection: $days) {
          ForEach([30, 90, 180, 365, 730], id: \.self) { Text("超过 \($0) 天").tag($0) }
        }.frame(maxWidth: 300)
        Button("预览清理范围") { submit(dryRun: true) }
        Button("清理缓存", role: .destructive) { confirming = true }
          .disabled(preview["eligible_count"].integer == 0)
      }.disabled(action.busy || !store.coreReachable)
      if preview["dry_run"].boolean {
        Text("可清理 \(preview["eligible_count"].integer) 首 · \(storageBytes(preview["reclaimable_bytes"])) · 豁免 \(preview["protected_count"].integer) 首")
          .font(.caption).foregroundStyle(.secondary)
      }
      WorkflowNotice(action: action)
    }.onChange(of: days) { preview = .null }
      .onDisappear { action.cancel() }
      .confirmationDialog("清理符合条件的完整缓存？", isPresented: $confirming, titleVisibility: .visible) {
        Button("确认清理", role: .destructive) { submit(dryRun: false) }
      }
  }

  private func submit(dryRun: Bool) {
    action.send("/cache/prune", body: .object(["older_than_days": .number(Double(days)), "dry_run": .bool(dryRun), "scope": .string(scope)]), store: store) { result in
      if dryRun {
        preview = result
        action.notice = nil
      } else {
        preview = .null
        action.notice = "已清理 \(result["deleted_count"].integer) 首，释放 \(storageBytes(result["freed_bytes"]))"
        didPrune()
      }
    }
  }
}

private func storageBytes(_ value: JSONValue) -> String {
  guard value.number > 0 else { return "0 B" }
  return ByteCountFormatter.string(fromByteCount: Int64(value.integer), countStyle: .binary)
}
