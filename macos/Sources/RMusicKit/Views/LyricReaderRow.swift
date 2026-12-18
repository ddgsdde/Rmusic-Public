import SwiftUI

struct LyricRowStyle: Equatable {
    let centered: Bool
    let mode: String
    let romanization: Bool
    let words: Bool
    let fontSize: Double
    let reduceMotion: Bool
}

struct LyricReaderRow: View, Equatable {
    let line: LyricLine
    let style: LyricRowStyle
    let isCurrent: Bool
    let canSeek: Bool
    let wordClockRunning: Bool
    let offset: Double
    let store: MusicStore
    let resumeFollowing: () -> Void

    nonisolated static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.line == rhs.line && lhs.style == rhs.style && lhs.isCurrent == rhs.isCurrent
            && lhs.canSeek == rhs.canSeek && lhs.wordClockRunning == rhs.wordClockRunning
            && lhs.offset == rhs.offset && lhs.store === rhs.store
    }

    var body: some View {
        if let gap = line.gap {
            HStack(spacing: 8) {
                Image(systemName: "music.note")
                if isCurrent {
                    TimelineView(.animation(minimumInterval: 0.5, paused: !wordClockRunning)) { _ in
                        let position = store.presentationClock.reading(store.zone, observeReports: !wordClockRunning).position
                        switch gap {
                        case .interlude(let until):
                            Text("下一句  \(timeLabel(ceil(until + offset - position)))")
                        case .outro:
                            Text("尾奏  \(timeLabel(ceil((store.zone?.track?.duration ?? 0) - position)))")
                        }
                    }
                }
            }
            .font(.system(size: style.fontSize * 0.65, weight: .medium).monospacedDigit())
            .foregroundStyle(isCurrent ? MusicStyle.accent : Color.secondary.opacity(0.55))
            .frame(maxWidth: .infinity, alignment: style.centered ? .center : .leading)
            .accessibilityHidden(!isCurrent)
        } else {
            lyricButton
        }
    }

    private var lyricButton: some View {
        Button {
            resumeFollowing()
            Task { await store.transport("seek", body: ["position": .number(max(0, line.time + offset))]) }
        } label: {
            VStack(alignment: style.centered ? .center : .leading, spacing: 4) {
                caption
                    .font(.system(size: style.fontSize, weight: .semibold))
                    .lineSpacing(4)
                if style.mode == "bilingual", let translation = line.translation {
                    Text(verbatim: translation).font(.system(size: style.fontSize * 0.63)).lineSpacing(3)
                }
                if style.romanization, let romanization = line.romanization {
                    Text(verbatim: romanization).font(.system(size: 12)).foregroundStyle(.secondary)
                }
            }
            .multilineTextAlignment(style.centered ? .center : .leading)
            .foregroundStyle(Color.primary)
            .opacity(isCurrent ? 1 : 0.42)
            .animation(style.reduceMotion ? nil : .timingCurve(0.25, 0.1, 0.25, 1, duration: 0.4), value: isCurrent)
            .frame(maxWidth: .infinity, alignment: style.centered ? .center : .leading)
        }
        .buttonStyle(.plain)
        .disabled(line.time < 0 || !canSeek)
    }

    @ViewBuilder private var caption: some View {
        if style.mode == "translation", let translation = line.translation {
            Text(verbatim: translation)
        } else if style.words && !line.words.isEmpty {
            let text = line.words.enumerated().reduce(Text(verbatim: "")) { result, item in
                let word = Text(verbatim: item.element.text).customAttribute(LyricWordMark(
                    index: item.offset, time: item.element.time, duration: item.element.duration
                ))
                return Text("\(result)\(word)")
            }
            if isCurrent {
                TimelineView(.animation(minimumInterval: style.reduceMotion ? 1.0 / 12 : 1.0 / 30, paused: !wordClockRunning)) { _ in
                    text.textRenderer(LyricWordRenderer(position: store.presentationClock.reading(store.zone).position - offset,
                                                        accent: Color.primary.mix(with: MusicStyle.accent, by: 0.62), reduceMotion: style.reduceMotion))
                }.transition(.identity)
            } else {
                text.transition(.identity)
            }
        } else {
            Text(verbatim: line.text.isEmpty ? "♪" : line.text)
        }
    }
}

struct LyricWordMark: TextAttribute {
    let index: Int
    let time: Double
    let duration: Double?

    func progress(at position: Double, reduceMotion: Bool) -> Double {
        guard position.isFinite, time.isFinite, position >= time else { return 0 }
        let duration = duration.flatMap { $0.isFinite && $0 > 0 ? $0 : nil }
        if reduceMotion { return duration.map { min(1, (position - time) / $0) } ?? 1 }
        return min(1, (position - time) / max(0.09, duration ?? 0.09))
    }
}

/// Sweep color across the existing glyphs without laying out separate word views.
struct LyricWordRenderer: TextRenderer {
    let position: Double
    let accent: Color
    let reduceMotion: Bool

    func draw(layout: Text.Layout, in context: inout GraphicsContext) {
        var widths: [Int: CGFloat] = [:]
        for line in layout {
            for run in line {
                if let mark = run[LyricWordMark.self] {
                    widths[mark.index, default: 0] += run.typographicBounds.width
                }
            }
        }
        var consumed: [Int: CGFloat] = [:]
        for line in layout {
            let bounds = line.typographicBounds.rect.insetBy(dx: -10, dy: -10)
            var stops: [Gradient.Stop] = []
            // Build one horizontal ramp per wrapped line, including runs of a
            // split word. Both the unlit and lit text use the same glyph mask.
            func location(_ x: CGFloat) -> CGFloat {
                max(0, min(1, (x - bounds.minX) / bounds.width))
            }
            for run in line {
                let rect = run.typographicBounds.rect
                guard let mark = run[LyricWordMark.self], let width = widths[mark.index], width > 0 else {
                    stops.append(.init(color: .primary, location: location(rect.minX)))
                    continue
                }
                let offset = consumed[mark.index, default: 0]
                consumed[mark.index] = offset + rect.width
                let progress = mark.progress(at: position, reduceMotion: reduceMotion)
                let feather = min(12, max(3, width * 0.25))
                let edge = rect.minX + (width + feather) * progress - offset
                if edge <= rect.minX || edge >= rect.maxX + feather {
                    stops.append(.init(color: edge <= rect.minX ? .primary : accent, location: location(rect.minX)))
                    stops.append(.init(color: edge <= rect.minX ? .primary : accent, location: location(rect.maxX)))
                } else {
                    let start = max(edge - feather, rect.minX)
                    let end = min(edge, rect.maxX)
                    stops.append(.init(color: Color.primary.mix(with: accent, by: (edge - start) / feather), location: location(start)))
                    stops.append(.init(color: Color.primary.mix(with: accent, by: (edge - end) / feather), location: location(end)))
                }
            }
            guard !stops.isEmpty else { continue }
            let ramp = Gradient(stops: stops.sorted { $0.location < $1.location })
            context.drawLayer { layer in
                for run in line { layer.draw(run) }
                layer.blendMode = .sourceIn
                layer.fill(Path(bounds), with: .linearGradient(ramp,
                    startPoint: CGPoint(x: bounds.minX, y: bounds.midY),
                    endPoint: CGPoint(x: bounds.maxX, y: bounds.midY)))
            }
        }
    }
}
