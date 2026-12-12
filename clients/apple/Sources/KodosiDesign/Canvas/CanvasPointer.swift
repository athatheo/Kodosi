import KodosiBridge
import SwiftUI

struct AgentPointerLayer: View {
    @Environment(\.theme) private var theme
    let browser: CanvasBrowser
    let feed: BrowserFeed
    @State private var shown: BrowserDoing?
    @State private var clicks = 0

    var body: some View {
        GeometryReader { geometry in
            if let shown, let point = shown.point, let at = feed.viewPoint(x: Double(point.x), y: Double(point.y), in: geometry.size) {
                let kind = AgentKind(agentName: shown.agent)
                ZStack(alignment: .topLeading) {
                    ClickRing(color: kind.tint, trigger: clicks)
                        .offset(x: at.x - ClickRing.size / 2, y: at.y - ClickRing.size / 2)
                    AgentArrow(color: kind.tint, pressed: browser.doing?.kind == .click)
                        .offset(x: at.x, y: at.y)
                    AgentMark(kind: kind, size: 18, activity: browser.doing == nil ? .awake : .working)
                        .offset(x: at.x + 13, y: at.y + 17)
                }
                .animation(theme.motion.spring, value: point)
                .transition(.opacity)
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
        .onChange(of: browser.doing) { _, doing in
            guard let doing, doing.point != nil, browser.highlight == nil else { return }
            withAnimation(shown == nil ? nil : theme.motion.spring) { shown = doing }
            if doing.kind == .click {
                clicks += 1
            }
        }
        .onChange(of: browser.highlight != nil) { _, highlighted in
            if highlighted {
                withAnimation(theme.motion.fade) { shown = nil }
            }
        }
        .onChange(of: feed.touches) {
            withAnimation(theme.motion.fade) { shown = nil }
        }
        .onChange(of: browser.activeTab?.url) {
            withAnimation(theme.motion.fade) { shown = nil }
        }
        .task(id: browser.doing == nil) {
            guard browser.doing == nil, shown != nil else { return }
            try? await Task.sleep(for: .seconds(1))
            guard !Task.isCancelled else { return }
            withAnimation(theme.motion.fade) { shown = nil }
        }
    }
}

struct BrowserPointersLayer: View {
    @Environment(\.theme) private var theme
    let feed: BrowserFeed

    var body: some View {
        GeometryReader { geometry in
            ForEach(feed.pointers) { pointer in
                if let at = feed.viewPoint(x: pointer.x, y: pointer.y, in: geometry.size) {
                    let tint = PersonTint.color(for: pointer.person)
                    ZStack(alignment: .topLeading) {
                        AgentArrow(color: tint, pressed: false)
                        Text(verbatim: pointer.name).appTextStyle(.caption).lineLimit(1)
                            .foregroundStyle(.white)
                            .padding(.horizontal, 5).padding(.vertical, 1)
                            .background(Capsule().fill(tint))
                            .offset(x: 12, y: 18)
                            .fixedSize()
                    }
                    .offset(x: at.x, y: at.y)
                    .animation(theme.motion.reduced ? nil : .linear(duration: 1.0 / 30), value: pointer)
                }
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

private struct AgentArrow: View {
    let color: Color
    let pressed: Bool

    var body: some View {
        ArrowShape()
            .fill(color)
            .overlay { ArrowShape().stroke(.white, style: StrokeStyle(lineWidth: 1.4, lineJoin: .round)) }
            .frame(width: 15, height: 21)
            .shadow(color: .black.opacity(0.35), radius: 1.5, x: 0.6, y: 1.2)
            .scaleEffect(pressed ? 0.86 : 1, anchor: .topLeading)
    }
}

private struct ArrowShape: Shape {
    func path(in rect: CGRect) -> Path {
        let width = rect.width / 15
        let height = rect.height / 21
        var path = Path()
        for (index, corner) in [(0.0, 0.0), (0, 17), (4.3, 13.2), (7.4, 20), (10.4, 18.7), (7.4, 12.1), (13, 12.1)].enumerated() {
            let point = CGPoint(x: rect.minX + corner.0 * width, y: rect.minY + corner.1 * height)
            if index == 0 {
                path.move(to: point)
            } else {
                path.addLine(to: point)
            }
        }
        path.closeSubpath()
        return path
    }
}

private struct ClickRing: View {
    static let size: CGFloat = 34

    @Environment(\.theme) private var theme
    let color: Color
    let trigger: Int

    var body: some View {
        if !theme.motion.reduced {
            Circle().stroke(color, lineWidth: 2)
                .frame(width: Self.size, height: Self.size)
                .keyframeAnimator(initialValue: Ring(), trigger: trigger) { view, ring in
                    view.scaleEffect(ring.scale).opacity(ring.opacity)
                } keyframes: { _ in
                    KeyframeTrack(\.scale) {
                        LinearKeyframe(0.3, duration: 0.24)
                        CubicKeyframe(1.25, duration: 0.42)
                    }
                    KeyframeTrack(\.opacity) {
                        LinearKeyframe(0, duration: 0.24)
                        LinearKeyframe(0.9, duration: 0.04)
                        CubicKeyframe(0, duration: 0.38)
                    }
                }
        }
    }

    struct Ring {
        var scale = 0.3
        var opacity = 0.0
    }
}

struct AgentHighlightLayer: View {
    @Environment(\.theme) private var theme
    let browser: CanvasBrowser
    let feed: BrowserFeed
    @State private var shown: BrowserHighlight?

    var body: some View {
        GeometryReader { geometry in
            if let shown,
               let topLeft = feed.viewPoint(x: Double(shown.x), y: Double(shown.y), in: geometry.size),
               let bottomRight = feed.viewPoint(x: Double(shown.x + shown.width), y: Double(shown.y + shown.height), in: geometry.size),
               bottomRight.x > 0, bottomRight.y > 0, topLeft.x < geometry.size.width, topLeft.y < geometry.size.height
            {
                let kind = AgentKind(agentName: shown.agent)
                let rect = frame(from: topLeft, to: bottomRight, in: geometry.size)
                let flipped = rect.maxY > geometry.size.height - 38 && rect.minY > 36
                let rawTipX = rect.width < 44 ? rect.midX : rect.maxX - min(18, rect.width / 2)
                let tipX = min(max(rawTipX, 14), max(14, geometry.size.width - 38))
                let tipY = flipped
                    ? max(32, rect.minY + 2)
                    : min(max(rect.maxY - 2, 12), max(12, geometry.size.height - 34))
                ZStack(alignment: .topLeading) {
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(kind.tint, lineWidth: 2.5)
                        .background {
                            RoundedRectangle(cornerRadius: 9.25, style: .continuous)
                                .stroke(.white.opacity(0.96), lineWidth: 1.25)
                                .padding(-0.75)
                        }
                        .frame(width: rect.width, height: rect.height)
                        .offset(x: rect.minX, y: rect.minY)
                    PointingFinger(color: kind.tint, flipped: flipped)
                        .offset(x: tipX - 8, y: flipped ? tipY - 20.8 : tipY - 1.2)
                    AgentMark(kind: kind, size: 18, activity: .awake)
                        .offset(x: tipX + 8, y: flipped ? tipY - 27 : tipY + 12)
                }
                .animation(theme.motion.reduced ? nil : theme.motion.spring, value: shown)
                .transition(theme.motion.reduced ? .opacity : .opacity.combined(with: .scale(scale: 0.97)))
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
        .onChange(of: browser.highlight, initial: true) { _, highlight in
            let next = highlight.flatMap { $0.at == feed.dismissedHighlight ? nil : $0 }
            withAnimation(theme.motion.fade) { shown = next }
        }
        .onChange(of: feed.touches) {
            if let at = shown?.at {
                feed.dismissedHighlight = at
            }
            withAnimation(theme.motion.fade) { shown = nil }
        }
    }

    private func frame(from topLeft: CGPoint, to bottomRight: CGPoint, in size: CGSize) -> CGRect {
        let minX = max(2, topLeft.x - 4)
        let minY = max(2, topLeft.y - 4)
        let maxX = min(size.width - 2, max(minX + 12, bottomRight.x + 4))
        let maxY = min(size.height - 2, max(minY + 12, bottomRight.y + 4))
        return CGRect(x: minX, y: minY, width: max(12, maxX - minX), height: max(12, maxY - minY))
    }
}

private struct PointingFinger: View {
    let color: Color
    let flipped: Bool

    var body: some View {
        PointingFingerShape()
            .fill(color)
            .overlay { PointingFingerShape().stroke(.white, style: StrokeStyle(lineWidth: 1.4, lineJoin: .round)) }
            .frame(width: 20, height: 22)
            .scaleEffect(x: 1, y: flipped ? -1 : 1)
            .shadow(color: .black.opacity(0.35), radius: 1.5, x: 0.6, y: 1.2)
    }
}

private struct PointingFingerShape: Shape {
    func path(in rect: CGRect) -> Path {
        let sx = rect.width / 20
        let sy = rect.height / 22
        let p = { (x: CGFloat, y: CGFloat) in CGPoint(x: rect.minX + x * sx, y: rect.minY + y * sy) }
        var path = Path()
        path.move(to: p(6.3, 10.5))
        path.addLine(to: p(6.3, 2.7))
        path.addCurve(to: p(9.7, 2.7), control1: p(6.3, 1.2), control2: p(9.7, 1.2))
        path.addLine(to: p(9.7, 8.6))
        path.addCurve(to: p(12.9, 8.7), control1: p(10.1, 7.3), control2: p(12.6, 7.3))
        path.addCurve(to: p(15.9, 9.5), control1: p(13.3, 7.9), control2: p(15.6, 8.0))
        path.addCurve(to: p(18.4, 11.1), control1: p(16.3, 8.9), control2: p(18.4, 9.3))
        path.addLine(to: p(18.4, 14.2))
        path.addCurve(to: p(11.4, 20.8), control1: p(18.4, 18.2), control2: p(15.4, 20.8))
        path.addCurve(to: p(4.8, 17.2), control1: p(8.2, 20.8), control2: p(6.4, 19.4))
        path.addLine(to: p(1.8, 13.4))
        path.addCurve(to: p(3.9, 11.4), control1: p(0.9, 12.2), control2: p(2.4, 10.5))
        path.addLine(to: p(6.3, 13.0))
        path.closeSubpath()
        return path
    }
}
