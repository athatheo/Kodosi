import KodosiBridge
import SwiftUI
import UniformTypeIdentifiers
#if os(macOS)
    import AppKit
#else
    import PhotosUI
#endif

/// A picture, or a file of one, dropped on the chat.
struct ChatPictureDrop: Transferable {
    let data: Data

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .image) { file in
            try await ChatPictureDrop(data: read(file.file))
        }
        DataRepresentation(importedContentType: .image) { data in
            ChatPictureDrop(data: data)
        }
    }

    @concurrent
    private static func read(_ file: URL) async throws -> Data {
        try Data(contentsOf: file)
    }
}

extension SessionChat {
    /// The person has words to send, or pictures while no question of the agent waits, which only
    /// words answer; pictures that still get ready count.
    var unsent: Bool {
        typed || ((!pictures.isEmpty || preparing > 0) && question == nil)
    }

    /// Send takes the message now: no message is on its way, and the message's pictures are ready.
    var sendable: Bool {
        unsent && canWrite && !sending && (question != nil || preparing == 0)
    }
}

/// The pictures of a message, one tile each.
struct ChatPictureTiles: View {
    @Environment(\.theme) private var theme
    let count: Int
    var size: CGFloat = 26

    var body: some View {
        HStack(spacing: 4) {
            ForEach(0 ..< count, id: \.self) { _ in
                Image(icon: .picture).font(.system(size: (size * 0.48).rounded(), weight: .medium))
                    .foregroundStyle(theme.colors.inkMuted)
                    .frame(width: size, height: size)
                    .well(Radius.xs)
                    .accessibilityLabel(Text("Picture", bundle: .module))
            }
        }
    }
}

/// The pictures that go with the next message, each with a key that takes it out, and a quiet mark
/// for each picture that still gets ready.
struct ChatDraftPictures: View {
    @Environment(\.theme) private var theme
    let chat: SessionChat

    var body: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 10) {
                ForEach(Array(chat.pictures.enumerated()), id: \.element.id) { index, picture in
                    ChatDraftPictureView(picture: picture)
                        .accessibilityIdentifier("chat.draft.picture.\(index)")
                        .overlay(alignment: .topTrailing) {
                            IconButton(title: "Remove", bundle: .module, symbol: .close,
                                       identifier: "chat.draft.picture.remove.\(index)", size: 20)
                            {
                                chat.remove(picture)
                            }
                            .raisedCapsule(fill: theme.colors.lifted, elevation: .lifted)
                            .offset(x: 7, y: -7)
                        }
                }
                ForEach(0 ..< chat.preparing, id: \.self) { index in
                    ChatDraftPictureView(picture: nil)
                        .accessibilityIdentifier("chat.draft.picture.preparing.\(index)")
                }
            }
            .padding(.top, 10).padding(.horizontal, 10).padding(.trailing, 6)
        }
        .scrollIndicators(.hidden)
    }
}

/// A picture of the next message, or the mark of one that still gets ready.
private struct ChatDraftPictureView: View {
    @Environment(\.theme) private var theme
    let picture: ChatDraftPicture?

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.sm, style: .continuous)
        Group {
            if let thumbnail = picture?.thumbnail {
                Image(decorative: thumbnail, scale: 3).resizable().scaledToFill()
            } else if picture == nil {
                Spinner(size: 14)
            } else {
                Image(icon: .picture).foregroundStyle(theme.colors.inkFaint)
            }
        }
        .frame(width: 48, height: 48)
        .clipShape(shape)
        .overlay { shape.strokeBorder(theme.colors.hairline, lineWidth: 0.5) }
        .accessibilityElement()
        .accessibilityLabel(Text("Picture", bundle: .module))
    }
}

