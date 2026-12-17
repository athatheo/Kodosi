import KodosiBridge
import KodosiDesign
import SwiftUI

enum FoldPlace: String {
    case row, rail
}

enum FoldMark: Hashable {
    case session(String)
    case project(String)

    func id(_ place: FoldPlace) -> String {
        switch self {
        case let .session(id): "session.\(id).\(place.rawValue)"
        case let .project(id): "project.\(id).\(place.rawValue)"
        }
    }
}

enum FoldPart {
    static let box = "dosi.box"
    static let face = "dosi.face"
    static let newTerminal = "terminal.new"
}

final class FoldFrames {
    nonisolated static let space = "sidebar.fold"
    var frames: [String: CGRect] = [:]
    var tucked: Set<String> = []
    var views: [FoldPlace: CGRect] = [:]

    func spot(_ mark: FoldMark, at place: FoldPlace) -> (rect: CGRect, shown: Bool)? {
        let id = mark.id(place)
        guard let rect = frames[id] else { return nil }
        if tucked.contains(id) {
            return (CGRect(x: rect.midX - rect.width * 0.2, y: rect.midY - rect.height * 0.2, width: rect.width * 0.4,
                           height: rect.height * 0.4), false)
        }
        guard let view = views[place], rect.midY < view.minY || rect.midY > view.maxY else { return (rect, true) }
        let y = min(max(rect.minY, view.minY), view.maxY - rect.height)
        return (CGRect(x: rect.minX, y: y, width: rect.width, height: rect.height), false)
    }

    func prune(keeping live: Set<String>) {
        frames = frames.filter { live.contains($0.key) }
        tucked.formIntersection(live)
    }
}

extension EnvironmentValues {
    @Entry var sidebarFold: Namespace.ID?
    @Entry var sidebarFolding: Set<FoldMark> = []
    @Entry var sidebarFrames: FoldFrames?
    @Entry var sidebarPointer: SidebarPointer?
}

@Observable
final class SidebarPointer {
    var location: CGPoint?
}

private struct FoldSource: ViewModifier {
    @Environment(\.sidebarFold) private var fold
    let id: String

    func body(content: Content) -> some View {
        if let fold {
            content.matchedGeometryEffect(id: id, in: fold)
        } else {
            content
        }
    }
}

private struct FoldMarkPlace: ViewModifier {
    @Environment(\.sidebarFrames) private var frames
    @Environment(\.sidebarFolding) private var folding
    let mark: FoldMark
    let place: FoldPlace
    let tucked: Bool

    func body(content: Content) -> some View {
        let id = mark.id(place)
        let hidden = folding.contains(mark)
        content
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(FoldFrames.space)) } action: { rect in
                frames?.frames[id] = rect
                if tucked {
                    frames?.tucked.insert(id)
                } else {
                    frames?.tucked.remove(id)
                }
            }
            .opacity(hidden ? 0 : 1)
            .animation(nil, value: hidden)
    }
}

extension View {
    func fold(_ id: String) -> some View {
        modifier(FoldSource(id: id))
    }

    func fold(_ mark: FoldMark, at place: FoldPlace, tucked: Bool = false) -> some View {
        modifier(FoldMarkPlace(mark: mark, place: place, tucked: tucked))
    }

    func leaving(_ theme: AppTheme) -> some View {
        transition(.asymmetric(insertion: .identity, removal: theme.motion.reduced ? .identity : .opacity.animation(theme.motion.hover)))
    }
}

private struct Flight: Equatable {
    var rect: CGRect
    var shown: Bool
    let size: CGFloat
}

