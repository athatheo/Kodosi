import SwiftUI

nonisolated struct SessionTileID: LayoutValueKey {
    static let defaultValue: String? = nil
}

nonisolated struct SessionTileVisibility: LayoutValueKey {
    static let defaultValue = true
}

nonisolated struct SessionTilesLayout: Layout {
    func makeCache(subviews _: Subviews) -> [String: CGSize] {
        [:]
    }

    func updateCache(_ cache: inout [String: CGSize], subviews: Subviews) {
        let live = Set(subviews.compactMap { $0[SessionTileID.self] })
        cache = cache.filter { live.contains($0.key) }
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews _: Subviews, cache _: inout [String: CGSize]) -> CGSize {
        proposal.replacingUnspecifiedDimensions(by: CGSize(width: 800, height: 600))
    }

    /// SwiftUI's own answer places every tile again each time a view around the stage measures itself.
    func explicitAlignment(
        of _: HorizontalAlignment, in _: CGRect, proposal _: ProposedViewSize, subviews _: Subviews, cache _: inout [String: CGSize],
    ) -> CGFloat? {
        nil
    }

    func explicitAlignment(
        of _: VerticalAlignment, in _: CGRect, proposal _: ProposedViewSize, subviews _: Subviews, cache _: inout [String: CGSize],
    ) -> CGFloat? {
        nil
    }

    func placeSubviews(in bounds: CGRect, proposal _: ProposedViewSize, subviews: Subviews, cache: inout [String: CGSize]) {
        let visible = subviews.indices.filter { subviews[$0][SessionTileVisibility.self] }
        let frames = Self.frames(count: visible.count, in: bounds)
        for (index, frame) in zip(visible, frames) {
            if let id = subviews[index][SessionTileID.self] {
                cache[id] = frame.size
            }
            subviews[index].place(at: frame.origin, anchor: .topLeading, proposal: ProposedViewSize(frame.size))
        }
        for index in subviews.indices where !subviews[index][SessionTileVisibility.self] {
            let size = subviews[index][SessionTileID.self].flatMap { cache[$0] } ?? bounds.size
            subviews[index].place(at: CGPoint(x: bounds.maxX + 10000, y: bounds.maxY + 10000), anchor: .topLeading,
                                  proposal: ProposedViewSize(size))
        }
    }

    enum Direction {
        case left, right, up, down
    }

    static func neighbor(of index: Int, count: Int, in bounds: CGRect, _ direction: Direction) -> Int? {
        let frames = frames(count: count, in: bounds)
        guard frames.indices.contains(index) else { return nil }
        let from = frames[index]
        func ahead(_ frame: CGRect) -> CGFloat? {
            let distance = switch direction {
            case .left: from.minX - frame.maxX
            case .right: frame.minX - from.maxX
            case .up: from.minY - frame.maxY
            case .down: frame.minY - from.maxY
            }
            return distance >= 0 ? distance : nil
        }
        func offset(_ frame: CGRect) -> CGFloat {
            switch direction {
            case .left, .right: abs(frame.midY - from.midY)
            case .up, .down: abs(frame.midX - from.midX)
            }
        }
        return frames.indices
            .compactMap { candidate in ahead(frames[candidate]).map { (candidate, $0, offset(frames[candidate])) } }
            .min { ($0.1, $0.2) < ($1.1, $1.2) }?.0
    }

    static func frames(count: Int, in bounds: CGRect) -> [CGRect] {
        guard count > 0 else { return [] }
        let gap: CGFloat = 6
        let maxColumns = min(count, max(1, Int((bounds.width + gap) / 400)))
        let columns = (1 ... maxColumns).min { lhs, rhs in
            func penalty(_ columns: Int) -> CGFloat {
                let rows = (count + columns - 1) / columns
                let width = max(1, (bounds.width - CGFloat(columns - 1) * gap) / CGFloat(columns))
                let height = max(1, (bounds.height - CGFloat(rows - 1) * gap) / CGFloat(rows))
                return abs(log(width / height / 1.5))
            }
            return penalty(lhs) < penalty(rhs)
        } ?? 1
        let rows = (count + columns - 1) / columns
        let height = max(1, (bounds.height - CGFloat(rows - 1) * gap) / CGFloat(rows))
        return (0 ..< count).map { index in
            let row = index / columns
            let rowCount = min(columns, count - row * columns)
            let width = max(1, (bounds.width - CGFloat(rowCount - 1) * gap) / CGFloat(rowCount))
            return CGRect(x: bounds.minX + CGFloat(index % columns) * (width + gap),
                          y: bounds.minY + CGFloat(row) * (height + gap), width: width, height: height)
        }
    }
}