#if os(iOS)
    /// Picks pictures from the photo library for the next message.
    struct ChatPictureKey: View {
        @Environment(\.theme) private var theme
        let chat: SessionChat
        @State private var picking = false
        @State private var picked: [PhotosPickerItem] = []

        private var room: Int {
            ChatDraftPicture.most - chat.pictures.count - chat.preparing
        }

        var body: some View {
            let enabled = chat.canWrite && room > 0
            Button { picking = true } label: {
                Image(icon: .picture).font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(enabled ? theme.colors.ink : theme.colors.inkFaint)
                    .frame(width: 30, height: 30)
                    .background { BezelBackground(shape: Circle(), fill: theme.buttonFace(), bezel: .quiet) }
                    .touchTarget()
            }
            .buttonStyle(PressScaleStyle())
            .disabled(!enabled)
            .accessibilityLabel(Text("Add picture", bundle: .module))
            .accessibilityIdentifier("chat.picture.add")
            // The photo as the library keeps it, often HEIC, which the chat makes smaller itself,
            // faster than the picker turns the whole photo into a JPEG first.
            .photosPicker(isPresented: $picking, selection: $picked, maxSelectionCount: max(1, room), matching: .images,
                          preferredItemEncoding: .current)
            .onChange(of: picked) { _, items in
                guard !items.isEmpty else { return }
                picked = []
                for item in items {
                    chat.attach { try await item.loadTransferable(type: Data.self) }
                }
            }
        }
    }
#endif

extension View {
    /// A picture dropped on the chat goes with the next message.
    func takesPictures(_ chat: SessionChat) -> some View {
        modifier(ChatPictureDropping(chat: chat))
    }
}

private struct ChatPictureDropping: ViewModifier {
    let chat: SessionChat
    @State private var targeted = false

    func body(content: Content) -> some View {
        content
            .overlay { DropSlot(radius: Radius.lg, shown: targeted).padding(6) }
            .dropDestination(for: ChatPictureDrop.self) { pictures, _ in
                guard chat.canWrite else { return false }
                for picture in pictures {
                    let data = picture.data
                    chat.attach { data }
                }
                return true
            } isTargeted: { targeted = $0 && chat.canWrite }
    }
}

#if os(macOS)
    /// Paste in the composer adds the pictures on the pasteboard to the next message: picture files,
    /// or a picture without words. Words paste into the draft as usual.
    struct ChatPicturePaste: ViewModifier {
        let chat: SessionChat
        let focused: Bool
        @State private var monitor: Any?
        /// The key of V on a US keyboard, where macOS takes ⌘V from a layout that writes no Latin letters.
        private static let keyOfV: UInt16 = 9

        func body(content: Content) -> some View {
            content
                // The text field takes Paste itself, so a monitor sees the key first, while the
                // composer has the focus.
                .onChange(of: focused, initial: true) { _, focused in
                    stop()
                    if focused {
                        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [chat] event in
                            guard Self.pastes(event), chat.canWrite, let pictures = Self.pictures(on: .general)
                            else { return event }
                            for picture in pictures {
                                chat.attach(picture)
                            }
                            return nil
                        }
                    }
                }
                .onDisappear(perform: stop)
        }

        private func stop() {
            if let monitor {
                NSEvent.removeMonitor(monitor)
            }
            monitor = nil
        }

        /// ⌘V with Caps Lock on or off, in every keyboard layout.
        static func pastes(_ event: NSEvent) -> Bool {
            guard event.modifierFlags.intersection([.command, .control, .option, .shift]) == .command,
                  let key = event.charactersIgnoringModifiers?.lowercased()
            else { return false }
            return key == "v" || event.keyCode == keyOfV && !key.allSatisfy(\.isASCII)
        }

        /// What reads each picture on the pasteboard off the main thread: picture files, or pictures
        /// without words.
        static func pictures(on board: NSPasteboard) -> [@Sendable @concurrent () async throws -> Data?]? {
            let files = board.readObjects(forClasses: [NSURL.self], options: [
                .urlReadingFileURLsOnly: true, .urlReadingContentsConformToTypes: [UTType.image.identifier],
            ]) as? [URL] ?? []
            if !files.isEmpty {
                return files.map { file in { try Data(contentsOf: file) } }
            }
            guard board.string(forType: .string) == nil else { return nil }
            let kinds: [NSPasteboard.PasteboardType] = [
                .png, .init(UTType.jpeg.identifier), .init(UTType.gif.identifier),
                .init(UTType.webP.identifier), .init(UTType.heic.identifier), .tiff,
            ]
            let pictures = (board.pasteboardItems ?? []).compactMap { item in
                kinds.lazy.compactMap { item.data(forType: $0) }.first
            }
            return pictures.isEmpty ? nil : pictures.map { data in { data } }
        }
    }
#endif
