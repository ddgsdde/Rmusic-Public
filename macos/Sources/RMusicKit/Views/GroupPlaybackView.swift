import SwiftUI

/// Groups are persistent playback devices. Content is selected from the normal music pages.
struct GroupPlaybackView: View {
  let store: MusicStore
  @StoredState private var groups = ResourceStore()
  @StoredState private var capabilities = ResourceStore()
  @StoredState private var action = WorkflowAction()
  @StoredState private var refresh = UUID()
  @StoredState private var creating = false
  @StoredState private var dissolving: JSONValue?
  @StoredState private var rooms: Set<String> = []
  @StoredState private var source = ""
  @StoredState private var name = "全屋"
  @StoredState private var pending: JSONValue?
  @StoredState private var editingGroup: JSONValue?
  private var supported: Bool { capabilities.value["capabilities"]["device_groups_v1"].boolean }
  private var held: Set<String> { Set(groups.value["items"].array.flatMap { $0["zone_ids"].array.compactMap(\.string) }) }
  private var available: [Zone] {
    store.zones.filter { zone in
      !zone.id.hasPrefix("travel-") && (!held.contains(zone.id) || editingGroup?["zone_ids"].array.contains(.string(zone.id)) == true) && store.endpointSnapshot.contains { endpoint in
        endpoint["id"].text == zone.endpoint_id && GroupRequest.eligible(endpoint)
      }
    }
  }
  var body: some View {
    VStack(alignment: .leading, spacing: 24) {
      FeatureHeader(title: "设备组合") { refresh = UUID() }
      Text("把多个房间的输出组合为一个设备，共享同一条播放队列。").font(.callout).foregroundStyle(.secondary)
      ResourceNotice(resource: groups)
      ResourceNotice(resource: capabilities)
      WorkflowNotice(action: action)
      if supported {
        Button("组合设备", systemImage: "plus") { open() }.buttonStyle(.borderedProminent).popover(isPresented: editorOpen(nil)) { groupEditor }
        if groups.value["items"].array.isEmpty {
          FeatureCard {
            Image(systemName: "hifispeaker.and.homepod.fill").font(.system(size: 34, weight: .light)).foregroundStyle(MusicStyle.accent)
            Text("让几个房间，一起播放").font(.title3.weight(.semibold))
            Text("组合后，在播放设备列表中选择它即可聆听。拆开组合时，各设备原来的队列都会回来。").font(.callout).foregroundStyle(.secondary)
          }
        }
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 300), spacing: 18)], spacing: 18) {
          ForEach(Array(groups.value["items"].array.enumerated()), id: \.offset) { _, group in
            card(group)
          }
        }
      } else if !capabilities.loading {
        Text("当前 Core 尚未提供设备组合，请更新 Core 后使用。").font(.callout).foregroundStyle(.secondary)
      }
      Text("可混合选择支持同步的电脑网桥和嵌入式音箱。").font(.caption).foregroundStyle(.secondary)
      ForEach(Array(store.endpointSnapshot.filter {
        $0["online"].boolean && $0["bridge_protocol"]["transport"].text == "pcm_pull" && !$0["bridge_protocol"]["group"].boolean
      }.enumerated()), id: \.offset) { _, endpoint in
        Text("\(endpoint["name"].text) 当前仅支持单独播放，需升级支持组合同步的固件。").font(.caption).foregroundStyle(.secondary)
      }
    }
    .task(id: "\(store.sessionID):\(store.outputs.roaming):\(refresh)") {
      await capabilities.load("/status", store: store)
      while supported && store.connected && !Task.isCancelled {
        await groups.load("/device-groups", store: store)
        do { try await Task.sleep(for: .seconds(10)) } catch { return }
      }
    }
    .sheet(isPresented: Binding(get: { dissolving != nil }, set: { if !$0 { dissolving = nil } })) {
      VStack(alignment: .leading, spacing: 22) {
        Text("拆开 \(dissolving?["name"].text ?? "组合设备")").font(.title2.weight(.semibold))
        Text("组合播放将停止。各设备会恢复组合前的队列、顺序和位置；原来在播放的设备会保持暂停。").foregroundStyle(.secondary)
        WorkflowNotice(action: action)
        HStack { Spacer(); Button("保留组合") { dissolving = nil }.disabled(action.busy); Button("拆开并恢复原队列", role: .destructive) { dissolve() }.buttonStyle(.borderedProminent).disabled(action.busy) }
      }.padding(28).frame(width: 480).interactiveDismissDisabled(action.busy)
    }
    .onChange(of: rooms) { _, value in if !value.contains(source) { source = value.sorted().first ?? "" } }
    .onChange(of: action.status) { _, status in if let status, (400..<500).contains(status) { pending = nil } }
    .onDisappear { action.cancel() }
  }
  private func card(_ group: JSONValue) -> some View {
    let zone = store.zones.first { $0.id == group["zone_id"].text }
    let online = store.onlineEndpoints.contains(group["endpoint_id"].text)
    return FeatureCard {
      HStack(spacing: 14) {
        Image(systemName: "hifispeaker.and.homepod.fill").font(.system(size: 25, weight: .light)).foregroundStyle(MusicStyle.accent)
        VStack(alignment: .leading, spacing: 5) {
          Text(group["name"].text).font(.headline)
          Text("\(group["zone_ids"].array.count) 个输出 · \(online ? zone?.status == "playing" ? "同步播放中" : "在线" : "部分输出离线")").font(.caption).foregroundStyle(.secondary)
        }
        Spacer()
        if store.selectedZoneID == zone?.id { Image(systemName: "checkmark.circle.fill").foregroundStyle(MusicStyle.accent) }
      }
      GroupMemberControls(store: store, group: group, groups: groups)
      if let zone, let track = zone.track { Text(track.title).font(.callout).lineLimit(1); Text("\(zone.queue.count) 首歌曲").font(.caption).foregroundStyle(.secondary) }
      if let error = group["error"].string { Text(error).font(.caption).foregroundStyle(.orange) }
      Divider()
      HStack {
        Button(store.selectedZoneID == group["zone_id"].text ? "当前播放设备" : online ? "在这里听" : "查看队列") { store.selectPlaybackZone(group["zone_id"].text) }.disabled(zone == nil || action.busy)
        Spacer()
        Button("调整成员") { open(group) }.disabled(action.busy).popover(isPresented: editorOpen(group)) { groupEditor }
        Button("拆开", systemImage: "arrow.triangle.branch") { dissolving = group }.disabled(action.busy)
      }
    }
  }
  private var editor: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 22) {
        HStack { Text(editingGroup == nil ? "组合为一个设备" : "调整组合成员").font(.title2.weight(.semibold)); Spacer(); Button("关闭") { creating = false }.disabled(action.busy) }
        TextField("设备名称，例如客厅与书房", text: $name).disabled(action.busy || pending != nil)
        Text("选择连接到家庭局域网的二至四个输出；可以在外出时遥控组合。").font(.callout).foregroundStyle(.secondary)
        ForEach(editingGroup?["members"].array.compactMap { try? $0.decode(GroupVolumeMember.self) }.filter { member in
          !available.contains { $0.id == member.id }
        } ?? []) { member in
          Toggle("\(member.name) · 离线", isOn: choice(member.id)).toggleStyle(.checkbox)
            .disabled(action.busy || pending != nil || rooms.count >= 4 && !rooms.contains(member.id))
        }
        ForEach(available) { zone in
          Toggle(store.outputLabels.label(zone), isOn: choice(zone.id)).toggleStyle(.checkbox).disabled(action.busy || pending != nil || rooms.count >= 4 && !rooms.contains(zone.id))
        }
        if available.count < 2 && editingGroup == nil { Text("可组合的在线输出不足两个，请先连接或更新原生客户端／网桥。").font(.caption).foregroundStyle(.secondary) }
        if !rooms.isEmpty && editingGroup == nil {
          ThemePicker("初始队列来自", selection: $source) { ForEach(available.filter { rooms.contains($0.id) }) { Text(store.outputLabels.label($0)).tag($0.id) } }.disabled(action.busy || pending != nil)
          Text("其他成员的队列会单独保留，拆开组合后恢复。").font(.caption).foregroundStyle(.secondary)
        }
        WorkflowNotice(action: action)
        HStack { Spacer(); Button(pending == nil ? editingGroup == nil ? "组合为一个设备" : "保存成员" : "重试本次操作") { create() }.buttonStyle(.borderedProminent).disabled(action.busy || pending == nil && (name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || rooms.count < 2 || source.isEmpty)) }
      }
    }
  }
  private func choice(_ id: String) -> Binding<Bool> {
    Binding(get: { rooms.contains(id) }, set: { if $0 { rooms.insert(id) } else { rooms.remove(id) } })
  }
  private func editorOpen(_ group: JSONValue?) -> Binding<Bool> {
    Binding(get: { creating && editingGroup == group }, set: { if !$0 { creating = false } })
  }
  private var groupEditor: some View {
    ScrollView { editor.padding(20) }.frame(width: 460, height: 390).interactiveDismissDisabled(action.busy)
  }
  private func open(_ group: JSONValue? = nil) {
    editingGroup = group
    pending = nil
    if let group {
      rooms=Set(group["zone_ids"].array.compactMap(\.string));source=group["source_zone_id"].text;name=group["name"].text
    } else {
      rooms=available.contains { $0.id == store.selectedZoneID } ? [store.selectedZoneID] : []
      source=rooms.first ?? "";name="全屋"
    }
    creating = true
  }
  private func create() {
    let body = pending ?? .object(["request_id": .string(UUID().uuidString), "name": .string(name.trimmingCharacters(in: .whitespacesAndNewlines)), "zone_ids": .array(rooms.sorted().map(JSONValue.string)), "source_zone_id": .string(source)])
    let request: JSONValue
    let path: String
    if let group = editingGroup {
      path="/device-groups/\(group["id"].text.pathComponentEncoded)"
      request = .object(["name":.string(name.trimmingCharacters(in:.whitespacesAndNewlines)),"zone_ids":.array(rooms.sorted().map(JSONValue.string)),"expected_revision":group["revision"]])
    } else {path="/device-groups";request=body}
    pending = request
    action.send(path, method:editingGroup == nil ? "POST" : "PUT", body: request, store: store) { value in
      pending = nil; creating = false; store.selectedZoneID = value["zone_id"].text; refresh = UUID()
      Task { try? await store.refreshZones() }
    }
  }
  private func dissolve() {
    guard let group = dissolving else { return }
    action.send("/device-groups/\(group["id"].text.pathComponentEncoded)", method: "DELETE", store: store) { _ in
      if store.selectedZoneID == group["zone_id"].text { store.selectedZoneID = group["source_zone_id"].text }
      dissolving = nil; refresh = UUID(); Task { try? await store.refreshZones() }
    }
  }
}

