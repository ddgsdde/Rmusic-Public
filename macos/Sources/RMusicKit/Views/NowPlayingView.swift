import SwiftUI
import AppKit

struct NowPlayingView: View {
    let store: MusicStore
    let close: () -> Void
    var openQueue: () -> Void = {}
    var artworkMotion: Namespace.ID? = nil
    @State private var arrived = false
    @State private var volumeBusy = false
    private var animated: Bool { !reduceMotion && !lowPerformance }
    @AppStorage("nativePlayerView") private var layout = "coast"
    @AppStorage("playerAtmosphere") private var atmosphere = true
    @AppStorage("playerLowPerformance") private var lowPerformance = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorScheme) private var scheme
    @Environment(\.scenePhase) private var scenePhase
    @StoredState private var palette = ArtworkPalette.fallback
    @StoredState private var customizing = false
    @State private var showSignal = false
    private var theme: ListeningTheme {
        switch AppearanceStore.shared.theme {
        case .grove: scheme == .dark ? .midnight : .paper
        case .coast, .signal: scheme == .dark ? .aurora : .silk
        default: scheme == .dark ? .midnight : .paper
        }
    }
    private var moving: Bool { !lowPerformance && !reduceMotion && store.uiActive && !store.systemSleeping && scenePhase == .active && store.zone?.status == "playing" }
    private var resolutionLabel: String {
        store.outputRateLabel
    }
    var body: some View {
        ZStack {
            MusicStyle.canvas(scheme).ignoresSafeArea()
            if atmosphere {
                ListeningBackdrop(palette: palette, theme: theme, moving: moving)
                    .animation(reduceMotion || lowPerformance ? nil : .easeInOut(duration: 1.2), value: palette)
                    .opacity(layout == "coast" ? 0.84 : (scheme == .dark ? 0.48 : 0.34))
                    .ignoresSafeArea()
            }
            VStack(spacing: 0) {
                toolbar.padding(.horizontal, 34).padding(.top, 16).padding(.bottom, 8)
                if layout == "coast" { coastStage }
                else {
                nativeComposition
                TransportView(store: store, openPlayer: close, openQueue: openQueue, floatingBackground: true, keepFavoriteVisible: true)
                    .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 22))
                    .overlay(RoundedRectangle(cornerRadius: 22).strokeBorder(MusicStyle.cardBorder(scheme)))
                    .clipShape(RoundedRectangle(cornerRadius: 22))
                    .shadow(color: .black.opacity(scheme == .dark ? 0.36 : 0.12), radius: 22, y: 10)
                    .frame(maxWidth: 940)
                    .padding(.horizontal, 32).padding(.bottom, 16)
                }
            }.animation(animated ? .smooth(duration: 0.38) : nil, value: layout)
            .onAppear {
                withAnimation(animated ? .spring(duration: 0.65, bounce: 0.06).delay(0.08) : nil) { arrived = true }
            }
        }
        .task(id: "\(store.sessionID):\(store.zone?.track?.id ?? ""):\(store.zone?.track?.cover_url ?? "")") {
            guard let track = store.zone?.track else { palette = .fallback; return }
            let image = await store.artwork.image(track, store: store, resolveMissing: true)
            guard !Task.isCancelled else { return }
            guard let bitmap = image?.cgImage(forProposedRect: nil, context: nil, hints: nil) else { palette = .fallback; return }
            let worker = Task.detached(priority: .utility) { ArtworkPalette.extract(bitmap) }
            let next = await withTaskCancellationHandler { await worker.value } onCancel: { worker.cancel() }
            guard !Task.isCancelled else { return }
            palette = next
        }
        .accessibilityIdentifier("immersivePlayer")
    }
    private var coastStage: some View {
        GeometryReader { geo in
            let width = min(470, geo.size.width * 0.35, max(262, geo.size.height - 246))
            let side = min(width, max(175, geo.size.height - 234))
            HStack(spacing: min(138, geo.size.width * 0.084)) {
                VStack(spacing: 20) {
                    ArtworkView(track: store.zone?.track, store: store, radius: 19, resolveMissing: true)
                        .artworkFlight(artworkMotion, enabled: animated)
                        .frame(width: side, height: side)
                        .shadow(color: palette.swatches[0].color.opacity(0.38), radius: 30, y: 18)
                        .shadow(color: .black.opacity(0.13), radius: 10, y: 6)
                        .scaleEffect(store.zone?.status == "playing" || !animated ? 1 : 0.94)
                        .animation(animated ? .spring(duration: 0.46) : nil, value: store.zone?.status)
                    TransportView(store: store, openPlayer: close, openQueue: openQueue, stage: true)
                        .offset(y: arrived || !animated ? 0 : 24).opacity(arrived || !animated ? 1 : 0)
                }.frame(width: width)
                ListeningLyrics(store: store)
                    .frame(width: min(590, geo.size.width * 0.43), height: geo.size.height * 0.82)
                    .opacity(arrived || !animated ? 1 : 0).offset(y: arrived || !animated ? 0 : 42)
            }.frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .overlay(alignment: .bottom) {
            HStack {
                VolumeControlView(store: store, interactionChanged: { volumeBusy = $0 })
                Spacer()
                if let track = store.zone?.track {
                    Button("找相似", systemImage: "sparkle.magnifyingglass") { store.similarSongs.find(track, store: store) }
                }
                Button("播放队列", systemImage: "text.line.first.and.arrowtriangle.forward", action: openQueue)
            }.labelStyle(.iconOnly).buttonStyle(MusicControlStyle()).padding(.horizontal, 32).padding(.bottom, 13)
        }
    }
    private var nativeComposition: some View {
        GeometryReader { geometry in
            let horizontalPadding = max(24, min(56, geometry.size.width * 0.045))
            let innerSize = CGSize(
                width: max(200, geometry.size.width - horizontalPadding * 2),
                height: max(200, geometry.size.height - 20)
            )
            composition(innerSize)
                .frame(width: innerSize.width, height: innerSize.height, alignment: .center)
                .padding(.horizontal, horizontalPadding)
                .padding(.vertical, 10)
        }
    }
    private var toolbar: some View {
        VStack(spacing: 8) {
            HStack(spacing: 12) {
                Button(action: close) {
                    Label("返回工作区", systemImage: "chevron.down")
                        .font(.system(size: 12, weight: .medium))
                        .padding(.horizontal, 12).frame(height: 32)
                        .background(MusicStyle.elevated(scheme), in: Capsule())
                        .overlay(Capsule().strokeBorder(MusicStyle.cardBorder(scheme)))
                }
                .buttonStyle(.plain)
                .help("收起播放页")
                Spacer(minLength: 4)
                if layout == "coast" {
                    Text("正在播放").font(.system(size: 14, weight: .semibold))
                } else {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 10) {
                        modeSwitchCapsule
                        if let specPill = resolutionBadge {
                            Button { showSignal.toggle() } label: { specPill }.buttonStyle(.plain).help("信号路径")
                                .popover(isPresented: $showSignal) {
                                    SignalPathView(store: store, close: { showSignal = false }, compact: true).frame(width: 366)
                                }
                        }
                    }
                    modeSwitchCapsule
                    Color.clear.frame(width: 1, height: 1)
                }
                }
                Spacer(minLength: 4)
                HStack(spacing: 4) {
                    PlaybackTransferButton(store: store)
                    SleepTimerButton(store: store, compact: true)
                    Button("外观与布局", systemImage: "slider.horizontal.3") { customizing = true }
                        .labelStyle(.iconOnly).buttonStyle(MusicControlStyle()).help("播放页外观与布局")
        .popover(isPresented: $customizing) {
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    HStack { Text("播放页外观").font(.title2.bold()); Spacer(); Button("完成") { customizing = false }.keyboardShortcut(.defaultAction) }
                    ListeningAppearanceSettings()
                    Toggle("流动氛围背景", isOn: $atmosphere)
                    Toggle("减少动态效果", isOn: $lowPerformance)
                }.padding(28)
            }.frame(width: 380, height: 300)
        }

                    if let track = store.zone?.track {
                        Menu("歌曲操作", systemImage: "ellipsis") { TrackActions(track: track, store: store) }
                            .labelStyle(.iconOnly).menuStyle(.borderlessButton).frame(width: 28, height: 28)
                    }
                    ThemeMenu()
                }
                .padding(.horizontal, 6).frame(height: 36)
                .background(MusicStyle.elevated(scheme), in: Capsule())
                .overlay(Capsule().strokeBorder(MusicStyle.cardBorder(scheme)))
            }
        }
    }
    private var modeSwitchCapsule: some View {
        HStack(spacing: 3) {
            modeChip("海风", "coast")
            modeChip("唱片舞台", "record")
            modeChip("封面卡片", "album")
            modeChip("纯享歌词", "lyrics")
        }
        .padding(3)
        .background(MusicStyle.elevated(scheme), in: Capsule())
        .overlay(Capsule().strokeBorder(MusicStyle.cardBorder(scheme)))
    }
    private var resolutionBadge: AnyView? {
        guard let zone = store.zone else { return nil }
        return AnyView(
            Text(resolutionLabel.isEmpty ? store.playbackOutputLabel(zone) : "\(store.playbackOutputLabel(zone)) · \(resolutionLabel)")
                .font(.system(size: 11, design: .monospaced))
                .foregroundStyle(.secondary)
                .lineLimit(1)
                .fixedSize(horizontal: true, vertical: false)
                .padding(.horizontal, 12).frame(height: 30)
                .background(MusicStyle.elevated(scheme), in: Capsule())
                .overlay(Capsule().strokeBorder(MusicStyle.cardBorder(scheme)))
        )
    }
    private func modeChip(_ title: String, _ value: String) -> some View {
        let active = layout == value
        return Button { layout = value } label: {
            Text(title)
                .font(.system(size: 12, weight: .medium))
                .padding(.horizontal, 12).frame(height: 26)
                .foregroundStyle(active ? MusicStyle.onAccent : .secondary)
                .background(active ? MusicStyle.accent : .clear, in: Capsule())
        }
        .buttonStyle(.plain)
    }
    @ViewBuilder private func composition(_ size: CGSize) -> some View {
        if layout == "custom" { PlayerModulesView(store: store, lyrics: ListeningLyrics(store: store)) }
        else if layout == "lyrics" {
            ListeningLyrics(store: store, centered: true)
                .frame(maxWidth: 880, maxHeight: .infinity)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if size.width < 820 {
            let compactSize = min(200, max(110, size.height * 0.24))
            VStack(spacing: 16) {
                HStack(spacing: 18) {
                    stageArt(size: compactSize)
                    trackHeading
                        .frame(maxWidth: 340, alignment: .leading)
                }
                Divider()
                    .overlay(MusicStyle.cardBorder(scheme))
                    .frame(maxWidth: 520)
                ListeningLyrics(store: store, centered: true)
                    .frame(maxWidth: 680, maxHeight: .infinity)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            let dividerGap = max(24, min(44, size.width * 0.032))
            let halfWidth = max(240, (size.width - dividerGap * 2 - 1) / 2)
            let artSize = min(400, max(200, min(halfWidth - 28, size.height - 190)))
            HStack(alignment: .center, spacing: dividerGap) {
                VStack(alignment: .center, spacing: 18) {
                    Spacer(minLength: 0)
                    stageArt(size: artSize)
                    if size.height > 430 { trackHeading.frame(maxWidth: min(halfWidth - 16, 420)) }
                    Spacer(minLength: 0)
                }
                .frame(width: halfWidth)
                .frame(maxHeight: .infinity, alignment: .center)

                Rectangle()
                    .fill(MusicStyle.cardBorder(scheme))
                    .frame(width: 1)
                    .padding(.vertical, 28)

                VStack(alignment: .leading, spacing: 12) {
                    if size.height <= 430 { trackHeading }
                    ListeningLyrics(store: store)
                }
                .frame(width: halfWidth)
                .frame(maxHeight: .infinity, alignment: .leading)
            }
            .frame(width: size.width, height: size.height, alignment: .center)
        }
    }
    @ViewBuilder private func stageArt(size: CGFloat) -> some View {
        if layout == "record" { ListeningRecord(store: store, size: size, moving: moving, paper: theme == .paper) }
        else {
            ArtworkView(track: store.zone?.track, store: store, radius: theme == .paper ? 6 : 18, resolveMissing: true).frame(width: size, height: size)
                .shadow(color: .black.opacity(0.24), radius: 28, y: 16)
        }
    }
    private var trackHeading: some View {
        VStack(alignment: .center, spacing: 8) {
            Text(store.zone?.track?.title ?? "尚未播放")
                .font(.system(size: 26, weight: .semibold, design: .serif))
                .lineLimit(2)
                .multilineTextAlignment(.center)
            if let track = store.zone?.track {
                HStack(spacing: 4) {
                    CatalogTextLink(track: track, store: store)
                    if !track.album.isEmpty {
                        Text("·").foregroundStyle(.tertiary)
                        CatalogTextLink(track: track, store: store, album: true)
                    }
                }
                .font(.system(size: 14))
                .foregroundStyle(.secondary)
                .lineLimit(1)

                HStack(spacing: 6) {
                    metaPill(store.sourceName(track.source ?? ""))
                    if let zone = store.zone, !zone.queue.isEmpty {
                        metaPill("队列 \(zone.queue_index + 1) / \(zone.queue.count)")
                    }
                }.padding(.top, 2)

                Button {
                    store.detailTrack = track
                    close()
                } label: {
                    Label("歌曲资料", systemImage: "info.circle")
                        .font(.caption.weight(.medium))
                        .padding(.horizontal, 11).frame(height: 28)
                        .background(MusicStyle.elevated(scheme), in: Capsule())
                        .overlay(Capsule().strokeBorder(MusicStyle.cardBorder(scheme)))
                }.buttonStyle(.plain).padding(.top, 4)
            }
        }.frame(maxWidth: .infinity, alignment: .center)
    }
    private func metaPill(_ text: String) -> some View {
        Text(text)
            .font(.caption2.weight(.medium))
            .foregroundStyle(.secondary)
            .padding(.horizontal, 10).padding(.vertical, 3)
            .background(MusicStyle.elevated(scheme), in: Capsule())
            .overlay(Capsule().strokeBorder(MusicStyle.cardBorder(scheme)))
    }
}
