import SwiftUI

struct SessionRoute: Hashable {
    let sessionId: String
}

struct ProjectRoute: Hashable {
    let projectId: String
}

struct OpenRouteAction: Equatable {
    private var stack: AnyHashable?
    private var push: (any Hashable) -> Void = { _ in }

    init() {}

    /// Opens a page over the pages of `stack`, which names one key of the bar.
    init(in stack: some Hashable, push: @escaping (any Hashable) -> Void) {
        self.stack = stack
        self.push = push
    }

    func callAsFunction(_ route: some Hashable) {
        push(route)
    }

    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.stack == rhs.stack
    }
}

extension EnvironmentValues {
    @Entry var openRoute = OpenRouteAction()
}