struct GroupVolumeMember: Decodable, Identifiable {
  let zone_id: String
  let name: String
  let online: Bool
  let volume: Double
  let muted: Bool
  let device_volume: JSONValue?
  let volume_control: String?
  let volume_supported: Bool?
  let mute_supported: Bool?
  let volume_max: Double?
  let delay_ms: Int?
  let network_rtt_ms: Double?
  var networkLabel: String {
    guard online, let rtt = network_rtt_ms else { return "网络往返 —" }
    return "网络往返 \(rtt.formatted(.number.precision(.fractionLength(1)))) ms"
  }
  var id: String { zone_id }
  var canSet: Bool { online && volume_supported != false && volume_control != "fixed" }
  var canMute: Bool { online && mute_supported != false && volume_control != "fixed" }
  var label: String {
    if !online { return "离线" }
    if volume_control == "fixed" { return "固定音量" }
    if volume_control == "device" { return canSet ? "硬件音量" : "等待设备上报" }
    return "软件音量"
  }
  func level(_ draft: Double?) -> String {
    guard canSet else { return "—" }
    if volume_control == "device", let hw = device_volume {
      if draft == nil, let text = hw.hardwareLevel { return text }
      let count = hw["step_count"].integer
      if hw["display_unit"].string != "db", count > 1, let draft {
        return "\(Int((draft * Double(count - 1)).rounded())) / \(count - 1) 档"
      }
    }
    return "\(Int(((draft ?? volume) * 100).rounded()))%"
  }
}

