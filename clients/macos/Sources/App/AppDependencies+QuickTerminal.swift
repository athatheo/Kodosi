import AppKit
import Foundation
import KodosiBridge

extension AppDependencies {
    var quickFolder: String? {
        [selectedLocalDirectory, settings.lastWorkingDir, storageBootstrap.defaultWorkingDirectory?.path]
            .compactMap(\.self)
            .first { folder in
                var isFolder: ObjCBool = false
                return FileManager.default.fileExists(atPath: folder, isDirectory: &isFolder) && isFolder.boolValue
            }
    }

    var selectedAgentTerminal: String? {
        workbench.selectedSessionId.flatMap(session).flatMap { $0.kind == .local && $0.program != nil ? $0.id : nil }
    }

    func openQuickTerminal(like: String? = nil) {
        if let event = NSApp?.currentEvent, event.type == .keyDown, event.isARepeat {
            return
        }
        guard !typeAhead.isHolding else { return }
        workbench.launcher = nil
        guard workbench.hasRoom(for: UUID().uuidString) else {
            errorMessage = String(localized: "Six terminals are open. Minimize one to open another.")
            return
        }
        typeAhead.hold()
        let directory = quickFolder
        Task { [weak self] in
            guard let self else { return }
            do {
                try await typeAhead.expect(createSession(directory: directory, like: like))
            } catch {
                typeAhead.drop()
                errorMessage = error.localizedDescription
            }
        }
    }

    /// Shows the terminal on the stage and lets go of the terminal that made room for it.
    func stage(_ id: String, inProject projectId: String? = nil) {
        if let leaving = workbench.showSession(id, inProject: projectId) {
            release(leaving)
        }
    }
}
