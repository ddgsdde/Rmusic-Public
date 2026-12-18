import Foundation
import Testing
@testable import RMusicKit

private func embeddedFixture() throws -> (Zone, JSONValue) {
    let zone = try JSONDecoder().decode(Zone.self, from: Data(#"""
    {"id":"z","endpoint_id":"s3","name":"Speaker","status":"playing","position":100,"volume":0.5,"muted":false,"queue":[],"queue_index":0,"playback_id":"p",
     "track":{"id":"t","title":"Music","artist":"","album":"","duration":210,"format":"flac","sample_rate":96000,"bit_depth":24}}
    """#.utf8))
    let now = Int(Date.now.timeIntervalSince1970 * 1000)
    let endpoint = try JSONDecoder().decode(JSONValue.self, from: Data(#"""
    {"id":"s3","kind":"embedded","name":"Speaker","online":true,"capabilities":{"embedded_pcm_v1":{}},
     "output_config":{"volume_control":"device"},"device_volume":{"supported":true,"display_unit":"step","step_index":18,"step_count":61,"gain_db":-42},
     "device_telemetry":{"reported_at_ms":\#(now),"output_rate_hz":44100,"output_bits":16,"slot_bits":32,"channels":2,"buffer_ms":2972,"underruns":0,"model":"MusicPower ESP32-S3"}}
    """#.utf8))
    return (zone, endpoint)
}

@Test func embeddedSignalUsesActualOutputAndSeparatesSlotsFromPrecision() throws {
    let (zone, endpoint) = try embeddedFixture()
    let report = SignalPresentation(zone: zone, endpoint: endpoint, info: .null)
    #expect(SignalPresentation.outputLabel(zone: zone, endpoint: endpoint, measured: nil) == "44.1 kHz")
    #expect(report.hasReport)
    #expect(report.formats["输出"] == "16 bit / 44.1 kHz")
    #expect(report.stages.contains { $0.name == "传输" && $0.status.contains("PCM") })
    #expect(report.stages.contains { $0.detail.contains("32 bit") && $0.detail.contains("时隙") })
    #expect(report.stages.contains { $0.detail.contains("18 / 60") })
    #expect(!report.stages.contains { $0.status == "系统混音" || $0.status == "独占输出" })
    #expect(report.rating == "强化")
    #expect(!report.integrity.contains("符合条件"))
}

@Test func embeddedSignalRejectsStaleIdleAndUnrelatedOutput() throws {
    var (zone, endpoint) = try embeddedFixture()
    func check(_ e: JSONValue) {
        #expect(!SignalPresentation(zone: zone, endpoint: e, info: .null).hasReport)
        #expect(SignalPresentation.outputLabel(zone: zone, endpoint: e, measured: nil) == "音源 96 kHz")
    }
    for (key, value) in ["online": JSONValue.bool(false), "id": .string("other"), "kind": .string("browser"), "device_telemetry": .null] {
        var obj = endpoint.object
        obj[key] = value
        if key == "kind" { obj["capabilities"] = .null }
        check(.object(obj))
    }
    zone.status = "paused"
    check(endpoint)
    zone.status = "playing"
    var stale = endpoint["device_telemetry"].object
    stale["reported_at_ms"] = .number(Date.now.timeIntervalSince1970 * 1000 - 90_000)
    var obj = endpoint.object
    obj["device_telemetry"] = .object(stale)
    endpoint = .object(obj)
    check(endpoint)
}

@Test @MainActor func embeddedSignalAcceptsNewSnapshotsAndClearsIdleFields() throws {
    let (zone, endpoint) = try embeddedFixture()
    let store = MusicStore(bridgeOnly: true)
    store.zones = [zone]
    store.selectedZoneID = zone.id
    store.signalEndpoint = endpoint
    let stamp = endpoint["device_telemetry"]["reported_at_ms"].number
    func push(_ id: String, _ state: [String:JSONValue]) {
        store.handleCoreEvent(.object(["type": .string("device_telemetry"), "data": .object([
            "endpoint_id": .string(id), "state": .object(state)
        ])]))
    }
    let fresh: [String:JSONValue] = ["reported_at_ms": .number(stamp + 50), "output_rate_hz": .number(48000)]
    push("other", fresh)
    #expect(store.outputRateLabel == "44.1 kHz")
    push("s3", fresh)
    #expect(store.outputRateLabel == "48 kHz")
    #expect(store.signalEndpoint["device_telemetry"]["slot_bits"] == .null)
    push("s3", endpoint["device_telemetry"].object)
    #expect(store.outputRateLabel == "48 kHz")
    var volume = endpoint["device_volume"].object
    volume["display_unit"] = .string("db")
    store.acceptDeviceVolume(.object(volume), endpoint: "s3")
    let report = SignalPresentation(zone: zone, endpoint: store.signalEndpoint, info: .null)
    #expect(report.stages.contains { $0.detail == "-42 dB" })
    push("s3", ["reported_at_ms": .number(stamp + 60), "buffer_ms": .number(0)])
    #expect(store.outputRateLabel == "音源 96 kHz")
}

@Test func embeddedSignalGradesVerifiedPCMAndNamesProcessing() throws {
    var (zone, endpoint) = try embeddedFixture()
    zone.track = try JSONDecoder().decode(Track.self, from: Data(#"""
    {"id":"t","title":"Music","artist":"","album":"","duration":210,"source":"online","format":"unknown","sample_rate":0,"bit_depth":0,
     "provider_data":{"source_audio":{"verified":true,"format":"m4a","quality":"alac-lossless","sample_rate":44100,"bit_depth":16,"channels":2}}}
    """#.utf8))
    func report() -> SignalPresentation { SignalPresentation(zone: zone, endpoint: endpoint, info: .null) }
    #expect(report().rating == "无损")
    #expect(report().integrity == "符合 Bit Perfect 条件")
    zone.dsp = .object(["enabled": .bool(true)])
    #expect(report().rating == "强化")
    zone.dsp = nil
    zone.transitions = .object(["fade_in_ms": .number(100)])
    #expect(report().rating == "强化")
    zone.transitions = nil
    var e = endpoint.object
    e["output_config"] = .object(["volume_control": .string("software")])
    endpoint = .object(e)
    #expect(report().rating == "强化")
    zone.volume = 1
    var state = endpoint["device_telemetry"].object
    state["underruns"] = .number(1)
    e["device_telemetry"] = .object(state)
    endpoint = .object(e)
    #expect(report().rating == "待确认")
    zone.track?.provider_data = .object(["source_audio": .object(["verified": .bool(true), "format": .string("aac")])])
    #expect(report().rating == "有损")
}
