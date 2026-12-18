import AppKit
import SwiftUI

/// The desktop theme roles mirror the three built-in palettes in the WebUI.
struct EditorialPalette: Equatable {
    let background: UInt32
    let surface: UInt32
    let raised: UInt32
    let text: UInt32
    let muted: UInt32
    let border: UInt32
    let accent: UInt32
    let onAccent: UInt32

    static let coast = Self(background: 0xffffff, surface: 0xf5f8fc, raised: 0xf1f5fa,
                             text: 0x161d2b, muted: 0x586779, border: 0xe5ebf3, accent: 0x246bfa, onAccent: 0xffffff)
    static let coastNight = Self(background: 0x101620, surface: 0x151e2c, raised: 0x202c40,
                                  text: 0xf4f8ff, muted: 0xa5b4c9, border: 0x283549, accent: 0x81b4ff, onAccent: 0x091525)
    static let paper = Self(background: 0xf4f0e8, surface: 0xfbf9f4, raised: 0xe9e3d6,
                            text: 0x1b1915, muted: 0x6b665c, border: 0xded7cb, accent: 0xb64024, onAccent: 0xffffff)
    static let vinyl = Self(background: 0x0b0b0d, surface: 0x131317, raised: 0x1c1c22,
                            text: 0xf3f1ec, muted: 0x9999a3, border: 0x27272c, accent: 0xe58e62, onAccent: 0x160c06)
    static let groveDark = Self(background: 0x151311, surface: 0x1e1b18, raised: 0x292520,
                                text: 0xf3ece0, muted: 0x9f9689, border: 0x35302a, accent: 0xd46b4b, onAccent: 0xffffff)
    static let silver = Self(background: 0x090c12, surface: 0x101520, raised: 0x182030,
                             text: 0xedf2fb, muted: 0x8391aa, border: 0x222b3a, accent: 0x7aa2f7, onAccent: 0x071024)
    static let signalLight = Self(background: 0xeef2f9, surface: 0xf8fafe, raised: 0xe2e9f5,
                                  text: 0x111827, muted: 0x5b677d, border: 0xcfd9ea, accent: 0x3461d6, onAccent: 0xffffff)

    static func color(_ rgb: UInt32) -> Color { Color(nsColor: nsColor(rgb)) }
    private static func nsColor(_ rgb: UInt32) -> NSColor {
        NSColor(srgbRed: CGFloat((rgb >> 16) & 255) / 255,
                green: CGFloat((rgb >> 8) & 255) / 255,
                blue: CGFloat(rgb & 255) / 255, alpha: 1)
    }
    static func adaptive(_ light: UInt32, _ dark: UInt32) -> Color {
        Color(nsColor: NSColor(name: nil) { appearance in
            appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
                ? nsColor(dark) : nsColor(light)
        })
    }
}
