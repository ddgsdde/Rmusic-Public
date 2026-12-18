import AppKit
import ImageIO
import SwiftUI
import UniformTypeIdentifiers

struct MusicPlatformsView: View {
  let store: MusicStore
  @StoredState private var resource = ResourceStore()
  @StoredState private var refreshID = UUID()
  @StoredState private var importing = false
  @StoredState private var installation = WorkflowAction()
  private var installing: Bool { installation.busy }
  var body: some View {
    VStack(alignment: .leading, spacing: 20) {
      HStack {
        FeatureHeader(title: "音乐平台", loading: resource.loading) { refreshID = UUID() }
        Button("导入插件", systemImage: "shippingbox") { importing = true }.disabled(installing)
      }
      ResourceNotice(resource: resource)
      WorkflowNotice(action: installation)
      ForEach(Array(resource.value["items"].array.enumerated()), id: \.offset) { _, plugin in
        PlatformCard(store: store, plugin: plugin, changed: { refreshID = UUID() })
          .id(plugin["id"].text)
      }
    }.task(id: "\(store.sessionID):\(refreshID)") { await refresh() }
      .fileImporter(isPresented: $importing, allowedContentTypes: [.zip]) { result in
        guard case .success(let url) = result else { return }
        installation.run(
          store: store,
          operation: {
            let access = url.startAccessingSecurityScopedResource()
            defer { if access { url.stopAccessingSecurityScopedResource() } }
            return try await store.runtimeCall(
              "install_plugin", .object(["path": .string(url.path)]))
          }
        ) { _ in refreshID = UUID() }

      }.onDisappear { installation.cancel() }
  }
  private func refresh() async { await resource.load("/plugins", store: store) }
}

struct CoreLyricSourceView: View {
  let store: MusicStore
  let descriptors: [JSONValue]
  let pluginsLoaded: Bool
  @StoredState private var settings = ResourceStore()
  @StoredState private var action = WorkflowAction()
  @StoredState private var selected = ""
  @StoredState private var translation = ""
  @StoredState private var refresh = UUID()

  var body: some View {
    FeatureCard {
      FeatureHeader(title: "歌词", loading: settings.loading) { refresh = UUID() }
      ResourceNotice(resource: settings)
      WorkflowNotice(action: action)
      if settings.value.object.keys.contains(CoreLyricSource.settingKey) {
        let options = CoreLyricSource.options(descriptors)
        ThemePicker("默认歌词源", selection: Binding(get: { selected }, set: { save($0) })) {
          Text("跟随歌曲音源").tag("")
          ForEach(options) { source in Text(source.name).tag(source.id) }
          if !selected.isEmpty && !options.contains(where: { $0.id == selected }) {
            Text("\(selected)（暂不可用）").tag(selected)
          }
        }.disabled(!pluginsLoaded || settings.loading || action.busy || !store.coreReachable)
        if settings.value.object.keys.contains("translation_lyric_source") {
          ThemePicker("补充译文来源", selection: Binding(get: { translation }, set: { id in
            action.send("/settings", method: "PATCH", body: .object(["translation_lyric_source": id.isEmpty ? .null : .string(id)]), store: store) { _ in
              translation = id
              store.refreshLyricTranslations()
            }
          })) {
            Text("使用原歌词自带译文").tag("")
            ForEach(options) { source in Text(source.name).tag(source.id) }
            if !translation.isEmpty && !options.contains(where: { $0.id == translation }) {
              Text("\(translation)（暂不可用）").tag(translation)
            }
          }.disabled(!pluginsLoaded || settings.loading || action.busy || !store.coreReachable)
        }
        Text("适用于连接此 Core 的设备。公开歌词源无需登录，找不到匹配的歌词时使用歌曲原本的来源。")
          .font(.caption).foregroundStyle(.secondary)
      } else if settings.value != .null {
        Text("此 Core 版本未提供默认歌词源。").font(.caption).foregroundStyle(.secondary)
      }
    }.task(id: "\(store.sessionID):\(store.lyricSettingsRevision):\(refresh)") {
      if await settings.load("/settings", store: store) {
        selected = settings.value[CoreLyricSource.settingKey].text
        translation = settings.value["translation_lyric_source"].text
      }
    }.onDisappear { action.cancel() }
  }

