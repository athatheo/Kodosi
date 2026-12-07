import Foundation
import KodosiBridge
import KodosiDesign

extension AppModel {
    func viewers(of session: RuntimeSession) -> [AvatarStack.Person] {
        (session.connectedUsers ?? [])
            .filter { $0 != account.userId }
            .map { AvatarStack.Person(id: $0, name: personName($0)) }
    }

    func personName(_ id: String) -> String {
        people.name(of: id, account: account, projects: projects) ?? String(localized: "Guest")
    }

    func sharedNames(of session: RuntimeSession) -> [String] {
        session.sharedWith.map { personName($0) }
    }
}
