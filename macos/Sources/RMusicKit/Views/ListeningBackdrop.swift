import SwiftUI

/// Ambient motion is decorative; audio-reactive visuals receive measured data separately.
struct ListeningBackdrop: View, Animatable {
    nonisolated var palette: ArtworkPalette
    let theme: ListeningTheme
    let moving: Bool
    @Environment(\.colorScheme) private var scheme
    @State private var restingPhase = 0.0
    @State private var motionStart: TimeInterval?
    nonisolated var animatableData: ArtworkPalette.Colors {
        get { palette.colors }
        set { palette.colors = newValue }
    }

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 12, paused: !moving)) { _ in
            let time = restingPhase + (motionStart.map { (ProcessInfo.processInfo.systemUptime - $0) * 0.055 } ?? 0)
            Canvas { context, size in
                let dark = scheme == .dark
                context.fill(Path(CGRect(origin: .zero, size: size)), with: .color(dark ? Color(red: 0.035, green: 0.045, blue: 0.06) : Color(red: 0.94, green: 0.935, blue: 0.92)))
                for index in 0..<3 {
                    let phase = Double(index) * 2.1 + time
                    let center = CGPoint(x: size.width * (0.5 + 0.3 * cos(phase)), y: size.height * (0.5 + 0.35 * sin(phase * 0.83)))
                    let radius = max(size.width, size.height) * 0.85
                    let color = palette.swatches[index].color.opacity(theme == .paper ? 0.12 : dark ? 0.38 : 0.48)
                    context.fill(Path(CGRect(origin: .zero, size: size)), with: .radialGradient(Gradient(colors: [color, .clear]), center: center, startRadius: 0, endRadius: radius))
                }
                // Fine etched curves give the silk depth without giant blur layers or offscreen textures.
                if theme == .silk {
                    for i in 0..<9 {
                        var line = Path(); let y = size.height * (Double(i) / 8)
                        line.move(to: CGPoint(x: 0, y: y))
                        line.addCurve(to: CGPoint(x: size.width, y: y + 180), control1: CGPoint(x: size.width * 0.3, y: y - 100 * cos(time)), control2: CGPoint(x: size.width * 0.7, y: y + 200 * sin(time)))
                        context.stroke(line, with: .color(.primary.opacity(0.018)), lineWidth: 1)
                    }
                }
            }
        }
        .onChange(of: moving, initial: true) { _, moving in
            let now = ProcessInfo.processInfo.systemUptime
            if moving {
                motionStart = now
            } else if let start = motionStart {
                restingPhase += (now - start) * 0.055
                motionStart = nil
            }
        }
        .accessibilityHidden(true).allowsHitTesting(false)
    }
}