  private func save(_ id: String) {
    guard selected != id else { return }
    let body = CoreLyricSource.payload(id)
    action.send("/settings", method: "PATCH", body: body, store: store) { _ in
      selected = id
      store.applyLyricDefault(body[CoreLyricSource.settingKey])
    }
  }
}

private struct PlatformCard: View {
  let store: MusicStore
  let plugin: JSONValue
  let changed: () -> Void
  @StoredState private var health = ResourceStore()
  @StoredState private var quality = ResourceStore()
  @StoredState private var action = WorkflowAction()
  private var working: Bool { action.busy }
  @StoredState private var login: JSONValue = .null
  @StoredState private var form = JSONValue.null
  @StoredState private var values: [String: String] = [:]
  @StoredState private var rollback = false
  @StoredState private var healthRefresh = UUID()
  private var id: String { plugin["id"].text }
  var body: some View {
    FeatureCard {
      HStack {
        Image(systemName: "music.note.house").font(.title).foregroundStyle(MusicStyle.accent)
        VStack(alignment: .leading, spacing: 5) {
          Text(plugin["name"].text).font(.headline)
          Text("v\(plugin["version"].text) · \(plugin["enabled"].boolean ? "已启用" : "已停用")").font(
            .caption
          ).foregroundStyle(.secondary)
        }
        Spacer()
        Toggle(
          "启用",
          isOn: Binding(
            get: { plugin["enabled"].boolean },
            set: { enabled in
              act(
                "/plugins/\(id.pathComponentEncoded)", method: "PATCH",
                body: .object(["enabled": .bool(enabled)]))
            })
        ).labelsHidden().toggleStyle(.switch).controlSize(.small)
      }
      if plugin["enabled"].boolean {
        HStack {
          Label(
            health.loading ? "正在检查登录状态…" : health.error != nil ? "登录状态检查失败" : health.value["login_pending"].boolean ? "等待扫码确认" : health.value["auth_status"].text == "expired" ? "登录已过期" : health.value["authenticated"].boolean ? "已登录" : "未登录",
            systemImage: health.value["authenticated"].boolean
              ? "person.crop.circle.badge.checkmark" : "person.crop.circle")
          Spacer()
          Button("检查连接") { healthRefresh = UUID() }
          if plugin["capabilities"].array.map(\.text).contains("logout") && health.value["authenticated"].boolean {
            Button("退出音源账号") { act("/providers/\(id.pathComponentEncoded)/logout") }
          }
        }.font(.caption)
        ResourceNotice(resource: health)
        ResourceNotice(resource: quality)
        if !quality.value["quality_options"].array.isEmpty {
          ThemePicker(
            "在线音质",
            selection: Binding(
              get: { quality.value["quality"].text },
              set: { value in
                act(
                  "/providers/\(id.pathComponentEncoded)/quality", method: "PATCH",
                  body: .object(["quality": .string(value)]))
              })
          ) {
            ForEach(Array(quality.value["quality_options"].array.enumerated()), id: \.offset) {
              _, option in Text(option["label"].string ?? option["id"].text).tag(option["id"].text)
            }
          }
        }
        HStack {
          if plugin["authentication"].array.isEmpty {
            ForEach(plugin["login_types"].array.map(\.text), id: \.self) { type in
              Button(plugin["login_labels"][type].string ?? type) { startLogin(type) }
            }
          } else {
            ForEach(Array(plugin["authentication"].array.enumerated()), id: \.offset) { _, option in
              Button(option["label"].string ?? option["id"].text) {
                values = [:]
                if option["fields"].array.isEmpty { startLogin(option["id"].text) }
                else { form = option }
              }
            }
          }
          if plugin["capabilities"].array.map(\.text).contains("sync") {
            Button("同步资料") { act("/providers/\(id.pathComponentEncoded)/sync") }
          } else if plugin["capabilities"].array.map(\.text).contains("playlists") {
            Button("刷新云端歌单") { act("/playlist-directory/refresh") }
          }
        }
      .popover(
        isPresented: Binding(
          get: { login != .null }, set: { if !$0 { login = .null } })
      ) {
        PlatformLoginView(
          store: store, provider: id, initial: login,
          close: {
            login = .null
            healthRefresh = UUID()
          })
      }
      .popover(isPresented: Binding(get: { form != .null }, set: { if !$0 { form = .null; values = [:] } })) {
        VStack(alignment: .leading, spacing: 14) {
          Text(form["label"].text).font(.headline)
          ForEach(Array(form["fields"].array.enumerated()), id: \.offset) { _, field in
            let id = field["id"].text
            let title = field["label"].string ?? id
            let value = Binding(get: { values[id] ?? "" }, set: { values[id] = $0 })
            if field["kind"].text == "secret" { SecureField(title, text: value) }
            else { TextField(title, text: value) }
          }
          HStack {
            Button("取消") { form = .null; values = [:] }
            Spacer()
            Button("连接") {
              let selected = form["id"].text
              let submitted = values
              form = .null; values = [:]
              startLogin(selected, credentials: submitted)
            }.disabled(form["fields"].array.contains { field in
              field["required"] != .bool(false) && (values[field["id"].text] ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            })
          }
        }.padding(24).frame(width: 370, alignment: .topLeading)
      }
      }
      if !plugin["playback_policies"].array.isEmpty {
        ProviderPlaybackSettingsView(store: store, provider: id)
      }
      if plugin["original_download_concurrency"]["max"].integer > 0 {
        ProviderDownloadConcurrencyView(store: store, provider: id)
      }
      DisclosureGroup("插件详情") {
        VStack(alignment: .leading, spacing: 10) {
          Text(plugin["capabilities"].array.map(\.text).joined(separator: " · ")).font(.caption)
            .foregroundStyle(.secondary)
          if !plugin["error"].text.isEmpty {
            Text(plugin["error"].text).font(.caption).foregroundStyle(.orange)
          }
          Button("回退上一版本") { rollback = true }
        }.padding(.top, 8)
      }
      WorkflowNotice(action: action)
    }.disabled(working)
      .task(id: "\(store.sessionID):\(id):\(plugin["enabled"].boolean):\(healthRefresh)") {
        if plugin["enabled"].boolean { await refreshState() }
      }
      .onChange(of: store.sessionID) {
        action.cancel()
        login = .null; form = .null; values = [:]
      }
      .onDisappear {
        action.cancel()
        login = .null; form = .null; values = [:]
      }
      .confirmationDialog(
        "回退 \(plugin["name"].text) 至上一版本？", isPresented: $rollback, titleVisibility: .visible
      ) { Button("确认回退") { act("/plugins/\(id.pathComponentEncoded)/rollback") } }
  }
  private func refreshState() async {
    async let state = health.load("/plugins/\(id.pathComponentEncoded)/health", store: store)
    if !plugin["quality_options"].array.isEmpty { await quality.load("/providers/\(id.pathComponentEncoded)/quality", store: store) }
    _ = await state
  }
  private func act(_ path: String, method: String = "POST", body: JSONValue = .object([:])) {
    action.send(path, method: method, body: body, store: store) { _ in
      changed()
      healthRefresh = UUID()
    }
  }
  private func startLogin(_ type: String?, credentials: [String: String] = [:]) {
    var body = type.map { ["type": JSONValue.string($0)] } ?? [:]
    if !credentials.isEmpty { body["credentials"] = .object(credentials.mapValues(JSONValue.string)) }
    action.send("/providers/\(id.pathComponentEncoded)/login", body: .object(body), store: store) { value in
      if ["done", "success", "authenticated", "logged_in"].contains(value["status"].text) {
        action.notice = "已连接"
        healthRefresh = UUID()
        Task { await store.refreshProviders() }
      } else {
        login = value
        action.notice = nil
      }
    }
  }
}

private struct ProviderPlaybackSettingsView: View {
  let store: MusicStore
  let provider: String
  @StoredState private var resource = ResourceStore()
  @StoredState private var action = WorkflowAction()
  @StoredState private var refresh = UUID()
  private var path: String { "/providers/\(provider.pathComponentEncoded)/playback-policy" }
  private let retentionOptions = [
    ("manual", "仅手动入库", "stream_manual"),
    ("after_listening", "实际听满 30% 后入库", "stream_after_listening"),
    ("always", "完整获取后自动入库", "stream_all"),
  ]

