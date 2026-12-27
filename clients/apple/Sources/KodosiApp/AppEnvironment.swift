import KodosiBridge
import SwiftUI

public extension View {
    /// Puts the app's core and its shared stores into the environment of the views below. A view takes the store that
    /// it shows, or the core when it needs more.
    func appCore(_ core: AppCore) -> some View {
        showsContentReports()
            .environment(core)
            .environment(core.account)
            .environment(core.people)
            .environment(core.projects)
            .environment(core.sessions)
            .environment(core.dosi)
            .environment(core.power)
    }
}
