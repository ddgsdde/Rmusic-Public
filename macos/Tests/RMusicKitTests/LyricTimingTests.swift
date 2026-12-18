import Foundation
import Testing
@testable import RMusicKit

@Test func enhancedLyricSweepsUntilTheNextWordOrExplicitEnd() throws {
    let line = try #require(parseLyrics("[offset:200]\n[00:01.00]<00:01.00>甲<00:01.50>乙<00:02.25>").first)
    #expect(line.words.map(\.text) == ["甲", "乙"])
    let first = try #require(line.words.first)
    let mark = LyricWordMark(index: 0, time: first.time, duration: first.duration)
    #expect(abs(mark.progress(at: 1.45, reduceMotion: false) - 0.5) < 0.001)
    #expect(abs((line.words.last?.duration ?? 0) - 0.75) < 0.001)
    #expect(parseLyrics("[00:01.00]<00:01.00>甲\n[00:12.00]乙").first?.words.first?.duration == nil)
}

@Test func platformQRCOnlyAttachesToMatchingLyricsAndPreservesRealDurations() throws {
    let input = #"{"text":"[00:01.00]Hello world\n[00:08.00]其他句","word_timing":[{"time":1,"text":"Hello world","words":[{"time":1.2,"duration":0.18,"text":"Hello "},{"time":3.4,"duration":0.7,"text":"world"}]},{"time":8,"text":"不同版本","words":[{"time":8,"duration":2,"text":"不同版本"}]}]}"#
    let document=try JSONDecoder().decode(JSONValue.self,from:Data(input.utf8))
    let lines=try renderLyricDocument(document,language:"")
    #expect(lines[0].words.map(\.text).joined()=="Hello world")
    #expect(lines[0].words.map(\.duration)==[0.18,0.7])
    #expect(lines[1].words.isEmpty)
    #expect(try renderLyricDocument(.object(["text":.string("[00:01.00]Hello world")]),language:"").first?.words.isEmpty == true)
}

@Test func lyricScrollRetargetingKeepsMomentumAndCanReverse() {
    let frame = 1.0 / 60
    var motion = LyricScrollMotion(position: 0, target: 160)
    for _ in 0..<12 { _ = motion.advance(by: frame) }
    let position = motion.position
    let velocity = motion.velocity
    motion.target = 230
    #expect(motion.position == position)
    #expect(motion.velocity == velocity)
    _ = motion.advance(by: frame)
    #expect(abs((motion.position - position) / frame - velocity) < 25)

    motion.target = 20
    for _ in 0..<120 { if motion.advance(by: frame) { break } }
    #expect(motion.position == 20)
    #expect(motion.velocity == 0)
}

@Test func lyricScrollAnchorAccountsForWrappedRowHeight() {
    let short = CGRect(x: 0, y: 300, width: 200, height: 40)
    let wrapped = CGRect(x: 0, y: 300, width: 200, height: 100)
    #expect(LyricScrollMotion.offset(for: short, in: 440) == 140)
    #expect(LyricScrollMotion.offset(for: wrapped, in: 440) == 164)
}

import SwiftUI

@MainActor @Test func lyricSweepKeepsGlyphAlphaStable() throws {
    // With identical ink on both sides of the sweep, even the antialiased
    // edges should stay unchanged as the word progresses.
    func pixels(_ phase: Double) throws -> [UInt8] {
        let label = Text(verbatim: "Waves 海街列车").customAttribute(LyricWordMark(index: 0, time: 0, duration: 1))
        let row = label.textRenderer(LyricWordRenderer(position: phase, accent: .primary, reduceMotion: false))
            .font(.system(size: 31, weight: .semibold)).frame(width: 360, height: 60)
        let renderer = ImageRenderer(content: row)
        renderer.scale = 2
        let image = try #require(renderer.cgImage)
        var bytes = [UInt8](repeating: 0, count: image.width * image.height * 4)
        try bytes.withUnsafeMutableBytes { dst in
            let context = try #require(CGContext(data: dst.baseAddress, width: image.width, height: image.height,
                bitsPerComponent: 8, bytesPerRow: image.width * 4, space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        }
        return stride(from: 3, to: bytes.count, by: 4).map { bytes[$0] }
    }
    let start = try pixels(0)
    #expect(start.contains { $0 > 0 && $0 < 255 })
    for phase in [0.01, 0.5, 1.0] {
        let current = try pixels(phase)
        let peak = zip(start,current).map { abs(Int($0.0)-Int($0.1)) }.max() ?? 0
        #expect(peak <= 2)
    }
}

@MainActor @Test func lyricTimeIndexHonorsDuplicateTimesAndUntimedText() {
    let model = PlaybackDetails()
    model.lines = [-1.0, 0, 1, 1, 4].enumerated().map { LyricLine(id: $0.offset, time: $0.element, text: "line", translation: nil) }
    #expect(model.active(at: -0.5) == nil)
    #expect(model.active(at: 1) == 3)
    #expect(model.active(at: 5) == 4)
}

@MainActor @Test func lyricBlankBoundaryReleasesAnOverextendedFinalWord() throws {
    let input = #"{"text":"[00:57.174]one two three\n[02:24.220]next","translation":"[00:57.17]甲\n[00:58.86]\n[02:24.22]乙","word_timing":[{"time":57.174,"text":"one two three","words":[{"time":57.174,"duration":0.21,"text":"one "},{"time":57.384,"duration":0.39,"text":"two "},{"time":57.774,"duration":86.446,"text":"three"}]}]}"#
    let document = try JSONDecoder().decode(JSONValue.self, from: Data(input.utf8))
    let model = PlaybackDetails()
    model.lines = try renderLyricDocument(document, language: "")
    let word = try #require(model.lines.first?.words.last)
    #expect(abs((word.duration ?? 0) - 1.086) < 0.001)
    #expect(model.active(at: 58.8) == model.lines.first?.id)
    #expect(model.active(at: 90) != model.lines.first?.id)
    #expect(model.active(at: 144.22) == model.lines.last?.id)
    #expect(model.active(at: 57.8) == model.lines.first?.id)
}

@Test func lyricGapUsesRealWordEndsAndKeepsLongNotesWithoutClearCues() throws {
    let input = #"{"text":"[00:01.00]A\n[00:21.00]B","word_timing":[{"time":1,"text":"A","words":[{"time":1,"duration":20,"text":"A"}]},{"time":21,"text":"B","words":[{"time":21,"duration":3,"text":"B"}]}]}"#
    let document = try JSONDecoder().decode(JSONValue.self, from: Data(input.utf8))
    let rows = try renderLyricDocument(document, language: "", trackDuration: 70)
    #expect(rows.count == 3)
    #expect(rows.first?.words.first?.duration == 20)
    #expect(rows.last?.time == 24)
    #expect(rows.last?.gap == .outro)
    let short = try renderLyricDocument(document, language: "", trackDuration: 28)
    #expect(short.count == 2)
}
