import AppKit
import QuartzCore
import SwiftUI

/// Matches the Web lyrics reader's critically damped motion. A new line changes
/// only the destination, so an in-flight scroll keeps its position and velocity.
struct LyricScrollMotion {
    var position: CGFloat
    var target: CGFloat
    var velocity: CGFloat = 0

    mutating func advance(by interval: TimeInterval) -> Bool {
        let elapsed = min(0.05, max(0, interval))
        let rate = 6.4
        let distance = position - target
        let slope = velocity + rate * distance
        let decay = exp(-rate * elapsed)
        position = target + (distance + slope * elapsed) * decay
        velocity = (velocity - rate * slope * elapsed) * decay
        guard abs(position - target) < 0.35, abs(velocity) < 4 else { return false }
        position = target
        velocity = 0
        return true
    }

    static func offset(for row: CGRect, in viewportHeight: CGFloat) -> CGFloat {
        max(0, row.minY - (viewportHeight - row.height) * 0.4)
    }
}

/// Publish row geometry to AppKit without invalidating the SwiftUI lyrics list.
@MainActor final class LyricScrollAnchor {
    private weak var view: LyricScrollView?
    private var document: UUID?
    private var measured: (document: UUID, frame: CGRect)?
    private var viewport: CGFloat = 0
    private var following = true
    private var animated = true

    func bind(to view: LyricScrollView, document: UUID, viewport: CGFloat, following: Bool, animated: Bool) {
        self.view = view
        self.document = document
        self.viewport = viewport
        self.following = following
        self.animated = animated
        refresh()
    }

    func measure(_ frame: CGRect, document: UUID) {
        measured = (document, frame)
        refresh()
    }

    private func refresh() {
        guard let document else { return }
        let target = following && measured?.document == document
            ? measured.map { LyricScrollMotion.offset(for: $0.frame, in: viewport) } : nil
        view?.update(document: document, target: target, animated: animated)
    }
}

struct LyricScrollBridge: NSViewRepresentable {
    let document: UUID
    let anchor: LyricScrollAnchor
    let viewport: CGFloat
    let following: Bool
    let animated: Bool
    let browse: () -> Void

    func makeNSView(context: Context) -> LyricScrollView { LyricScrollView() }

    func updateNSView(_ view: LyricScrollView, context: Context) {
        view.browse = browse
        anchor.bind(to: view, document: document, viewport: viewport, following: following, animated: animated)
    }

    static func dismantleNSView(_ view: LyricScrollView, coordinator: ()) { view.disconnect() }
}

@MainActor final class LyricScrollView: NSView {
    var browse: (() -> Void)?
    private var document: UUID?
    private var target: CGFloat?
    private var animated = false
    private var placed = false
    private var isBrowsing = false
    private var applied: CGFloat?
    private var motion: LyricScrollMotion?
    private var displayTimer: CADisplayLink?
    private var previousFrame: CFTimeInterval?
    private var wheelMonitor: Any?

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        disconnect()
        guard window != nil else { return }
        wheelMonitor = NSEvent.addLocalMonitorForEvents(matching: .scrollWheel) { [weak self] event in
            MainActor.assumeIsolated { self?.wheel(event) }
            return event
        }
        applyTarget()
    }

    override func layout() {
        super.layout()
        applyTarget()
    }

    func update(document: UUID, target: CGFloat?, animated: Bool) {
        if self.document != document {
            stopMotion()
            placed = false
            applied = nil
        } else if self.target == target, self.animated == animated {
            return
        }
        self.document = document
        self.target = target
        self.animated = animated
        isBrowsing = false
        if target == nil {
            applied = nil
            stopMotion()
        } else {
            applyTarget()
        }
    }

    func disconnect() {
        if let wheelMonitor { NSEvent.removeMonitor(wheelMonitor) }
        wheelMonitor = nil
        applied = nil
        stopMotion()
    }

    private func wheel(_ event: NSEvent) {
        guard target != nil, !isBrowsing, event.window === window, event.scrollingDeltaY != 0,
              let clip = enclosingScrollView?.contentView,
              clip.bounds.contains(clip.convert(event.locationInWindow, from: nil)) else { return }
        isBrowsing = true
        stopMotion()
        browse?()
    }

    private func applyTarget() {
        guard let target, target.isFinite, !isBrowsing, window != nil,
              let scroll = enclosingScrollView else { return }
        let clip = scroll.contentView
        guard clip.bounds.height > 0 else { return }
        var bounds = clip.bounds
        bounds.origin.y = clip.documentRect.minY + target
        let destination = clip.constrainBoundsRect(bounds).minY
        let start = clip.bounds.minY
        if !placed || !animated {
            let shouldMove = !placed || applied != destination || motion != nil
            placed = true
            applied = destination
            stopMotion()
            if shouldMove { scrollTo(destination, in: scroll) }
            return
        }
        guard applied != destination else { return }
        applied = destination
        if motion != nil { motion?.target = destination; return }
        guard abs(destination - start) >= 0.5 else { return }
        motion = LyricScrollMotion(position: start, target: destination)
        let link = displayLink(target: self, selector: #selector(step(_:)))
        displayTimer = link
        link.add(to: .main, forMode: .common)
    }

    @objc private func step(_ link: CADisplayLink) {
        guard var motion, let scroll = enclosingScrollView else { stopMotion(); return }
        let elapsed = previousFrame.map { link.timestamp - $0 } ?? (link.targetTimestamp - link.timestamp)
        previousFrame = link.timestamp
        let settled = motion.advance(by: elapsed)
        self.motion = motion
        scrollTo(motion.position, in: scroll)
        if settled { stopMotion() }
    }

    private func scrollTo(_ y: CGFloat, in scroll: NSScrollView) {
        let clip = scroll.contentView
        clip.scroll(to: CGPoint(x: clip.bounds.minX, y: y))
        scroll.reflectScrolledClipView(clip)
    }

    private func stopMotion() {
        displayTimer?.invalidate()
        displayTimer = nil
        previousFrame = nil
        motion = nil
    }
}
