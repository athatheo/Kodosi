import Foundation
@testable import KodosiBridge
import Testing

@Test func `usage keeps different periods for the same scope`() throws {
    let data = Data(#"""
    [
        {"scope":"Fast","minutes":15,"level":"near","used":99,"resetsAtMs":1},
        {"scope":"Fast","minutes":10080,"level":"normal","used":25}
    ]
    """#.utf8)
    let limits = try JSONDecoder().decode([UsageLimit].self, from: data)
    #expect(Set(limits.map(\.id)).count == 2)
    #expect(limits[0].window.contains("15"))
    #expect(limits[0].spoken.contains("15"))
    #expect(limits[1].window != limits[0].window)
    #expect(UsageLimit.nearest(of: limits) == limits[1])
}