private struct GroupMemberVolume: View {
  let store: MusicStore
  let group: String
  let member: GroupVolumeMember
  let accept: (JSONValue) -> Void
  @StoredState private var control = VolumeControlState()
  @State private var muting = false
  @State private var delayDraft: Int?
  @State private var saving = false
  var body: some View {
    VStack(alignment: .leading, spacing: 5) {
      HStack {
        Text(member.name).lineLimit(1)
        Text(member.label).foregroundStyle(.secondary)
        Spacer()
        Text(member.level(control.draft)).monospacedDigit()
      }.font(.caption)
      HStack {
        Button(member.muted ? "取消静音" : "静音", systemImage: member.muted ? "speaker.slash" : "speaker.wave.2") {
          muting = true
          Task { defer { muting = false }; await save(.object(["muted": .bool(!member.muted)])) }
        }.labelStyle(.iconOnly).disabled(!member.canMute || muting || control.writing)
        Slider(value: Binding(get: { min(1, max(0, control.draft ?? member.volume)) }, set: submit), in: 0...1) { editing in
          if editing { control.editing = true } else { control.finishEditing() }
        }
        .accessibilityLabel("\(member.name) 音量")
        .background(VolumeWheelInput(enabled: member.canSet && !muting) { delta, precise in
          submit(wheelVolume(control.draft ?? member.volume, delta: delta, precise: precise))
        })
        .disabled(!member.canSet || muting)
      }
      if let saved = member.delay_ms {
        let delay = delayDraft ?? saved
        HStack(spacing: 6) {
          Text(member.networkLabel).foregroundStyle(.secondary).monospacedDigit()
          Spacer(minLength: 2)
          Text("校正")
          TextField("ms", value: Binding(get: { delay }, set: { delayDraft = min(500, max(-500, $0)) }), format: .number.grouping(.never))
            .frame(width: 46).monospacedDigit().accessibilityLabel("延迟校正，毫秒")
            .onSubmit { commitDelay(saved) }
          Text("ms")
          Stepper("调整", value: Binding(get: { delay }, set: { delayDraft = $0 }), in: -500...500).labelsHidden()
          Button { delayDraft = 0 } label: { Image(systemName: "arrow.counterclockwise") }.help("恢复至 0 ms").disabled(delay == 0)
          Button("保存") { commitDelay(saved) }.disabled(delay == saved)
        }.font(.caption).controlSize(.small).disabled(saving)
          .help("负值提前，正值延后。下次起播生效，不改变当前播放。")
      }
    }.onDisappear { control.reset() }
  }
  private func commitDelay(_ saved: Int) {
    guard !saving, let value = delayDraft, value != saved else { return }
    saving = true
    Task {
      defer { saving = false }
      let session = store.sessionID
      await store.perform {
        let row = try await store.api("/device-groups/\(group.pathComponentEncoded)/members/\(member.id.pathComponentEncoded)/delay", method: "PATCH", body: .object(["delay_ms": .number(Double(value))]))
        if session == store.sessionID { accept(row); delayDraft = nil }
      }
    }
  }
  private func submit(_ volume: Double) {
    guard member.canSet else { return }
    control.submit(min(volume, member.volume_max ?? 1)) { await save(.object(["volume": .number($0)])) }
  }
  private func save(_ body: JSONValue) async {
    let session = store.sessionID
    await store.perform {
      let row = try await store.api("/device-groups/\(group.pathComponentEncoded)/members/\(member.id.pathComponentEncoded)/volume", method: "PATCH", body: body)
      if session == store.sessionID { accept(row) }
    }
  }
}

