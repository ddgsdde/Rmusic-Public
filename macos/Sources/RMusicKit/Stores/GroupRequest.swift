import Foundation

/// Timeout retries must repeat the same request, rather than create another playback action.
struct GroupRequest: Codable {
  let path: String
  let body: JSONValue
  init(path: String, fields: [String: JSONValue]) {
    self.path = path
    body = .object(fields.merging(["request_id": .string(UUID().uuidString)]) { _, new in new })
  }
  var requestID: String { body["request_id"].text }
  var valid: Bool {
    guard UUID(uuidString: requestID) != nil else { return false }
    if path == "/sync/starts" { return true }
    let parts = path.split(separator: "/")
    return parts.count == 4 && parts[0] == "sync" && parts[1] == "starts"
      && UUID(uuidString: String(parts[2])) != nil
      && ["control", "cancel", "recovery", "rate"].contains(String(parts[3]))
  }
  static func eligible(_ endpoint: JSONValue) -> Bool {
    guard endpoint["online"].boolean else { return false }
    let protocolInfo = endpoint["bridge_protocol"]
    return protocolInfo["major"] == .number(1) && protocolInfo["negotiated"].boolean
      && ["media_pull", "pcm_pull"].contains(protocolInfo["transport"].text) && protocolInfo["group"].boolean
  }
}
