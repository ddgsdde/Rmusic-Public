import SwiftUI

struct ListeningLyrics: View {
    let store: MusicStore
    var centered = false
    @AppStorage("lyricLanguage") private var lyricLanguage = ""
    @AppStorage("lyricOffset") private var lyricOffset = 0.0
    @AppStorage("lyricTranslation") private var lyricTranslation = true
    @AppStorage("lyricRomanization") private var lyricRomanization = true
    @AppStorage("lyricMode") private var lyricMode = "bilingual"
    @AppStorage("lyricWords") private var lyricWords = true
    @AppStorage("playerLowPerformance") private var lowPerformance = false
    @AppStorage("lyricFontSize") private var lyricFontSize = 23.0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Namespace private var lyricCoordinates
    @StoredState private var showLyricSettings = false
    @StoredState private var activeID: Int?
    @StoredState private var following = true
    @StoredState private var scrollAnchor = LyricScrollAnchor()
    @StoredState private var sourceBusy = false
    private var rendering: Bool { store.uiActive && !store.systemSleeping }
    var body: some View {
        content.background {
            TimelineView(.animation(minimumInterval: lowPerformance ? 0.15 : 1.0 / 15,
                                    paused: store.zone?.status != "playing" || !rendering || store.details.lines.isEmpty)) { _ in
                Color.clear.onChange(of: active, initial: true) { _, id in activeID = id }
            }
        }
        .onChange(of: store.details.documentID) { following = true }
    }
    private var hasTranslation: Bool {
        store.details.lines.contains { !($0.translation ?? "").isEmpty }
    }
    private var translationLabel: String {
        guard hasTranslation else { return "无译文" }
        switch displayMode {
        case "original": return "原文"
        case "translation": return "译文"
        default: return "双语"
        }
    }
    private var content: some View {
        VStack(alignment: .leading, spacing: 6) {
          HStack(spacing: 8) {
            let sourceText = store.details.document["source"].string ?? ""
            Text(sourceText.isEmpty ? "歌词" : "歌词 · \(store.sourceName(sourceText))")
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(.secondary.opacity(0.8))
            Spacer()
            Button {
                guard hasTranslation else { return }
                let next: String
                switch displayMode {
                case "original": next = "bilingual"
                case "bilingual": next = "translation"
                default: next = "original"
                }
                lyricMode = next
                lyricTranslation = next != "original"
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: "character.book.closed")
                        .font(.system(size: 11))
                    Text(translationLabel)
                        .font(.system(size: 11, weight: .medium))
                }
                .padding(.horizontal, 10).frame(height: 28)
                .background(.primary.opacity(0.05), in: Capsule())
                .overlay(Capsule().strokeBorder(.primary.opacity(0.10)))
            }
            .buttonStyle(.plain)
            .disabled(!hasTranslation)
            .opacity(hasTranslation ? 0.9 : 0.48)

            Button { showLyricSettings.toggle() } label: {
                Image(systemName: "textformat")
                    .font(.system(size: 12, weight: .medium))
                    .frame(width: 28, height: 28)
                    .background(.primary.opacity(0.05), in: Circle())
                    .overlay(Circle().strokeBorder(.primary.opacity(0.10)))
            }
            .buttonStyle(.plain)
            .help("歌词样式与同步偏移")
            .popover(isPresented: $showLyricSettings) {
                ScrollView { lyricSettingsPage.padding(20) }.frame(width: 380, height: 390)
            }
          }
          .padding(.bottom, 2)
          lyricScroll
        }.onChange(of: lyricLanguage) { store.details.selectLanguage(lyricLanguage) }
    }

    private var lyricScroll: some View {
        let lines = store.details.lines
        let document = store.details.documentID
        let style = LyricRowStyle(centered: centered, mode: displayMode, romanization: lyricRomanization,
                                  words: lyricWords, fontSize: lyricFontSize, reduceMotion: reduceMotion || lowPerformance)
        let canSeek = store.canPlay
        let timingOffset = offset
        let playing = store.zone?.status == "playing" && rendering
        return GeometryReader { viewport in
            ScrollView {
                // Keep line positions stable while retargeting, including seeks outside the viewport.
                VStack(alignment: centered ? .center : .leading, spacing: 16) {
                    if store.details.loading { ProgressView("正在载入歌词").font(.caption) }
                    else if let error = store.details.lyricError {
                        Text(error).font(.callout).foregroundStyle(.secondary)
                        Button("重试歌词") { store.details.retry(store) }
                    } else if lines.isEmpty {
                        VStack(spacing: 8) {
                            Image(systemName: "waveform").font(.title2).foregroundStyle(.tertiary)
                            Text("此刻，让旋律说话").font(.headline).foregroundStyle(.secondary)
                            Text("这首歌还没有歌词。支持本地 LRC、内嵌歌词与音源插件歌词。").font(.caption).foregroundStyle(.tertiary)
                        }
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 60)
                    }
                    ForEach(lines) { line in
                        let isCurrent = activeID == line.id
                        LyricReaderRow(line: line, style: style, isCurrent: isCurrent, canSeek: canSeek,
                                       wordClockRunning: isCurrent && playing, offset: timingOffset, store: store) {
                            following = true
                        }.equatable()
                        .background {
                            if isCurrent {
                                Color.clear
                                    .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(lyricCoordinates)) } action: { frame in
                                        if activeID == line.id && store.details.documentID == document {
                                            scrollAnchor.measure(frame, document: document)
                                        }
                                    }
                            }
                        }
                    }
                }
                .padding(.vertical, lines.isEmpty ? 0 : viewport.size.height * 0.5)
                .padding(.horizontal, 8)
                .coordinateSpace(name: lyricCoordinates)
                .background {
                    LyricScrollBridge(document: document, anchor: scrollAnchor, viewport: viewport.size.height,
                                      following: following && activeID != nil,
                                      animated: !reduceMotion && !lowPerformance && rendering) { following = false }
                }
            }
            .scrollIndicators(.hidden)
            .mask(
                LinearGradient(
                    stops: [
                        .init(color: .clear, location: 0.0),
                        .init(color: .black, location: 0.18),
                        .init(color: .black, location: 0.82),
                        .init(color: .clear, location: 1.0)
                    ],
                    startPoint: .top,
                    endPoint: .bottom
                )
            )
            .onScrollPhaseChange { _, newPhase in
                if newPhase == .interacting || newPhase == .tracking || newPhase == .decelerating {
                    following = false
                }
            }
            .overlay(alignment: .bottom) {
                if !following && lines.contains(where: { $0.time >= 0 }) {
                    Button { following = true } label: {
                        Label("回到当前歌词", systemImage: "location")
                            .font(.system(size: 12, weight: .semibold))
                            .padding(.horizontal, 14).padding(.vertical, 9)
                            .background(.regularMaterial, in: Capsule())
                    }
                    .buttonStyle(.plain)
                    .padding(.bottom, 12)
                }
            }
        }
    }
    private var lyricSettingsPage: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("歌词设置").font(.headline)
            if store.details.document["selection"] != .null {
                let selected = store.details.document["selection"]["source"].text
                let providers = CoreLyricSource.options(store.providerDescriptors)
                ThemePicker("歌词来源", selection: Binding(get: { selected }, set: { next in
                    choose(next.isEmpty ? nil : next)
                })) {
                    Text("使用 Core 默认设置").tag("")
                    Text("跟随当前歌曲音源").tag("@original")
                    ForEach(providers) { source in Text(source.name).tag(source.id) }
                    if !selected.isEmpty && selected != "@original" && !providers.contains(where: { $0.id == selected }) {
                        Text("\(store.sourceName(selected))（暂不可用）").tag(selected)
                    }
                }.disabled(sourceBusy || store.user["role"].text == "external")
                if let reason = store.details.document["fallback_reason"].string {
                    Text(fallbackLabel(reason)).font(.caption).foregroundStyle(.secondary)
                }
                ForEach(Array(store.details.document["match"]["candidates"].array.enumerated()), id: \.offset) { _, choice in
                    Button("\(choice["title"].text) · \(choice["album"].text) · \(timeLabel(choice["duration"].number))") {
                        choose(store.details.document["preferred_source"].string, recording: choice["id"].string)
                    }.buttonStyle(.bordered).disabled(sourceBusy || store.user["role"].text == "external")
                }
                if let source = store.details.document["translation_source"].string {
                    Text("译文 · \(store.sourceName(source))").font(.caption).foregroundStyle(.secondary)
                }
            }
            ThemePicker("歌词显示", selection: Binding(get: { displayMode }, set: { lyricMode = $0; lyricTranslation = $0 != "original" })) {
                Text("原文").tag("original"); Text("双语").tag("bilingual"); Text("译文").tag("translation")
            }.pickerStyle(.segmented)
            Toggle("逐词高亮（音源提供时）", isOn: $lyricWords).toggleStyle(.switch).controlSize(.small)
            Toggle("显示发音", isOn: $lyricRomanization).toggleStyle(.switch).controlSize(.small)
            ThemePicker("翻译版本", selection: $lyricLanguage) {
                Text("默认").tag("")
                ForEach(Array(store.details.document["translations"].array.enumerated()), id: \.offset) { _, item in
                    Text(item["label"].text).tag(item["id"].text)
                }
            }
            ThemePicker("字号", selection: $lyricFontSize) {
                ForEach([18.0, 23, 28, 34], id: \.self) { Text("\(Int($0))").tag($0) }
            }.pickerStyle(.segmented)
            Divider()
            HStack {
                Text("时间轴偏移").font(.caption).foregroundStyle(.secondary)
                Spacer()
                Button("−0.5s") { lyricOffset = max(-30000, lyricOffset - 500) }.buttonStyle(.bordered).controlSize(.small)
                Button(String(format: "%+.1fs", lyricOffset / 1000)) { lyricOffset = 0 }.buttonStyle(.bordered).controlSize(.small).disabled(lyricOffset == 0)
                Button("+0.5s") { lyricOffset = min(30000, lyricOffset + 500) }.buttonStyle(.bordered).controlSize(.small)
                Button("", systemImage: "arrow.clockwise") { store.details.retry(store) }.buttonStyle(.bordered).controlSize(.small).help("重新查询歌词")
            }
        }
        .padding(16)
        .frame(maxWidth: 650, alignment: .leading)
    }
    private var displayMode: String { lyricTranslation ? lyricMode : "original" }
    private func choose(_ source: String?, recording: String? = nil) {
        sourceBusy = true
        Task {
            defer { sourceBusy = false }
            await store.perform { try await store.details.chooseLyric(source: source, recording: recording, store: store) }
        }
    }

    private func fallbackLabel(_ reason: String) -> String {
        switch reason {
        case "ambiguous": "存在多个可能的录音，请选一个版本。"
        case "rate_limited": "首选来源暂时限流。"
        case "unavailable": "首选来源暂不可用。"
        default: "首选来源未找到匹配歌词。"
        }
    }
    private var offset: Double { lyricOffset / 1000 + store.details.document["offset_ms"].number / 1000 }
    private var active: Int? { store.details.active(at: store.presentationClock.reading(store.zone).position - offset) }
}
