import Foundation

struct SignalStage: Identifiable {
    let name: String
    let icon: String
    let status: String
    let detail: String
    let processed: Bool
    var id: String { name }
}

/// A report belongs to both a track and a playback instance; stale reports never describe a new song.
struct SignalPresentation {
    let stages: [SignalStage]
    let processing: [String]
    let hasReport: Bool
    let resolution: String
    let sourceLabel: String
    let rating: String
    let integrity: String
    let formats: [String:String]
    init(zone: Zone?, endpoint: JSONValue, info: JSONValue) {
        let track = zone?.track
        let playback = endpoint["playback"]
        let matches = track != nil && (endpoint["id"].string == nil || endpoint["id"].string == zone?.endpoint_id) && playback["track_id"].string == track?.id &&
            (zone?.playback_id == nil || playback["core_playback_id"].string == zone?.playback_id)
        let path = matches ? playback["signal_path"] : .null
        let live = info["track_id"].string == track?.id ? info : .null
        let saved = track?.provider_data?["source_audio"] ?? .null
        let source = endpoint.isEmbeddedOutput && saved["verified"].boolean &&
            (!live["verified"].boolean || live["sample_rate"].integer == 0) ? saved : live
        let format = path["source"]["format"].string ?? source["format"].string ?? track?.format ?? ""
        sourceLabel = format.isEmpty || format.lowercased() == "unknown" ? "格式未知" : format.uppercased()
        let rate = path["source"]["sample_rate"].integer > 0 ? path["source"]["sample_rate"].integer : source["sample_rate"].integer > 0 ? source["sample_rate"].integer : track?.sample_rate ?? 0
        let bits = path["source"]["bit_depth"].integer > 0 ? path["source"]["bit_depth"].integer : source["bit_depth"].integer > 0 ? source["bit_depth"].integer : track?.bit_depth ?? 0
        let lossy = ["mp3", "aac", "ogg", "opus", "vorbis"].contains(format.lowercased()) ||
            (format.lowercased() == "m4a" && source["verified"].boolean && bits == 0)
        func spec(_ hz: Int, _ depth: Int) -> String {
            let freq = hz == 0 ? "采样率未知" : hz > 1_000_000 ? "\(Double(hz)/1_000_000) MHz" : "\((Double(hz)/1000).formatted()) kHz"
            return (depth > 0 ? "\(depth) bit" : "位深未知") + " / " + freq
        }
        if path["sample_rate"].integer == 0, let device = EmbeddedOutput(zone: zone, endpoint: endpoint) {
            let state = device.snapshot
            let settings = PlaybackSettingsDraft(zone)
            let rateChanged = rate > 0 && rate != device.rate
            let depthChanged = bits > 0 && device.bits > 0 && bits != device.bits
            let inputChannels = source["channels"].integer > 0 ? source["channels"].integer : track?.channels ?? 0
            let outputChannels = state["channels"].integer
            let channelsChanged = inputChannels > 0 && outputChannels > 0 && inputChannels != outputChannels
            let mode = endpoint["output_config"]["volume_control"].text
            let software = mode == "software" && (zone?.muted == true || zone?.volume != 1)
            let muted = mode == "device" && endpoint["device_volume"]["muted"].boolean
            let fades = settings.fadeIn > 0 || settings.fadeOut > 0
            let codec = format.lowercased()
            let quality = (source["quality"].string ?? "").lowercased()
            let alac = codec == "m4a" && (quality.contains("alac") ||
                (saved["quality"].text.lowercased().contains("alac") && saved["sample_rate"].integer == rate && saved["bit_depth"].integer == bits))
            let lossless = ["flac","alac","wav","aif","aiff","pcm"].contains(codec) || alac
            hasReport = true
            processing = device.diagnostics
            resolution = Self.resolution(path: .object(["sample_rate": .number(Double(device.rate)), "bit_depth": .number(Double(device.bits))]), sourceFormat: format, rate: rate, bits: bits)
            let changes = [(settings.enabled,"DSP"), (fades,"淡入淡出"), (software,"软件音量"),
                           (muted,"静音"), (rateChanged,"重采样"), (depthChanged,"位深转换"), (channelsChanged,"声道转换")]
                .compactMap { $0.0 ? $0.1 : nil }
            if lossy || quality.contains("aac") {
                rating = "有损"; integrity = "有损音源"
            } else if !changes.isEmpty {
                rating = "强化"; integrity = changes.joined(separator: " · ")
            } else if state["underruns"].integer > 0 {
                rating = "待确认"; integrity = "设备报告欠载"
            } else if !lossless || !(source["verified"].boolean || track?.source == "local") {
                rating = "待确认"; integrity = "等待无损音源确认"
            } else if rate <= 0 || bits <= 0 || device.bits <= 0 || inputChannels <= 0 || outputChannels <= 0 {
                rating = "待确认"; integrity = "缺少采样率、位深或声道信息"
            } else if endpoint["capabilities"]["embedded_pcm_v1"] == .null || !["device","fixed","software"].contains(mode) || zone?.playback_id?.isEmpty != false {
                rating = "待确认"; integrity = "等待播放链路信息"
            } else {
                rating = "无损"; integrity = "符合 Bit Perfect 条件"
            }
            var chain = [SignalStage(name: "音源", icon: "opticaldisc", status: sourceLabel, detail: Self.format(format, rate, bits), processed: lossy)]
            let specs = ["音源": spec(rate, bits), "输出": spec(device.rate, device.bits)]
            if endpoint["capabilities"]["embedded_pcm_v1"] != .null {
                var decode = ["PCM 解码"]
                if settings.enabled { decode.append("DSP 已启用") }
                if settings.fadeIn > 0 || settings.fadeOut > 0 { decode.append("已配置淡入淡出") }
                chain.append(SignalStage(name: "解码", icon: "waveform", status: "Core", detail: decode.joined(separator: " · "), processed: decode.count > 1))
                chain.append(SignalStage(name: "传输", icon: "network", status: "HTTP PCM", detail: "Core → \(state["model"].string ?? endpoint["name"].text)", processed: false))
            }
            if rateChanged || depthChanged || channelsChanged {
                chain.append(SignalStage(name: "格式变化", icon: "arrow.triangle.2.circlepath", status: "音源 → 输出", detail: "\(spec(rate, bits)) → \(spec(device.rate, device.bits))", processed: true))
            }
            let volume = endpoint["device_volume"]
            if endpoint["output_config"]["volume_control"].string == "device", let level = volume.hardwareLevel {
                chain.append(SignalStage(name: "设备音量", icon: "speaker.wave.2", status: volume["muted"].boolean ? "静音" : "硬件", detail: level, processed: false))
            } else if software {
                chain.append(SignalStage(name: "软件音量", icon: "speaker.wave.2", status: "已应用", detail: zone?.muted == true ? "静音" : "\(((zone?.volume ?? 1) * 100).formatted())%", processed: true))
            }
            var output = [state["model"].string ?? endpoint["name"].text]
            if state["channels"].integer > 0 { output.append("\(state["channels"].integer) 声道") }
            if state["slot_bits"].integer > 0 { output.append("\(state["slot_bits"].integer) bit 时隙") }
            chain.append(SignalStage(name: "输出", icon: "hifispeaker", status: "设备实报", detail: output.joined(separator: " · "), processed: false))
            stages = chain
            formats = specs
            return
        }
        hasReport = path["sample_rate"].integer > 0
        processing = hasReport ? path["processing"].array.map(\.text) : []
        resolution = Self.resolution(path: path, sourceFormat: format, rate: rate, bits: bits)
        let remote = processing.first { $0.hasPrefix("Remote FLAC transport:") || $0.hasPrefix("Core FLAC transport:") }
        let coreStream = processing.first { $0.hasPrefix("Core stream conversion:") }
        let nativeCore = processing.first { $0.hasPrefix("Core PCM conversion:") }
        let pcm = processing.contains("Core PCM f32le"), aac = processing.contains("WebCodecs AAC decode")
        var nodes = [SignalStage(name: "音源", icon: "opticaldisc", status: lossy ? "有损音源" : source["verified"].boolean ? "已校验" : "待校验", detail: Self.format(format, rate, bits), processed: lossy),
                     SignalStage(name: "传输", icon: "network", status: remote != nil ? "FLAC 无损编码" : aac ? "有损转换" : (pcm || nativeCore != nil) ? "Core 转换" : hasReport ? "原格式" : "待报告", detail: remote.map { ($0.components(separatedBy: ";").first ?? $0).replacingOccurrences(of: "Remote FLAC transport:", with: "HTTPS FLAC：") } ?? nativeCore ?? (aac ? "AAC → PCM" : pcm ? "Core PCM f32le" : hasReport ? "Core → 播放端" : "等待本次播放报告"), processed: pcm || aac || nativeCore != nil)]
        if let coreStream { nodes.append(SignalStage(name: "Core 格式转换", icon: "arrow.trianglehead.2.clockwise.rotate.90", status: format == "dsf" || format == "dff" ? "DSD → PCM" : "已应用", detail: coreStream.replacingOccurrences(of: "Core stream conversion:", with: "Core："), processed: true)) }
        let dsd = processing.first { $0.hasPrefix("DSD PCM decode") }
        nodes.append(SignalStage(name: "解码", icon: "waveform", status: dsd != nil ? "DSD → PCM" : hasReport ? "已报告" : "等待播放端", detail: dsd.map { value in
            value.replacingOccurrences(of: "DSD PCM decode (device):", with: "播放端解码：").replacingOccurrences(of: "DSD PCM decode (core):", with: "Core 解码：")
        } ?? processing.first { $0.localizedCaseInsensitiveContains("decode") || $0.contains("解码") } ?? (hasReport ? "PCM 解码" : "尚无本次播放报告"), processed: dsd != nil || pcm || aac))
        if let conversion = processing.first(where: { $0.hasPrefix("FFmpeg rate conversion") || $0.hasPrefix("FFmpeg channel conversion") }) {
            nodes.append(SignalStage(name: "播放端转换", icon: "arrow.trianglehead.2.clockwise.rotate.90", status: "已应用", detail: conversion.replacingOccurrences(of: "FFmpeg rate conversion", with: "采样率").replacingOccurrences(of: "FFmpeg channel conversion", with: "声道"), processed: true))
        }
        let settings = PlaybackSettingsDraft(zone)
        let portable = zone?.id.hasPrefix("travel-") == true
        let coreDSP = processing.contains { $0.hasPrefix("Core DSP") }
        let clientDSP = processing.contains { $0.hasPrefix("DSP f64") || $0 == "Shared DSP f64" }
        let processor = coreDSP ? "Core" : "播放设备"
        if !portable && settings.enabled && (coreDSP || clientDSP) {
            let processingRate = Double(path["sample_rate"].integer)
            let bands = settings.allEQ.filter { !$0.bypass }.flatMap(\.bands).filter {
                $0.enabled && $0.frequency < processingRate / 2 && (!$0.kind.hasGain || $0.gain != 0)
            }.count
            if bands > 0 {
                nodes.append(SignalStage(name: "参数均衡", icon: "slider.horizontal.3", status: "已应用", detail: "\(processor) · \(bands) 个有效频段", processed: true))
            }
            if settings.preamp != 0 || settings.balance != 0 {
                let gain = settings.preamp == 0 ? nil : "前级 \(settings.preamp.formatted()) dB"
                let balance = settings.balance == 0 ? nil : "\(settings.balance < 0 ? "左" : "右")声道 \((abs(settings.balance) * 100).formatted())%"
                nodes.append(SignalStage(name: "增益与余量", icon: "gauge.with.dots.needle.50percent", status: "已应用", detail: [processor, gain, balance].compactMap { $0 }.joined(separator: " · "), processed: true))
            }
        }
        if (settings.enabled || portable) && settings.normalize && (coreDSP || clientDSP) {
            let coreConfirmed = processing.contains("Core loudness applied")
            let reportedApplied = playback["meter"]["normalization_applied"].boolean || coreConfirmed
            let pending = !reportedApplied && track?.integrated_lufs == nil
            let target = "目标 \(settings.target.formatted()) LUFS"
            let measured = track?.integrated_lufs.map { "实测 \($0.formatted(.number.precision(.fractionLength(1)))) LUFS" }
            let detail = [processor, target, pending ? nil : measured].compactMap { $0 }.joined(separator: " · ")
            let applied = reportedApplied || clientDSP && !processing.contains("Normalization pending measured LUFS") && !pending
            nodes.append(SignalStage(name: "响度均衡", icon: "speaker.wave.3", status: pending ? "待分析" : applied ? "已应用" : "已分析", detail: detail, processed: applied))
        }
        if (settings.fadeIn > 0 || settings.fadeOut > 0) && (coreDSP || processing.contains("Fade envelope") || processing.contains("Shared fade envelope")) {
            let head = settings.fadeIn > 0 ? "曲首 \(settings.fadeIn) ms" : nil
            let tail = settings.fadeOut > 0 ? "曲尾 \(settings.fadeOut) ms" : nil
            nodes.append(SignalStage(name: "淡入淡出", icon: "waveform.path", status: "已应用", detail: [processor, head, tail].compactMap { $0 }.joined(separator: " · "), processed: true))
        }
        nodes.append(SignalStage(name: "输出", icon: "hifispeaker", status: hasReport ? path["exclusive"].boolean ? "独占输出" : "系统混音" : "待报告", detail: hasReport ? "\(path["output"].string ?? endpoint["name"].text)\n\(Self.format("驱动 PCM 有效精度", path["sample_rate"].integer, path["bit_depth"].integer)) · \(path["channels"].integer) 声道" : zone?.name ?? "选择声音设备", processed: false))
        let codec = path["sample_type"].text
        let raw = ["dsd_native", "dsd_dop"].contains(codec)
        let encoded = processing.contains { $0.hasPrefix("Core Opus transport:") || $0.hasPrefix("AAC ") || $0.contains("WebCodecs AAC") }
        let software = processing.contains("Software volume") ||
            (!["fixed","device"].contains(endpoint["output_config"]["volume_control"].text) &&
             (zone?.muted == true || (zone?.volume ?? 1) != 1))
        if hasReport && software {
            nodes.insert(SignalStage(name: "软件音量", icon: "speaker.wave.2", status: "已应用",
                detail: zone?.muted == true ? "静音" : "\(Int(((zone?.volume ?? 1) * 100).rounded()))%", processed: true), at: nodes.count - 1)
        }
        if let transport = processing.first(where: { $0.hasPrefix("Core Opus transport:") || $0.hasPrefix("AAC ") }) {
            nodes[1] = SignalStage(name: "传输", icon: "network", status: "有损转码", detail: String(transport.prefix(60)), processed: true)
        }
        if raw, let decode = nodes.firstIndex(where: { $0.name == "解码" }) {
            nodes[decode] = SignalStage(name: "封装", icon: "waveform", status: codec == "dsd_dop" ? "DoP" : "原生 DSD", detail: "DSD 原始比特", processed: false)
        }
        if let index = nodes.firstIndex(where: { $0.name == "Core 格式转换" }) {
            nodes.swapAt(1,index)
        }
        let outputRate = path["sample_rate"].integer
        let outputBits = path["bit_depth"].integer
        let clock = codec == "dsd_dop" ? outputRate * 16 : outputRate
        let transport = path["transport_format"]
        let parsed = (nativeCore ?? remote ?? "").firstMatch(of: /(\d+) Hz \/ (\d+) bit/)
        let wireRate = Int(parsed?.1 ?? "") ?? transport["sample_rate"].integer
        let wireBits = Int(parsed?.2 ?? "") ?? transport["bit_depth"].integer
        let known = ["flac","alac","wav","aiff","dsf","dff","dsd"].contains(format.lowercased()) ||
            (format.lowercased() == "m4a" && source["verified"].boolean && bits > 0)
        let reduced = !raw && ((bits > 0 && ((outputBits > 0 && outputBits < bits) || (wireBits > 0 && wireBits < bits))) ||
                    (wireRate > 0 && rate > 0 && wireRate != rate))
        let modified = reduced || coreDSP || clientDSP || (rate > 0 && clock != rate) ||
            nodes.contains { $0.processed } || processing.contains { value in
                ["Adaptive PCM","Shared fade envelope","Fade envelope","Device route precision","Core loudness applied","FFmpeg channel conversion","Web Audio shared mixer"].contains(where: { value.hasPrefix($0) })
            }
        let gap = processing.contains { $0.contains("continuity lost") || $0.contains("underrun") }
        let eligible = known && hasReport && !modified && !encoded && !gap &&
            path["exclusive"].boolean && path["bit_perfect_eligible"].boolean && rate == clock &&
            bits > 0 && outputBits >= bits && (!["dsf","dff","dsd"].contains(format.lowercased()) || raw)
        if lossy || encoded { rating = "有损" }
        else if !hasReport || !known || rate == 0 || bits == 0 || outputBits == 0 { rating = "待确认" }
        else if modified || !path["exclusive"].boolean || gap { rating = "强化" }
        else { rating = "无损" }
        if eligible { integrity = "Bit-perfect · 软件链符合条件" }
        else if gap { integrity = "连续性中断 · 无法确认原样" }
        else if lossy || encoded || modified && hasReport { integrity = "非 Bit-perfect" }
        else if hasReport && !path["exclusive"].boolean { integrity = "共享输出 · 无法确认原样" }
        else { integrity = "Bit-perfect 未确认" }
        let wire = encoded ? "有损编码" : wireRate > 0 ? spec(wireRate,wireBits) : pcm ? spec(outputRate,32) :
            coreStream != nil || nativeCore != nil ? "格式未报告" : spec(rate,bits)
        let out = spec(outputRate,outputBits)
        var steps = ["音源":spec(rate,bits), "传输":wire, "Core 格式转换":wire, "输出":out, "播放端转换":out,
                     "解码":pcm || aac ? spec(outputRate,32) : encoded || dsd != nil || lossy ? "解码精度未报告" : wire, "封装":out]
        for node in nodes where steps[node.name] == nil {
            steps[node.name] = spec(coreDSP ? wireRate : outputRate, clientDSP && !coreDSP ? 64 : 0)
        }
        formats = hasReport ? steps : ["音源":spec(rate,bits)]
        stages = hasReport ? nodes : [nodes[0],nodes[nodes.count-1]]
    }
    // The compact control reports the output clock. The full path keeps effective precision separately.
    static func outputLabel(zone: Zone?, endpoint: JSONValue, measured: Int?) -> String {
        guard let zone, let track = zone.track else { return "信号路径" }
        let live = endpoint["playback"]
        let matches = live["track_id"].string == track.id &&
            (zone.playback_id == nil || live["core_playback_id"].string == zone.playback_id) &&
            (endpoint["id"].string == nil || endpoint["id"].string == zone.endpoint_id)
        let path = matches ? live["signal_path"] : .null
        let rate = measured ?? (path["sample_rate"].integer > 0 ? path["sample_rate"].integer : EmbeddedOutput(zone: zone, endpoint: endpoint)?.rate ?? 0)
        func label(_ hz: Int) -> String {
            hz >= 1_000_000 ? "\((Double(hz) / 1_000_000).formatted()) MHz" : "\((Double(hz) / 1000).formatted()) kHz"
        }
        if rate > 0 { return label(rate) }
        if track.sample_rate > 0 { return "音源 " + label(track.sample_rate) }
        return "信号路径"
    }
    static func resolution(path: JSONValue, sourceFormat: String, rate: Int, bits: Int) -> String {
        guard path["sample_rate"].integer > 0 else { return "" }
        let source = path["source"]
        let sourceRate = source["sample_rate"].integer > 0 ? source["sample_rate"].integer : rate
        let sourceBits = source["bit_depth"].integer > 0 ? source["bit_depth"].integer : bits
        if ["dsd_native", "dsd_dop"].contains(path["sample_type"].text) {
            let output = path["sample_rate"].integer * (path["sample_type"].text == "dsd_dop" ? 16 : 1)
            let effective = sourceRate > 0 ? min(sourceRate, output) : output
            return "DSD · \((Double(effective) / 1_000_000).formatted()) MHz"
        }
        let dsd = ["dsf", "dff", "dsd"].contains((source["format"].string ?? sourceFormat).lowercased())
        let transport = path["transport_format"]
        var rates = [path["sample_rate"].integer, path["mixer_sample_rate"].integer, transport["sample_rate"].integer, dsd ? 0 : sourceRate]
        var depths = [path["bit_depth"].integer, path["mixer_bit_depth"].integer, transport["bit_depth"].integer, dsd ? 0 : sourceBits]
        let transportPattern = /^(?:Remote FLAC transport|Core (?:FLAC transport|PCM conversion)): (\d+) Hz \/ (\d+) bit/
        for stage in path["processing"].array {
            if let format = stage.text.firstMatch(of: transportPattern) {
                if let rate = Int(format.1) { rates.append(rate) }
                if let bits = Int(format.2) { depths.append(bits) }
            }
        }
        let minimumRate = rates.filter { $0 > 0 }.min() ?? 0
        let minimumBits = depths.filter { $0 > 0 }.min()
        return [minimumBits.map { "\($0) bit" }, "\((Double(minimumRate) / 1000).formatted()) kHz"].compactMap { $0 }.joined(separator: " · ")
    }
    private static func format(_ name: String, _ rate: Int, _ bits: Int) -> String {
        [name.isEmpty || name == "unknown" ? "格式未报告" : name.uppercased(), bits > 0 ? "\(bits) bit" : "位深未报告", rate > 0 ? "\((Double(rate) / 1000).formatted()) kHz" : "采样率未报告"].joined(separator: " · ")
    }
}
