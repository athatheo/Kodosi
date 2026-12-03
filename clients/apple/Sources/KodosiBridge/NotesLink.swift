import Foundation

@MainActor
public final class NotesLink {
    private let commands: CommandSink
    public var onFrame: (String) -> Void = { _ in }
    /// The open notebook as the runtime names it, or none. It is the notebook of the device, whoever is signed in.
    public var onNotebook: (UInt64?) -> Void = { _ in }

    public init(commands: CommandSink) {
        self.commands = commands
    }

    /// The runtime drops what a page sends to a notebook that is no longer open.
    public func send(_ frame: String, to notebook: UInt64) {
        commands.send("notes.send", ["notebook": .uint(notebook), "frame": .string(frame)])
    }

    public func receive(_ event: RuntimeEvent) {
        switch event.type {
        case "notes.frame":
            if let frame = event.string("frame") {
                onFrame(frame)
            }
        case "notes.state":
            onNotebook(try? event.value("notebook"))
        default:
            break
        }
    }
}
