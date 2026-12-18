import SwiftUI
import AppKit
import ImageIO

struct ArtworkView: View {
    let track: Track?
    let store: MusicStore
    var radius: CGFloat = 12
    var resolveMissing = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @StoredState private var image: NSImage?
    @StoredState private var previous: NSImage?
    @StoredState private var owner: UUID?
    @StoredState private var failed = false
    @StoredState private var retryID = UUID()
    @StoredState private var loadedSource = ""
    var body: some View {
        GeometryReader { geometry in
            ZStack {
                RoundedRectangle(cornerRadius: radius).fill(.quaternary)
                LinearGradient(colors: [MusicStyle.accent.opacity(0.16), Color.orange.opacity(0.04)], startPoint: .topLeading, endPoint: .bottomTrailing)
                Image(systemName: "opticaldisc").resizable().scaledToFit().padding(min(20, min(geometry.size.width, geometry.size.height) * 0.22)).foregroundStyle(.secondary.opacity(0.5))
                if owner == nil || owner == store.sessionID {
                    if let previous {
                        Image(nsImage: previous).resizable().scaledToFill()
                            .frame(width: geometry.size.width, height: geometry.size.height)
                            .transition(.identity)
                    }
                    if let image = owner == nil ? store.artwork.preview(track, epoch: store.sessionID) : image {
                        Image(nsImage: image).resizable().scaledToFill()
                            .frame(width: geometry.size.width, height: geometry.size.height)
                            .id(ObjectIdentifier(image))
                            .transition(owner == nil ? .identity : .asymmetric(insertion: .opacity, removal: .identity))
                    }
                }
            }.frame(width: geometry.size.width, height: geometry.size.height)
        }
        .clipShape(RoundedRectangle(cornerRadius: radius))
        .overlay(alignment: .bottomTrailing) {
            if failed, let track {
                Button { store.artwork.retry(track, store: store); retryID = UUID() } label: { Image(systemName: "arrow.clockwise").font(.caption).padding(7).background(.regularMaterial, in: Circle()) }.buttonStyle(.plain).padding(5).help("重新加载这张图片").accessibilityLabel("重新加载图片")
            }
        }
        .task(id: "\(store.sessionID):\(store.artwork.revision):\(store.artwork.sourceKey(track)):\(retryID)") {
            let source = "\(store.sessionID):\(store.artwork.sourceKey(track))"
            let changed = loadedSource != source
            if owner != store.sessionID || (changed && !resolveMissing) || track == nil {
                previous = nil
                image = nil
            }
            let switchingCover = changed && image != nil
            if image == nil {
                image = store.artwork.preview(track, epoch: store.sessionID)
            }
            owner = store.sessionID
            loadedSource = source
            failed = false
            guard let track, track.cover_url?.isEmpty == false || resolveMissing else { return }
            let animate = switchingCover || (image == nil && !store.artwork.recentlyLoaded(track, epoch: store.sessionID))
            let loaded = await store.artwork.image(track, store: store, resolveMissing: resolveMissing)
            guard !Task.isCancelled else { return }
            if let loaded { reveal(loaded, animate: animate); return }
            if changed { previous = nil; image = nil }
            failed = image == nil
            // One visible retry after the shared negative-cache interval. A transient
            // first miss must not remain blank forever until the entire page is refreshed.
            do { try await Task.sleep(for: .seconds(16)) } catch { return }
            let recovered = await store.artwork.image(track, store: store, resolveMissing: resolveMissing)
            guard !Task.isCancelled else { return }
            if let recovered { reveal(recovered); failed = false }
        }
        .help(image == nil ? ((track?.cover_url?.isEmpty ?? true) ? "尚未取得封面资料，可刷新重试" : "封面暂时无法加载") : "")
        .accessibilityHidden(!failed)
    }

    private func reveal(_ next: NSImage, animate: Bool = true) {
        guard image !== next else { return }
        if reduceMotion || !animate { previous = nil; image = next; return }
        // Keep the old player artwork opaque underneath the newly decoded frame.
        previous = image
        withAnimation(.timingCurve(0.32, 0.04, 0.24, 1, duration: 0.64), completionCriteria: .removed) {
            image = next
        } completion: {
            if image === next { previous = nil }
        }
    }
}
