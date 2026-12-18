import Foundation

extension JSONValue {
    var isEmbeddedOutput: Bool {
        self["kind"].string == "embedded" || self["capabilities"]["embedded_pcm_v1"] != .null
    }

    var hardwareLevel: String? {
        let count = self["step_count"].integer
        let index = self["step_index"].integer
        if self["display_unit"].string == "db", case .number(let gain) = self["gain_db"], gain.isFinite {
            return "\(gain.formatted()) dB"
        }
        if count >= 2, case .number = self["step_index"], (0..<count).contains(index) {
            return "\(index) / \(count - 1) 档"
        }
        return nil
    }
}

/// Core timestamps telemetry independently of track-bound signal_path reports.
/// Never promote a device snapshot to proof of the wire format or DAC integrity.
struct EmbeddedOutput {
    let snapshot: JSONValue
    let rate: Int
    let bits: Int
    init?(zone: Zone?, endpoint: JSONValue) {
        guard let zone, zone.track != nil, zone.status == "playing",
              endpoint["id"].string == zone.endpoint_id, endpoint["online"].boolean,
              endpoint.isEmbeddedOutput else { return nil }
        let state = endpoint["device_telemetry"]
        let stamp = state["reported_at_ms"].number
        let age = Date.now.timeIntervalSince1970 * 1000 - stamp
        // The firmware reports changes immediately and refreshes every 15–30 s.
        guard (-5000...45000).contains(age), (8000...768000).contains(state["output_rate_hz"].integer) else { return nil }
        if let update = zone.updated_at?.number, update > 0, stamp < update - zone.position * 1000 { return nil }
        snapshot = state
        rate = state["output_rate_hz"].integer
        bits = (1...32).contains(state["output_bits"].integer) ? state["output_bits"].integer : 0
    }

    var diagnostics: [String] {
        var items = [String]()
        if case .number = snapshot["buffer_ms"] { items.append("缓冲 \(snapshot["buffer_ms"].integer) ms") }
        if case .number = snapshot["wifi_rssi_dbm"] { items.append("Wi-Fi \(snapshot["wifi_rssi_dbm"].integer) dBm") }
        if case .number = snapshot["underruns"] { items.append("设备报告欠载 \(snapshot["underruns"].integer) 次") }
        return items
    }
}
