import SwiftUI

struct DesktopHomeHero: View {
    let store: MusicStore
    let daily: ResourceStore
    let width: CGFloat
    let open: (DailyPlaylistSnapshot) -> Void
    let resume: (() -> Void)?
    let edit: () -> Void
    let editing: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var page = 0

    var body: some View {
        let tracks = (try? daily.value["items"].decode([Track].self)) ?? []
        let offset = (page * 3) % max(1, tracks.count)
        let queue = Array(tracks.dropFirst(offset)) + tracks.prefix(offset)
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 16) {
                Button {
                    open(DailyPlaylistSnapshot(date: daily.value["date"].text, tracks: queue, scores: daily.value["scores"].object))
                } label: {
                    HStack(spacing: 4) {
                        Text("今日推荐").font(.system(size: 21, weight: .bold))
                        Image(systemName: "chevron.right").font(.caption.bold()).foregroundStyle(.secondary)
                    }
                }.disabled(queue.isEmpty)
                Button { if let song = queue.first { play(song, queue) } } label: {
                    Label("播放全部", systemImage: "play.fill").font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(MusicStyle.onAccent).padding(.horizontal, 14).frame(height: 30)
                        .background(MusicStyle.accent, in: Capsule())
                }.disabled(queue.isEmpty || !store.canPlay)
                if let resume, width > 560 {
                    Button("继续聆听", action: resume).foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
                if queue.count > 3 {
                    Button("换一批", systemImage: "arrow.clockwise") {
                        withAnimation(reduceMotion ? nil : .smooth(duration: 0.29)) { page += 1 }
                    }
                }
                Button(editing ? "完成编排" : "编排首页", systemImage: editing ? "checkmark" : "slider.horizontal.3", action: edit)
                    .labelStyle(.iconOnly).frame(width: 28, height: 30).help(editing ? "完成编排" : "编排首页")
            }.buttonStyle(.plain)
            if queue.isEmpty {
                HStack {
                    Text(daily.error != nil ? "暂时无法读取" : daily.value == .null ? "正在选曲…" : "暂无可用曲目")
                    if !daily.loading {
                        Button("重试") { Task { await daily.load("/recommendations/daily", store: store) } }
                    }
                }.foregroundStyle(.secondary).frame(height: 110)
            } else {
                let narrow = width < 830
                let tileWidth = narrow ? min(340, width * 0.83) : (width - 28) / 3
                ScrollView(.horizontal) {
                    HStack(spacing: 14) {
                        ForEach(Array(queue.prefix(3).enumerated()), id: \.element.id) { index, track in
                            DailyRecord(store: store, track: track, width: tileWidth, index: offset + index,
                                        reason: daily.value["reasons"][track.id].text) { play(track, queue) }
                                .contextMenu { TrackActions(track: track, store: store) }
                        }
                    }.scrollTargetLayout()
                }.scrollIndicators(.hidden).scrollTargetBehavior(.viewAligned)
                    .id(page).transition(reduceMotion ? .identity : .opacity.combined(with: .offset(y: 6)))
            }
        }
        .task(id: "\(store.sessionID):\(store.connected):\(store.coreReachable):\(store.uiActive):\(store.systemSleeping)") {
            while store.connected, store.coreReachable, store.uiActive, !store.systemSleeping, !Task.isCancelled {
                await daily.load("/recommendations/daily", store: store, reuseFor: 30)
                do { try await Task.sleep(for: .seconds(1800)) } catch { return }
            }
        }
    }
    private func play(_ track: Track, _ queue: [Track]) {
        Task { await store.playList(queue, starting: track.id) }
    }
}

private struct DailyRecord: View {
    let store: MusicStore
    let track: Track
    let width: CGFloat
    let index: Int
    let reason: String
    let play: () -> Void
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var hover = false
    private static let tint: [UInt32] = [0xc5edf6,0xe7dffe,0xffdfc1,0xd9ecce,0xfce1e4,0xd7e2fa]

    var body: some View {
        let art = min(122, max(74, width * 0.265))
        let tint = EditorialPalette.color(Self.tint[index % Self.tint.count])
        let dark = scheme == .dark
        let active = store.zone?.track?.id == track.id && store.zone?.status == "playing"
        ZStack(alignment: .topTrailing) {
            Button(action: play) {
                HStack(spacing: art * 0.34) {
                    ZStack {
                        Circle().fill(AngularGradient(colors: [.black, .gray, .black, .black, .gray, .black], center: .center))
                            .padding(2).offset(x: art * (hover || active ? 0.26 : 0.20))
                        ArtworkView(track: track, store: store, radius: 9).shadow(color: .black.opacity(0.18), radius: 5, y: 4)
                    }.frame(width: art, height: art)
                    VStack(alignment: .leading, spacing: 4) {
                        Text(track.title).font(.system(size: width < 330 ? 16 : 18, weight: .bold))
                        Text(track.artist).font(.system(size: 13)).opacity(0.74)
                        if !reason.isEmpty {
                            Label(reason, systemImage: "waveform").font(.system(size: 11))
                                .opacity(0.73).padding(.top, 9).help(reason)
                        }
                    }.lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                }.padding(.leading, 15).padding(.trailing, 43)
                    .frame(width: width, height: art + 34).contentShape(Rectangle())
                    .overlay(alignment: .bottomTrailing) {
                        Image(systemName: "play.fill").font(.system(size: 12)).foregroundStyle(hover || active ? Color.white : .black)
                            .frame(width: 29, height: 29).background(hover || active ? MusicStyle.accent : .white, in: Circle()).padding(11)
                    }
            }.buttonStyle(.plain).disabled(!store.canPlay).accessibilityLabel("播放 \(track.title)，\(track.artist)")
                .onHover { value in withAnimation(reduceMotion ? nil : .easeOut(duration: 0.21)) { hover = value } }
            FavoriteButton(track: track, store: store, size: 17).id(track.id).padding(12)
        }
        .foregroundStyle(dark ? Color.white : EditorialPalette.color(0x162234))
        .background(LinearGradient(colors: [tint.opacity(dark ? 0.26 : 1), tint.opacity(dark ? 0.10 : 0.38)], startPoint: .topLeading, endPoint: .bottomTrailing))
        .background(dark ? EditorialPalette.color(0x101726) : Color.white)
        .clipShape(RoundedRectangle(cornerRadius: 17, style: .continuous))
    }
}