  private func save(_ start: String, retention: String) {
    action.send(path, method: "PATCH", body: .object(["start":.string(start),"retention":.string(retention)]), store: store) { updated in
      var value = resource.value.object
      for (key, field) in updated.object { value[key] = field }
      resource.value = .object(value)
    }
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      let settings = ProviderPlaybackSettings(resource.value)
      if let start = resource.value["start"].string, let retention = resource.value["retention"].string {
        let stream = retentionOptions.filter { settings.options.contains($0.2) }
        let enabled = start == "download_first" ? retentionOptions : stream
        ThemePicker("起播方式", selection: Binding(get: {start},set: { next in
          let nextRetention = next == "stream" && !stream.contains { $0.0 == retention } ? stream.first?.0 ?? retention : retention
          save(next, retention: nextRetention)
        })) {
          if !stream.isEmpty || start == "stream" { Text("边下载边播").tag("stream") }
          if settings.options.contains("download_first") || start == "download_first" { Text("完整下载后播放").tag("download_first") }
        }.disabled(action.busy || !store.coreReachable)
        ThemePicker("长期保留", selection: Binding(get: {retention},set: { save(start,retention:$0) })) {
          ForEach(Array(enabled.indices), id: \.self) { index in
            Text(enabled[index].1).tag(enabled[index].0)
          }
        }.disabled(action.busy || !store.coreReachable)
        Text("配置长期入库目录和配额后生效。").font(.caption).foregroundStyle(.secondary)
      } else if !settings.policy.isEmpty, !settings.options.isEmpty {
        ThemePicker("播放与缓存策略", selection: Binding(get: { settings.policy }, set: { value in
          if let body = settings.payload(value) {
            action.send(path, method: "PATCH", body: body, store: store) { result in
              var current = resource.value.object
              current["policy"] = .string(result["policy"].string ?? value)
              resource.value = .object(current)
            }
          }
        })) {
          if !settings.options.contains(settings.policy) {
            Text(ProviderPlaybackSettings.label(settings.policy)).tag(settings.policy)
          }
          ForEach(settings.options, id: \.self) { option in
            Text(ProviderPlaybackSettings.label(option)).tag(option)
          }
        }.disabled(resource.loading || action.busy || !store.coreReachable)
        Text("下一次取流生效。已有完整缓存时优先从 Core 读取。")
          .font(.caption).foregroundStyle(.secondary)
      }
      WorkflowNotice(action: action)
      if resource.error != nil {
        ResourceNotice(resource: resource)
        Button("重读播放策略") { refresh = UUID() }.disabled(resource.loading)
      }
    }.task(id: "\(store.sessionID):\(provider):\(refresh)") {
      await resource.load(path, store: store)
    }.onDisappear { action.cancel() }
  }
}

