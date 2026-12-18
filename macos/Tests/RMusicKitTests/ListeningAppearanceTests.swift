import AppKit
import CoreGraphics
import Foundation
import Testing
@testable import RMusicKit

@Test @MainActor func desktopUsesEditorialPalettesAndRestoresTheSelectedTheme() {
    let suite = "rmusic-desktop-appearance-\(UUID())"
    let defaults = UserDefaults(suiteName: suite)!
    defer { defaults.removePersistentDomain(forName: suite) }
    defaults.set("mineradio", forKey: "appearance.skin")
    let appearance = AppearanceStore(defaults: defaults)
    #expect(AppearanceStore.themes == [.coast, .press, .grove, .signal])
    #expect(appearance.theme.palette(.light) == .coast)
    #expect(appearance.theme.palette(.dark) == .coastNight)
    appearance.theme = .signal
    let restored = AppearanceStore(defaults: defaults)
    #expect(restored.theme.palette(.dark) == .silver)
    #expect(restored.theme.palette(.light) == .signalLight)
    #expect(restored.scheme == nil)
    restored.mode = "dark"
    #expect(restored.scheme == .dark)
}
@Test func paletteComesFromActualPixels() throws {
    let context = try #require(CGContext(data:nil,width:12,height:12,bitsPerComponent:8,bytesPerRow:48,space:CGColorSpace(name: CGColorSpace.sRGB)!,bitmapInfo:CGImageAlphaInfo.premultipliedLast.rawValue))
    context.setFillColor(CGColor(colorSpace:CGColorSpace(name:CGColorSpace.sRGB)!,components:[0.2,0.4,0.7,1])!);context.fill(CGRect(x:0,y:0,width:12,height:12))
    let result = ArtworkPalette.extract(try #require(context.makeImage()))
    #expect(abs(result.swatches[0].r-0.2)<0.02 && abs(result.swatches[0].b-0.7)<0.02)
}
