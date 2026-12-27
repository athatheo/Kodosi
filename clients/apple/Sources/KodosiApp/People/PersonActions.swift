import KodosiBridge
import KodosiDesign
import SwiftUI

/// What the person can do about someone who bothers them. The view that can ask about it says how.
public struct PersonActions {
    public let block: (PersonEntry) -> Void
    public let report: (PersonEntry) -> Void

    public init(block: @escaping (PersonEntry) -> Void = { _ in }, report: @escaping (PersonEntry) -> Void = { _ in }) {
        self.block = block
        self.report = report
    }
}

public extension EnvironmentValues {
    @Entry var personActions = PersonActions()
}

public extension View {
    /// Asks before it blocks someone, for the views inside.
    func asksBeforeBlocking(_ person: Binding<PersonEntry?>) -> some View {
        modifier(BlockQuestion(person: person))
    }

    /// Asks before it ends a friendship.
    func asksBeforeRemoving(_ friend: Binding<FriendEntry?>) -> some View {
        modifier(FriendRemovalQuestion(friend: friend))
    }
}

public extension PeopleStore {
    /// How many friends there are and who waits. Nothing while there is nobody.
    var facts: String? {
        guard loaded, !friends.isEmpty || !incoming.isEmpty else { return nil }
        let count = Counted.friends(friends.count)
        return incoming.isEmpty ? count : count + " · " + String(localized: "\(incoming.count) waiting")
    }
}

private struct FriendRemovalQuestion: ViewModifier {
    @Environment(PeopleStore.self) private var people
    @Binding var friend: FriendEntry?

    func body(content: Content) -> some View {
        content.confirmationDialog("Remove \(friend?.personName ?? "")?", item: $friend, titleVisibility: .visible) { friend in
            Button("Remove", role: .destructive) { people.remove(friend) }
                .accessibilityIdentifier("people.confirmRemove")
        } message: { _ in
            Text("You stop sharing sessions with each other, and each of you leaves the projects that the other owns. Kodosi does not undo the commands that they already ran.")
        }
    }
}

private struct BlockQuestion: ViewModifier {
    @Environment(PeopleStore.self) private var people
    @Binding var person: PersonEntry?

    func body(content: Content) -> some View {
        content.confirmationDialog("Block \(person?.personName ?? "")?", item: $person, titleVisibility: .visible) { person in
            Button("Block", role: .destructive) { people.block(handle: person.handle) }
        } message: { _ in
            Text("""
            They cannot send you friend requests. If you are friends, you stop sharing sessions with each other, \
            and each of you leaves the projects that the other owns.
            """)
        }
    }
}

#if os(macOS)
    /// Reports a person in the desktop overlay.
    public struct ReportPerson: View {
        @Environment(AppCore.self) private var app
        let person: PersonEntry
        let close: () -> Void

        public init(_ person: PersonEntry, close: @escaping () -> Void) {
            self.person = person
            self.close = close
        }

        public var body: some View {
            ReportForm(target: .person(person)) { id, note in
                try await ReportTarget.person(person).submit(id: id, note: note, via: app.commands)
            } cancel: {
                close()
            } reported: {
                close()
                app.confirm(String(localized: "Kodosi got your report."))
            }
            .onChange(of: app.accountEpoch) { close() }
        }
    }
#else
    public extension View {
        /// Asks about someone for the views inside, on this screen or sheet.
        func asksAboutPeople() -> some View {
            modifier(PersonQuestions()).showsContentReports()
        }
    }

    private struct PersonQuestions: ViewModifier {
        @Environment(\.reportContent) private var report
        @State private var blocking: PersonEntry?

        func body(content: Content) -> some View {
            content
                .environment(\.personActions, PersonActions(block: { blocking = $0 }, report: { report(.person($0), "") }))
                .asksBeforeBlocking($blocking)
        }
    }
#endif
