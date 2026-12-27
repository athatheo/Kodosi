import SwiftUI
#if os(macOS)
    import AppKit
#else
    import UIKit
#endif

/// Some rows of a conversation that come and go together. What a person says begins a part, and a long turn has many.
public struct ConversationPart<Row: Identifiable<String>>: Identifiable {
    private static var mostRows: Int { 12 }

    public let id: String
    public let rows: ArraySlice<Row>

    /// The space that it takes until it was made once.
    var estimate: CGFloat { CGFloat(rows.count) * 80 }

    public static func parts(_ rows: [Row], begins: (Row) -> Bool) -> [Self] {
        var starts: [Int] = []
        for (index, row) in rows.enumerated() where begins(row) || index - (starts.last ?? -mostRows) == mostRows {
            starts.append(index)
        }
        return zip(starts, starts.dropFirst() + [rows.count]).map { Self(id: rows[$0].id, rows: rows[$0 ..< $1]) }
    }
}

/// The parts of a conversation, one below the other. A part more than a page away from what is in sight is only the space
/// that it takes.
///
/// A lazy stack can overestimate a short message's height following a long reply. That leaves blank space
/// below the last row. Keep measured heights and the newest parts to locate the end precisely. Estimate
/// only parts outside the area visited so far.
///
/// What a person reads keeps its place: when a part above it comes in, goes away or gets another height, the page moves by
/// the difference.
public struct ConversationPage<Row: Identifiable<String>, Head: View, Content: View>: View {
    @Environment(\.pagePlace) private var place
    @Environment(\.pageHeight) private var pageHeight
    private let parts: [ConversationPart<Row>]
    private let following: Bool
    @Binding private var position: ScrollPosition
    private let begins: String?
    private let found: String?
    private let arrives: AnyTransition
    private let reading: (String) -> Void
    private let head: Head
    private let content: (ConversationPart<Row>) -> Content
    @State private var opened = RowStates()
    @State private var page = PageParts()

    /// The page begins at the part `begins`, and without one where `position` says. `found` is the part with a found word. It
    /// exists wherever it is, so that the page can go straight to the word. `reading` hears which part the person reads. `head`
    /// stands above the first part, like the key for earlier messages.
    public init(
        parts: [ConversationPart<Row>], following: Bool, position: Binding<ScrollPosition>, begins: String? = nil, found: String? = nil,
        arrives: AnyTransition = .opacity, reading: @escaping (String) -> Void = { _ in },
        @ContentBuilder head: () -> Head, @ContentBuilder content: @escaping (ConversationPart<Row>) -> Content,
    ) {
        self.parts = parts
        self.following = following
        _position = position
        self.begins = begins
        self.found = found
        self.arrives = arrives
        self.reading = reading
        self.head = head()
        self.content = content
    }

    public var body: some View {
        let newest = newest
        VStack(alignment: .leading, spacing: 0) {
            VStack(spacing: 0) { head }.onGeometryChange(for: CGFloat.self) { $0.size.height } action: { told(head: $0) }
            ForEach(parts.enumerated(), id: \.element.id) { index, part in
                PartOrSpace(state: page[part], stays: index >= newest || part.id == found, before: index > 0 ? parts[index - 1].id : nil) {
                    content(part)
                } told: { told($0, of: part, joined: $1) }
                    .environment(\.rowName, part.id)
                    .id(part.id).transition(arrives)
            }
        }
        .environment(\.rowStates, opened)
        .onGeometryChange(for: CGRect.self) { $0.bounds(of: .scrollView(axis: .vertical)) ?? .zero } action: { sight in
            guard page.sight != .zero else { return begin(sight) }
            // The page is where `move` put it, unless somebody scrolled. Only then the person reads something else.
            let scrolled = place?.standsWherePut() != true && abs(sight.minY - page.sight.minY) > 1
            sees(scrolled ? sight : CGRect(origin: page.sight.origin, size: sight.size))
            if scrolled { reads() }
        }
        .onChange(of: parts.map(\.id), came)
        .background { PageMark(place: place) }
    }

    /// Keep enough whole parts at the end to fill the page even when every row is a single step.
    private var newest: Int {
        let enough = Int((pageHeight / 26).rounded(.up))
        var first = parts.count, rows = 0
        while first > 0, rows < enough {
            first -= 1
            rows += parts[first].rows.count
        }
        return first
    }

    /// The page has its layout. It can go somewhere one step later, when its scroll view is on the screen as well.
    private func begin(_ sight: CGRect) {
        sees(sight)
        guard let begins, parts.contains(where: { $0.id == begins }) else { return }
        page.reading = begins
        Task { move(by: page.head + page.top(of: begins, in: parts.map(\.id)) - page.sight.minY) }
    }

    /// Decides for all parts at once, with heights and a place of the page that belong together. A part that looked for itself
    /// would do it while another one has its new height and the page has not moved yet, and come or go for nothing.
    private func sees(_ sight: CGRect) {
        page.sight = sight
        let around = sight.insetBy(dx: 0, dy: -sight.height)
        var top = page.head
        for part in parts {
            let state = page[part], near = top < around.maxY && top + state.height > around.minY
            if near != state.exists { state.exists = near }
            top += state.height
        }
    }

