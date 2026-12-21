import Foundation
import Testing
@testable import RMusicKit

@Test @MainActor func volumeDragKeepsOnlyTheNewestPendingValueAndReleasesItsDraft() async throws {
    let state = VolumeControlState()
    let gate = AsyncStream<Void>.makeStream()
    var sent: [Double] = []
    state.editing = true
    state.submit(0.1) { value in
        sent.append(value)
        if sent.count == 1 { for await _ in gate.stream { break } }
    }
    while sent.isEmpty { await Task.yield() }
    for value in [0.2, 0.3, 0.4, 0.9] { state.submit(value) { _ in Issue.record("A second writer was created") } }
    state.finishEditing(); gate.continuation.yield(()); gate.continuation.finish()
    for _ in 0..<100 { if !state.writing { break }; try await Task.sleep(for: .milliseconds(5)) }
    #expect(sent == [0.1, 0.9]); #expect(!state.writing && state.draft == nil)
    state.submit(.nan) { _ in Issue.record("Invalid volume sent") }
    #expect(!state.writing)
    state.reset()
}

@Test func volumeGroupReadsHardwareUnitsAndDisablesFixedOutputs() throws {
    let raw:JSONValue = .object(["zone_id":.string("a"),"name":.string("音箱"),"online":.bool(true),"volume":.number(0.35),"muted":.bool(false),"volume_control":.string("device"),"device_volume":.object(["step_count":.number(61),"step_index":.number(21)])])
    let row = try raw.decode(GroupVolumeMember.self)
    #expect(row.level(nil) == "21 / 60 档")
    #expect(row.level(0.5) == "30 / 60 档")
    var values = raw.object
    values["device_volume"] = .object(["display_unit":.string("db"),"gain_db":.number(-39)])
    let gain = try JSONValue.object(values).decode(GroupVolumeMember.self)
    #expect(gain.level(nil).hasSuffix(" dB"))
    values["volume_control"] = .string("fixed")
    let fixed = try JSONValue.object(values).decode(GroupVolumeMember.self)
    #expect(!fixed.canSet && !fixed.canMute)
}
