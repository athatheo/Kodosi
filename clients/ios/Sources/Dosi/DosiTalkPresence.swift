@preconcurrency import ActivityKit
import Foundation

enum DosiTalkPresence {
    static func show() {
        let content = ActivityContent(state: DosiTalkActivity.ContentState(), staleDate: nil)
        _ = try? Activity.request(attributes: DosiTalkActivity(started: .now), content: content)
    }

    /// Ends the ones that are on the lock screen now, so not the one of a talk that starts after this call.
    @discardableResult
    static func end() -> Task<Void, Never> {
        let shown = Activity<DosiTalkActivity>.activities
        return Task {
            for activity in shown {
                await activity.end(nil, dismissalPolicy: .immediate)
            }
        }
    }
}