    /// The found word until the person scrolls, else what stands at the upper edge of what is in sight.
    private func reads() {
        var end = page.head
        let upper = parts.first { end += page[$0].height; return end > page.sight.minY }?.id
        let part = position.isPositionedByUser ? upper : found ?? upper
        guard let part, part != page.reading else { return }
        page.reading = part
        reading(part)
    }

    /// A part has another height than the page counted with. The parts below stand somewhere else then, and for somebody who
    /// does not scroll nothing else says so. `joined` when another part came to stand before it: then it changed at its top, as
    /// a message does that no longer begins a group.
    private func told(_ height: CGFloat, of part: ConversationPart<Row>, joined: Bool) {
        let state = page[part], more = height - state.height
        guard more != 0 else { return }
        state.height = height
        // It stands above what the person reads. To the found part Find goes anyway.
        if let reading = page.reading, part.id != found,
           part.id == reading ? joined : parts.prefix(while: { $0.id != reading }).contains(where: { $0.id == part.id })
        {
            move(by: more)
        }
        if !following { sees(page.sight) }
    }

    private func told(head height: CGFloat) {
        let more = height - page.head
        page.head = height
        if page.reading != nil { move(by: more) }
        sees(page.sight)
    }

    /// Other parts are there than before.
    private func came(_ before: [String], _ now: [String]) {
        if let reading = page.reading, let was = before.firstIndex(of: reading) {
            page.reading = before[was...].first(where: now.contains)
            if let kept = page.reading { move(by: page.top(of: kept, in: now) - page.top(of: kept, in: before)) }
        }
        sees(page.sight)
    }

    /// The one way that the page moves by a distance. SwiftUI holds the end by itself, but not while a person scrolls.
    private func move(by points: CGFloat) {
        guard points != 0, !following || position.isPositionedByUser, place?.move(by: points) == true else { return }
        page.sight.origin.y += points
    }
}

/// Where a page stands. What is on it moves it from there.
@MainActor
final class PagePlace {
    var top: CGFloat = 0
    fileprivate weak var mark: PlatformView?
    /// The offset that the page gave itself last.
    private var put: CGFloat?

    /// SwiftUI can only send a page to a place, and does so one step later. That ends its roll, and a finger on the page pulls
    /// it back to where it was. A new offset of the scroll view itself leaves both alone: they go on from there.
    fileprivate func move(by points: CGFloat) -> Bool {
        guard let from = offset else { return false }
        top += points
        offset = from + points
        put = offset
        return true
    }

    /// Nobody scrolled since the page moved itself. When it moves some times in one go, SwiftUI tells each of these places one
    /// after the other while the page stands at the last one already.
    fileprivate func standsWherePut() -> Bool {
        if put != offset { put = nil }
        return put != nil
    }

    #if os(macOS)
        private var offset: CGFloat? {
            get { mark?.enclosingScrollView?.contentView.bounds.minY }
            set {
                guard let newValue, let scrollView = mark?.enclosingScrollView else { return }
                scrollView.contentView.scroll(to: NSPoint(x: scrollView.contentView.bounds.minX, y: newValue))
                scrollView.reflectScrolledClipView(scrollView.contentView)
            }
        }
    #else
        private var offset: CGFloat? {
            get { scrollView?.contentOffset.y }
            set {
                if let newValue { scrollView?.contentOffset.y = newValue }
            }
        }

        private var scrollView: UIScrollView? {
            var view = mark?.superview
            while let around = view, !(around is UIScrollView) { view = around.superview }
            return view as? UIScrollView
        }
    #endif
}

extension EnvironmentValues {
    @Entry var pagePlace: PagePlace?
    @Entry var pageHeight: CGFloat = 0
}

/// Stands behind a page, so that the scroll view around it can be found.
private struct PageMark: LayerRepresentable {
    let place: PagePlace?

    func update(_ view: LayerView, _: EnvironmentValues) {
        place?.mark = view
    }
}

/// The parts of a page by their names, what of it is in sight, and the part that the person reads.
@MainActor
private final class PageParts {
    var sight = CGRect.zero
    var reading: String?
    var head: CGFloat = 0
    private var states: [String: PartState] = [:]

    subscript(part: ConversationPart<some Any>) -> PartState {
        if let state = states[part.id] { return state }
        let state = PartState(height: part.estimate)
        states[part.id] = state
        return state
    }

    func top(of part: String, in parts: [String]) -> CGFloat {
        parts.prefix { $0 != part }.reduce(0) { $0 + (states[$1]?.height ?? 0) }
    }
}

@MainActor
@Observable
private final class PartState {
    /// Not more than a page away from what is in sight.
    var exists = false
    /// The one that it had when it existed last, or its estimate.
    @ObservationIgnored var height: CGFloat

    init(height: CGFloat) {
        self.height = height
    }
}

/// How high a part is, and which one stands before it.
private struct PartShape: Equatable {
    let height: CGFloat
    let before: String?
}

private struct PartOrSpace<Content: View>: View {
    let state: PartState
    let stays: Bool
    let before: String?
    @ContentBuilder let content: () -> Content
    let told: (_ height: CGFloat, _ joined: Bool) -> Void

    var body: some View {
        if stays || state.exists {
            content().onGeometryChange(for: PartShape.self) { [before] in PartShape(height: $0.size.height, before: before) } action: { old, new in
                // It can be a space again already, and that has the height that the page counts with.
                if stays || state.exists { told(new.height, old.before != new.before) }
            }
        } else {
            Color.clear.frame(height: state.height)
        }
    }
}
