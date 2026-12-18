import SwiftUI

struct ListeningRecord: View {
    let store: MusicStore
    let size: CGFloat
    let moving: Bool
    let paper: Bool
    @Environment(\.colorScheme) private var scheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @StoredState private var started = Date()
    @StoredState private var accumulated = 0.0
    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: paper ? 14 : 32)
                .fill(scheme == .dark ? Color.white.opacity(0.03) : Color.black.opacity(0.03))
                .overlay {
                    RoundedRectangle(cornerRadius: paper ? 14 : 32)
                        .strokeBorder(.primary.opacity(0.09), lineWidth: 1)
                }
                .shadow(color: .black.opacity(scheme == .dark ? 0.36 : 0.14), radius: 26, y: 16)
            TimelineView(.animation(minimumInterval: 1.0 / 24, paused: !moving)) { timeline in
                let phase = accumulated + (moving ? timeline.date.timeIntervalSince(started) : 0)
                ZStack {
                    Circle()
                        .fill(
                            RadialGradient(
                                colors: [
                                    Color(white: 0.14),
                                    Color(white: 0.06),
                                    Color(white: 0.10),
                                    Color(white: 0.05),
                                ],
                                center: .center,
                                startRadius: size * 0.12,
                                endRadius: size * 0.46
                            )
                        )
                    Circle()
                        .fill(
                            AngularGradient(
                                colors: [
                                    .clear,
                                    .white.opacity(0.11),
                                    .clear,
                                    .white.opacity(0.08),
                                    .clear,
                                ],
                                center: .center
                            )
                        )
                    Canvas { context, bounds in
                        let face = CGRect(origin: .zero, size: bounds)
                        for index in 0..<22 {
                            let inset = CGFloat(index) * size * 0.009
                            let groove = Path(ellipseIn: face.insetBy(dx: inset, dy: inset))
                            context.stroke(groove, with: .color(.white.opacity(index % 4 == 0 ? 0.10 : 0.035)), lineWidth: 0.65)
                        }
                    }
                    Circle()
                        .strokeBorder(.white.opacity(0.14), lineWidth: 1)
                    ArtworkView(track: store.zone?.track, store: store, radius: size, resolveMissing: true)
                        .frame(width: size * 0.48, height: size * 0.48)
                        .clipShape(Circle())
                        .overlay(Circle().stroke(.black.opacity(0.55), lineWidth: 3))
                    Circle()
                        .fill(Color.black.opacity(0.85))
                        .overlay(Circle().stroke(.white.opacity(0.35), lineWidth: 1))
                        .frame(width: 10, height: 10)
                }.padding(size * 0.085).rotationEffect(.degrees(phase * 5))
            }
            // Brushed tonearm: static geometry, no simulated material blur.
            tonearm.frame(width: size * 0.16, height: size * 0.8).offset(x: size * 0.35, y: -size * 0.08).rotationEffect(.degrees(moving ? 0 : -12), anchor: .top)
        }.frame(width: size, height: size)
        .onChange(of: moving) { _, new in
            if new { started = Date() } else { accumulated += Date().timeIntervalSince(started) }
        }
        .onChange(of: store.zone?.track?.id) { accumulated = 0; started = Date() }
        .animation(reduceMotion ? nil : .easeInOut(duration: 0.65), value: moving)
        .accessibilityHidden(true)
    }
    private var tonearm: some View {
        GeometryReader { geo in
            ZStack(alignment: .top) {
                Path { p in p.move(to: CGPoint(x: geo.size.width / 2, y: 18)); p.addLine(to: CGPoint(x: geo.size.width / 2, y: geo.size.height * 0.7)); p.addQuadCurve(to: CGPoint(x: 8, y: geo.size.height - 16), control: CGPoint(x: geo.size.width / 2, y: geo.size.height * 0.9)) }
                    .stroke(LinearGradient(colors: [.gray, .white.opacity(0.9), .gray.opacity(0.7)], startPoint: .leading, endPoint: .trailing), style: StrokeStyle(lineWidth: 6, lineCap: .round)).shadow(color: .black.opacity(0.2), radius: 3, y: 2)
                Circle().fill(.gray.gradient).frame(width: 30, height: 30).overlay { Circle().stroke(.white.opacity(0.5), lineWidth: 2).padding(7) }
                Capsule().fill(.gray.gradient).frame(width: 17, height: 35).rotationEffect(.degrees(30)).offset(x: -geo.size.width / 2 + 10, y: geo.size.height - 38)
            }
        }
    }
}