private struct ProviderDownloadConcurrencyView: View {
  let store: MusicStore
  let provider: String
  @StoredState private var resource = ResourceStore()
  @StoredState private var action = WorkflowAction()
  private var path: String { "/providers/\(provider.pathComponentEncoded)/download-concurrency" }

  var body: some View {
    let maximum = resource.value["max"].integer
    let current = resource.value["concurrency"].integer
    VStack(alignment: .leading, spacing: 8) {
      if maximum > 0, (1...maximum).contains(current) {
        ThemePicker("完整下载并发", selection: Binding(get: { current }, set: { limit in
          action.send(path, method: "PATCH", body: .object(["concurrency": .number(Double(limit))]), store: store) {
            resource.value = $0
          }
        })) {
          ForEach(1...maximum, id: \.self) { limit in
            Text(limit == 1 ? "1 首（串行）" : "最多 \(limit) 首").tag(limit)
          }
        }.disabled(action.busy || !store.coreReachable)
        Text("当前曲优先。空闲时预下载下一首，音源繁忙时退回串行。").font(.caption).foregroundStyle(.secondary)
      }
      ResourceNotice(resource: resource)
      WorkflowNotice(action: action)
    }.task(id: "\(store.sessionID):\(provider)") { await resource.load(path, store: store) }
      .onDisappear { action.cancel() }
  }
}