struct FoldFlights: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.sidebarFrames) private var frames
    let place: FoldPlace
    @Binding var moving: Set<FoldMark>
    @State private var flights: [FoldMark: Flight] = [:]
    @State private var lanes: [FoldMark: CGFloat] = [:]
    @State private var flight = 0
    @State private var pending = 0

    var body: some View {
        ZStack(alignment: .topLeading) {
            if !flights.isEmpty {
                ForEach(deps.listedSessions) { session in
                    if let flight = flights[.session(session.id)] {
                        copy(AgentMark(session: session, size: flight.size, activity: deps.activity(of: session)), flight,
                             lane: lanes[.session(session.id)])
                    }
                }
                ForEach(deps.projects.entries) { project in
                    if let flight = flights[.project(project.id)] {
                        copy(ProjectSigil(key: project.id, size: flight.size), flight, lane: lanes[.project(project.id)])
                    }
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
        .onChange(of: place) { old, new in fly(from: old, to: new) }
        .onDisappear(perform: land)
        .task(id: flight) {
            guard !flights.isEmpty else { return }
            let current = flight
            try? await Task.sleep(for: .milliseconds(760))
            if !Task.isCancelled, current == flight { land() }
        }
    }

    private func copy(_ view: some View, _ flight: Flight, lane: CGFloat?) -> some View {
        view.scaleEffect(flight.rect.width / flight.size, anchor: .topLeading)
            .frame(width: flight.rect.width, height: flight.rect.height, alignment: .topLeading)
            .opacity(flight.shown ? 1 : 0)
            .offset(y: flight.rect.minY)
            .offset(x: lane ?? flight.rect.minX)
    }

    private func land() {
        flight += 1
        var still = Transaction(animation: nil)
        still.disablesAnimations = true
        withTransaction(still) {
            flights = [:]
            lanes = [:]
            moving = []
        }
        if let frames {
            let live = Set(
                deps.sidebarListing.sessions.flatMap { [FoldMark.session($0.id).id(.row), FoldMark.session($0.id).id(.rail)] }
                    + deps.projects.entries.flatMap { [FoldMark.project($0.id).id(.row), FoldMark.project($0.id).id(.rail)] },
            )
            frames.prune(keeping: live)
        }
    }

    private func finished(_ current: Int) {
        guard current == flight else { return }
        pending -= 1
        if pending == 0 { land() }
    }

    private func animate(_ animation: Animation?, for current: Int, _ update: () -> Void) {
        pending += 1
        withAnimation(animation, completionCriteria: .removed, update) { finished(current) }
    }

    private func fly(from old: FoldPlace, to new: FoldPlace) {
        guard let frames, !theme.motion.reduced else { return }
        flight += 1
        let current = flight
        // Keep this flight open while the destination layout is still settling.
        pending = 1
        let marks = deps.sidebarListing.sessions.map { FoldMark.session($0.id) } + deps.projects.entries.map { FoldMark.project($0.id) }
        var start = flights
        var starts = lanes
        var fresh: Set<FoldMark> = []
        for mark in marks where start[mark] == nil {
            guard let from = frames.spot(mark, at: old) else { continue }
            let size = (frames.spot(mark, at: new).flatMap { $0.shown ? $0.rect.width : nil } ?? from.rect.width).rounded()
            start[mark] = Flight(rect: from.rect, shown: from.shown, size: max(size, 1))
            starts[mark] = from.rect.minX
            fresh.insert(mark)
        }
        var still = Transaction(animation: nil)
        still.disablesAnimations = true
        withTransaction(still) {
            flights = start
            lanes = starts
            moving = Set(start.keys)
        }
        Task {
            var aimed: [FoldMark: CGRect] = [:]
            let last = Double(min(marks.count - 1, 6))
            for wait in [17, 50, 120] {
                try? await Task.sleep(for: .milliseconds(wait))
                guard current == flight else { return }
                for (index, mark) in marks.enumerated() where flights[mark] != nil {
                    guard let end = frames.spot(mark, at: new) else {
                        if wait == 120, aimed[mark] == nil {
                            animate(theme.motion.fade, for: current) { flights[mark]?.shown = false }
                        }
                        continue
                    }
                    if let aim = aimed[mark], abs(aim.minX - end.rect.minX) < 0.5, abs(aim.minY - end.rect.minY) < 0.5,
                       abs(aim.width - end.rect.width) < 0.5
                    {
                        continue
                    }
                    let staggered = aimed[mark] == nil && fresh.contains(mark)
                    aimed[mark] = end.rect
                    let step = Double(min(index, 6))
                    let delay = staggered ? (new == .row ? last - step : step) * 0.035 : 0
                    animate(theme.motion.spring?.delay(delay), for: current) {
                        flights[mark]?.rect = end.rect
                        flights[mark]?.shown = end.shown
                    }
                    animate(theme.motion.soft?.delay(delay), for: current) { lanes[mark] = end.rect.minX }
                }
            }
            finished(current)
        }
    }
}

struct FoldTriangle: View {
    @Environment(\.theme) private var theme
    let collapsed: Bool

    var body: some View {
        Image(icon: .disclosure).font(scaled: 9, weight: .bold)
            .rotationEffect(.degrees(collapsed ? 0 : 90))
            .foregroundStyle(theme.colors.inkFaint).frame(width: theme.scaled(9), height: theme.scaled(9))
    }
}

struct FoldMarks<Item: Identifiable, Mark: View>: View {
    @Environment(\.theme) private var theme
    let items: [Item]
    var unread = false
    var sign: StatusSign.Form?
    @ContentBuilder let mark: (Item) -> Mark

    var body: some View {
        HStack(spacing: 5) {
            HStack(spacing: -4) {
                ForEach(items.prefix(3)) { item in
                    let shape = RoundedRectangle(cornerRadius: 4, style: .continuous)
                    mark(item).frame(width: 13, height: 13).clipShape(shape)
                        .overlay { shape.stroke(theme.colors.ground, lineWidth: 1.5) }
                }
            }
            if items.count > 3 {
                Text(verbatim: "+\(items.count - 3)")
                    .appTextStyle(.caption).monospacedDigit()
                    .foregroundStyle(theme.colors.inkFaint)
            }
            if unread {
                NewDot().transition(AnyTransition.pop)
            } else if let sign {
                StatusSign(form: sign, size: 10).transition(AnyTransition.pop)
            }
        }
        .transition(.opacity)
    }
}

struct SessionFoldMarks: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let sessions: [RuntimeSession]

    var body: some View {
        let sign = sessions.first(where: \.needsUser)?.sign(unseen: false) ?? sessions.lazy.compactMap { deps.sign(of: $0) }.first
        FoldMarks(items: sessions, sign: sign) { session in
            let tint = session.agent.tint(account: session.programAccount)
            let awake = session.isConnected && deps.workbench.stagedSessionIds.contains(session.id)
            awake ? tint : theme.colors.raised.mix(with: tint, by: 0.25)
        }
    }
}
