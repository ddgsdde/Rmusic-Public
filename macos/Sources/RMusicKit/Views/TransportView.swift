import SwiftUI

struct TransportView: View {
    @Bindable var store: MusicStore
    var openPlayer: () -> Void = {}
    var openQueue: () -> Void = {}
    var floatingBackground = false
    var stage = false
    var artworkMotion: Namespace.ID? = nil
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    var keepFavoriteVisible = false
    var interactionChanged: (Bool) -> Void = { _ in }
    @Environment(\.colorScheme) private var scheme
    @StoredState private var showSignal = false
    @StoredState private var seeking: Double?
    @StoredState private var volumeInteraction = false
    @StoredState private var transportWidth: CGFloat = 760
    @ViewBuilder private var bufferLayer: some View {
        if let zone = store.zone, zone.id.hasPrefix("travel-"), let instance = zone.playback_id,
           let track = zone.track, track.duration > 0, seeking == nil,
           store.streamBuffer["core_playback_id"].string == instance,
           store.streamBuffer["track_id"].string == track.id {
            let played = min(track.duration, store.presentationClock.reading(zone).position)
            let prefix = store.streamBuffer["buffered_fraction"].number * track.duration
            let reportPosition = store.streamBuffer["position"].number
            let until = min(track.duration, store.streamBuffer["buffered_until"].number)
            let from = max(played, reportPosition)
            GeometryReader { geometry in
                let width = max(0, geometry.size.width - 12)
                let scale = width / track.duration
                ZStack(alignment: .leading) {
                    if prefix > played {
                        Capsule().fill(Color.secondary.opacity(0.5))
                            .frame(width: (min(prefix, track.duration) - played) * scale, height: 3)
                            .offset(x: played * scale + 6)
                    }
                    if until > max(from, prefix) {
                        Capsule().fill(Color.secondary.opacity(0.5))
                            .frame(width: (until - max(from, prefix)) * scale, height: 3)
                            .offset(x: max(from, prefix) * scale + 6)
                    }
                }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
            }.accessibilityHidden(true)
        }
    }
    private var progress: some View {
            TimelineView(.animation(minimumInterval:0.25,paused: !store.uiActive || store.systemSleeping || store.zone?.status != "playing" || store.bufferingTrack != nil)) { _ in
            Slider(value: Binding(get: { min(seeking ?? (store.bufferingTrack == nil ? store.presentationClock.reading(store.zone).position : store.zone?.position ?? 0), duration) }, set: { seeking = $0 }), in: 0...duration) { editing in
                if !editing, let value = seeking { Task { await store.transport("seek", body: ["position": .number(value)]); seeking = nil } }
            }.controlSize(.mini).tint(MusicStyle.accent)
                .overlay { bufferLayer.allowsHitTesting(false) }
                .accessibilityLabel("播放进度").disabled(!store.canPlay || store.zone?.track == nil || store.zone?.preparing != nil)

            }
    }
    private var timedProgress: some View {
        TimelineView(.animation(minimumInterval: 0.5, paused: !store.uiActive || store.systemSleeping || store.zone?.status != "playing")) { _ in
            HStack(spacing: 10) {
                Text(timeLabel(seeking ?? store.presentationClock.reading(store.zone).position))
                progress
                Text(timeLabel(store.zone?.track?.duration ?? 0))
            }.font(.system(size:11,weight:.medium).monospacedDigit()).foregroundStyle(.secondary)
        }
    }
    private var stageControls: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 14) {
                VStack(alignment: .leading, spacing: 4) {
                    Text(store.zone?.preparing?.title ?? store.zone?.track?.title ?? "未在播放")
                        .font(.system(size: 26, weight: .bold)).lineLimit(1).minimumScaleFactor(0.7)
                    if let preparing = store.zone?.preparing { Text(preparing.label) }
                    else if let track = store.zone?.track {
                        CatalogTextLink(track: track, store: store).font(.system(size: 16)).foregroundStyle(.secondary).lineLimit(1)
                    }
                }
                Spacer(minLength: 0)
                if let track = store.zone?.track { FavoriteButton(track: track, store: store, size: 23).id(track.id) }
            }
            Button { showSignal.toggle() } label: {
                Label(quality, systemImage: "waveform").font(.system(size:12,weight:.medium)).foregroundStyle(.secondary)
            }.buttonStyle(.plain).help("信号路径")
                .popover(isPresented: $showSignal) { SignalPathView(store: store, close: { showSignal = false }, compact: true).frame(width: 360) }
            timedProgress
            PlaybackButtons(store: store, expanded: true).frame(maxWidth: .infinity).padding(.top, 3)
        }
    }
    var body: some View {
        Group {
            if stage { stageControls }
            else {
                transportRow(showSignalLabel: transportWidth >= 1030, showFavorite: keepFavoriteVisible || transportWidth >= 830)
                    .padding(.horizontal, 22).padding(.vertical, 12)
            }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { transportWidth = $0 }
        .background {
            if stage { Color.clear } else if floatingBackground {
                Rectangle().fill(.ultraThinMaterial)
                    .overlay(scheme == .dark ? Color.black.opacity(0.18) : Color.white.opacity(0.24))
            }
            else { Rectangle().fill(.bar) }
        }.contextMenu {
            if let track = store.zone?.track {
                Button("找相似", systemImage: "sparkle.magnifyingglass") { store.similarSongs.find(track, store: store) }
            }
            Button("停止播放", systemImage: "stop.fill") { Task { await store.transport("stop") } }
        }
            .onChange(of: showSignal || seeking != nil || volumeInteraction) { _, value in interactionChanged(value) }
            .onDisappear { interactionChanged(false) }
    }
    private var quality: String { store.outputRateLabel }
    private var duration: Double { max(1, store.zone?.track?.duration ?? 1) }

    private func transportRow(showSignalLabel: Bool, showFavorite: Bool) -> some View {
        HStack(spacing: 14) {
            Button(action: openPlayer) {
                HStack(spacing: 12) {
                    ArtworkView(track: store.zone?.track, store: store, radius: 10, resolveMissing: true)
                        .artworkFlight(artworkMotion, enabled: !reduceMotion)
                        .frame(width: 54, height: 54)
                    VStack(alignment: .leading, spacing: 4) {
                        Text(store.zone?.preparing?.title ?? store.zone?.track?.title ?? "未在播放").font(.system(size: 13, weight: .semibold)).lineLimit(1)
                        Group {
                            if let preparing = store.zone?.preparing { Text(preparing.label) }
                            else if let id = store.bufferingTrack, store.zone?.track?.id == id, store.zone?.status == "playing" { Text("正在缓冲…") }
                            else if let track = store.zone?.track { CatalogTextLink(track: track, store: store) }
                            else { Text("选择歌曲") }
                        }.font(.system(size: 11)).foregroundStyle(.secondary).lineLimit(1)
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            .buttonStyle(.plain)
            .frame(minWidth: 130, maxWidth: .infinity, alignment: .leading)
            .help("展开播放页")

            VStack(spacing: 2) {
                PlaybackButtons(store: store)
                timedProgress
            }.frame(width: min(470, max(232, transportWidth * 0.35)))

            HStack(spacing: transportWidth < 900 ? 5 : 10) {
                if showFavorite, let track = store.zone?.track {
                    FavoriteButton(track: track, store: store, size: 20).id(track.id)
                }
                if transportWidth >= 950, let track = store.zone?.track {
                    Button("找相似", systemImage: "sparkle.magnifyingglass") { store.similarSongs.find(track, store: store) }
                        .labelStyle(.iconOnly).buttonStyle(MusicControlStyle()).help("找相似歌曲")
                }
                Button { showSignal = true } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "waveform.path").foregroundStyle(MusicStyle.accent)
                        if showSignalLabel {
                            Text(quality)
                                .font(.system(size: 10).monospacedDigit())
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                        }
                    }
                    .padding(.horizontal, showSignalLabel ? 8 : 4)
                    .padding(.vertical, 5)
                    .background(MusicStyle.elevated(scheme).opacity(showSignalLabel ? 0.8 : 0), in: Capsule())
                    .fixedSize(horizontal: true, vertical: false)
                }
                .buttonStyle(MusicControlStyle())
                .help("信号路径")
                .popover(isPresented: $showSignal) { SignalPathView(store: store, close: { showSignal = false }, compact: true).frame(width: 380) }

                VolumeControlView(store: store, interactionChanged: { volumeInteraction = $0 })
                    .fixedSize(horizontal: true, vertical: false)
                SleepTimerButton(store: store, compact: true)
                    .fixedSize(horizontal: true, vertical: false)
                Button("播放队列", systemImage: "text.line.first.and.arrowtriangle.forward", action: openQueue)
                    .labelStyle(.iconOnly)
                    .buttonStyle(MusicControlStyle())
                    .help("播放队列（\(store.zone?.queue.count ?? 0) 首）")
                    .fixedSize(horizontal: true, vertical: false)
            }
            .fixedSize(horizontal: true, vertical: false)
            .frame(maxWidth: .infinity, alignment: .trailing)
        }
    }
}
struct PlaybackButtons: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let store: MusicStore
    var expanded = false
    private var preparing: Bool { store.zone?.preparing != nil }
    private var playing: Bool { store.zone?.status == "playing" }
    var body: some View {
        HStack(spacing: expanded ? 25 : 18) {
            PlaybackModeControl(store: store, shuffle: true)
            Button("上一首", systemImage: "backward.end.fill") { Task { await store.transport("previous") } }
                .buttonStyle(MusicControlStyle()).font(.system(size: 16))
            Button { Task { await store.transport(preparing ? "stop" : playing ? "pause" : "play") } } label: {
                Image(systemName: preparing ? "stop.fill" : playing ? "pause.fill" : "play.fill").font(.system(size: 18, weight: .semibold)).foregroundStyle(MusicStyle.onAccent).frame(width: expanded ? 52 : 40, height: expanded ? 52 : 40).background(MusicStyle.accent, in: Circle())
                    .contentTransition(reduceMotion ? .identity : .symbolEffect(.replace))
            }.buttonStyle(MusicButtonStyle()).keyboardShortcut(.space, modifiers: []).accessibilityLabel(preparing ? "取消下载" : playing ? "暂停" : "播放").accessibilityIdentifier("playPause")
            Button("下一首", systemImage: "forward.end.fill") { Task { await store.transport("next") } }.buttonStyle(MusicControlStyle()).font(.system(size: 16))
            PlaybackModeControl(store: store)
        }.labelStyle(.iconOnly).disabled(!store.canPlay)
    }
}

extension View {
    @ViewBuilder func artworkFlight(_ space: Namespace.ID?, enabled: Bool) -> some View {
        if enabled, let space { matchedGeometryEffect(id: "current-cover", in: space) }
        else { self }
    }
}
