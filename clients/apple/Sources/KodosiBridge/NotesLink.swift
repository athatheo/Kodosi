import Foundation

@MainActor
public final class NotesLink {
    private let commands: CommandSink
    public var onFrame: (String) -> Void = { _ in }
    public var onNotebook: (UInt64?) -> Void = { _ in }

    public init(commands: CommandSink) {
        self.commands = commands
    }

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