private struct PlatformLoginView: View {
  let store: MusicStore
  let provider: String
  let initial: JSONValue
  let close: () -> Void
  @StoredState private var value: JSONValue = .null
  @StoredState private var image: NSImage?
  @StoredState private var error: String?
  @StoredState private var code = ""
  @StoredState private var submitting = false
  private var needsCode: Bool { value["status"].text == "verification_required" }
  private var finished: Bool {
    [
      "done", "success", "authenticated", "logged_in", "expired", "error", "timeout", "refused",
      "cancelled",
    ].contains(value["status"].text)
  }
  var body: some View {
    VStack(spacing: 20) {
      HStack {
        Text(initial["login_copy"]["title"].string ?? "连接音乐平台").font(.headline)
        Spacer()
        Button("关闭") {
          if needsCode { submit("") } else { close() }
        }.disabled(submitting)
      }
      if let address = initial["authorization_url"].string, let url = URL(string: address), url.scheme == "https", !finished {
        Link("在浏览器授权", destination: url)
      }
      if let image, !finished {
        Image(nsImage: image).interpolation(.none).resizable().scaledToFit().frame(
          width: 240, height: 240)
      }
      if ["done", "success", "authenticated", "logged_in"].contains(value["status"].text) {
        Label("登录成功", systemImage: "checkmark.circle.fill").foregroundStyle(.green)
      } else if needsCode {
        TextField("受信任设备收到的六位验证码", text: $code)
          .onSubmit { if validCode { submit(code) } }
        Button("验证并连接") { submit(code) }.disabled(!validCode || submitting)
      } else {
        Text(
          value["status"].text == "scanned"
            ? initial["login_copy"]["scanned"].string ?? "请在音乐平台确认"
            : finished ? "登录已结束，可关闭后重试" : initial["login_copy"]["scan"].string ?? "请使用音乐平台扫码")
      }
      if let error = error ?? value["error"].string { Text(error).font(.caption).foregroundStyle(.orange) }
    }.padding(28).frame(width: 400)
      .interactiveDismissDisabled(needsCode)
      .task(id: "\(store.sessionID):\(initial["session_id"].text)") {
        value = initial
        updateImage()
        guard let session = initial["session_id"].string else { return }
        if needsCode { return }
        while !Task.isCancelled && !finished {
          do {
            try await Task.sleep(for: .seconds(2))
            try Task.checkCancellation()
            let next = try await store.api(
              "/providers/\(provider.pathComponentEncoded)/login/\(session.pathComponentEncoded)"
            )
            try Task.checkCancellation()
            value = next
            updateImage()
          } catch is CancellationError { return } catch {
            self.error = error.localizedDescription
            return
          }
        }
        if finished { image = nil }
      }
  }
  private var validCode: Bool { code.utf8.count == 6 && code.utf8.allSatisfy { (48...57).contains($0) } }
  private func submit(_ answer: String) {
    guard !submitting, let session = initial["session_id"].string else { return }
    submitting = true
    code = ""
    error = nil
    Task {
      defer { submitting = false }
      do {
        value = try await store.api(
          "/providers/\(provider.pathComponentEncoded)/login/\(session.pathComponentEncoded)",
          method: "POST", body: .object(["code": .string(answer)])
        )
        if value["status"].text == "cancelled" { close() }
        if value["status"].text == "authenticated" { await store.refreshProviders() }
      } catch {
        self.error = error.localizedDescription
      }
    }
  }
  private func updateImage() {
    guard let raw = value["qr_data_url"].string ?? initial["qr_data_url"].string,
      raw.utf8.count < 1_048_576, raw.hasPrefix("data:image/"),
      let separator = raw.firstIndex(of: ","),
      let bytes = Data(base64Encoded: String(raw[raw.index(after: separator)...])),
      let source = CGImageSourceCreateWithData(bytes as CFData, nil),
      let bitmap = CGImageSourceCreateThumbnailAtIndex(
        source, 0,
        [
          kCGImageSourceCreateThumbnailFromImageAlways: true,
          kCGImageSourceThumbnailMaxPixelSize: 512,
        ] as CFDictionary)
    else { return }
    image = NSImage(cgImage: bitmap, size: NSSize(width: bitmap.width, height: bitmap.height))
  }
}