private struct GroupMemberControls: View {
  let store: MusicStore
  let group: JSONValue
  let groups: ResourceStore
  var body: some View {
    VStack(alignment: .leading, spacing: 14) {
      ForEach(group["members"].array.compactMap { try? $0.decode(GroupVolumeMember.self) }) { member in
        GroupMemberVolume(store: store, group: group["id"].text, member: member) { saved in
          var items = groups.value["items"].array
          guard let index = items.firstIndex(where: { $0["id"] == group["id"] }) else { return }
          var row = items[index].object
          row["members"] = .array(items[index]["members"].array.map { $0["zone_id"] == saved["zone_id"] ? saved : $0 })
          items[index] = .object(row)
          groups.value = .object(["items": .array(items)])
        }
      }
      Text("延迟校正 · 负值提前，正值延后，下一次起播生效")
        .font(.caption2).foregroundStyle(.secondary)
    }
  }
}

struct GroupVolumeButton: View {
  let store: MusicStore
  @State private var open = false
  @StoredState private var groups = ResourceStore()
  var body: some View {
    Button { open.toggle() } label: { Label("设备音量", systemImage: "slider.horizontal.3") }
      .buttonStyle(.borderless).help("分别调节各设备的音量和延迟")
      .popover(isPresented: $open) {
        VStack(alignment: .leading, spacing: 16) {
          Text(store.zone?.name ?? "设备组合").font(.headline)
          ResourceNotice(resource: groups)
          if let group = groups.value["items"].array.first(where: { $0["zone_id"].string == store.zone?.id }) {
            GroupMemberControls(store: store, group: group, groups: groups)
          }
        }.padding(18).frame(width: 366)
        .task(id: store.volumeTargetID) {
          while !Task.isCancelled && store.connected {
            await groups.load("/device-groups", store: store)
            do { try await Task.sleep(for: .seconds(10)) } catch { break }
          }
        }
      }
  }
}
