import Foundation

/// Carries the messages between the views of the person's notes and their notebook in the runtime.
@MainActor
public final class NotesLink {
    private let commands: CommandSink
    public var onFrame: (String) -> Void = { _ in }

    public init(commands: CommandSink) {
        self.commands = commands
    }

    public func send(_ frame: String) {
        commands.send("notes.send", ["frame": .string(frame)])
    }

    public func receive(_ event: RuntimeEvent) {
        if event.type == "notes.frame", let frame = event.string("frame") {
            onFrame(frame)
        }
    }
}
