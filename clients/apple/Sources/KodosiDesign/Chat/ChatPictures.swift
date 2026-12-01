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

/// What the views of a session's chat need for its pictures: the chat that fetches them, and what
/// opens one large.
struct ChatPictureShow: Equatable {
    let chat: SessionChat
    let open: @MainActor (ChatPicture) -> Void

    static func == (left: Self, right: Self) -> Bool {
        left.chat === right.chat
    }
}

extension EnvironmentValues {
    @Entry var chatPictures: ChatPictureShow?
}

extension ChatPicture {
    /// No side of a picture's room is thinner, so that a long picture stays a mark that opens it.
    private static let thinnest: CGFloat = 24

    /// The room that shows the picture whole within `box`, at most at its own size on a screen of
    /// `scale`, and square while the chat does not know its size. A picture whose bytes the chat never
    /// got keeps a `tile`.
    func room(within box: CGSize, tile: CGFloat, scale: CGFloat) -> CGSize {
        guard !name.isEmpty else { return CGSize(width: tile, height: tile) }
        guard width > 0, height > 0 else {
            let side = min(box.width, box.height)
            return CGSize(width: side, height: side)
        }
        let own = CGSize(width: CGFloat(width) / scale, height: CGFloat(height) / scale)
        let fit = min(1, box.width / own.width, box.height / own.height)
        return CGSize(width: max((own.width * fit).rounded(), Self.thinnest), height: max((own.height * fit).rounded(), Self.thinnest))
    }

    /// The room of the picture in a row of pictures `tall`: as wide as its shape, but at most a few
    /// times as wide as tall, and square while the chat does not know its shape.
    func room(tall side: CGFloat) -> CGSize {
        guard !name.isEmpty, width > 0, height > 0 else { return CGSize(width: side, height: side) }
        let wide = (side * CGFloat(width) / CGFloat(height)).rounded()
        return CGSize(width: min(max(wide, Self.thinnest), side * 4), height: side)
    }
}

/// A picture of the chat in the room that its place keeps for it: the picture once it came, a quiet
/// well until then, and the sign of a picture when the chat cannot show it. It comes only when it is
/// in sight, or nearly, decoded for its room on this screen, and a click opens it large.
struct ChatPictureThumb: View {
    private struct Wanted: Equatable {
        let name: String
        let scale: CGFloat
    }

    /// The picture that came for a name, or `nil` when it did not come.
    private struct Came {
        let name: String
        let image: CGImage?
    }

    @Environment(\.theme) private var theme
    @Environment(\.displayScale) private var scale
    @Environment(\.chatPictures) private var pictures
    let picture: ChatPicture
    let size: CGSize
    var radius = Radius.sm
    /// What the picture shows, which accessibility says in place of "Picture".
    var label = ""
    @State private var came: Came?
    @State private var seen = false

    /// How far beyond the part of the conversation in sight a picture already comes.
    private nonisolated static let ahead: CGFloat = 240

    var body: some View {
        let chat = pictures?.chat
        let opens = chat != nil && !picture.name.isEmpty
        // A view in a list may get another picture in its place, and never shows the one before.
        let came = came?.name == picture.name ? came : nil
        let image = came?.image ?? chat?.keptPicture(picture, small: true)
        Group {
            if opens {
                Button { pictures?.open(picture) } label: { tile(image, sign: came != nil && image == nil) }
                    .buttonStyle(PressScaleStyle(scale: 0.97))
                    .accessibilityLabel(words)
            } else {
                tile(nil, sign: true).accessibilityElement().accessibilityLabel(words)
            }
        }
        .accessibilityAddTraits(.isImage)
        .accessibilityIdentifier(picture.name.isEmpty ? "chat.picture" : "chat.picture.\(picture.name)")
        .animation(theme.motion.fade, value: came != nil)
        .onGeometryChange(for: Bool.self) { proxy in
            guard let sight = proxy.bounds(of: .scrollView) else { return true }
            return sight.insetBy(dx: 0, dy: -Self.ahead).intersects(proxy.frame(in: .local))
        } action: { seen = $0 }
        .onChange(of: seen) { _, seen in
            if !seen {
                self.came = nil
            }
        }
        // A picture waits for the chat's pipe, rather than failing while the pipe comes back.
        .task(id: opens && seen && chat?.linked == true ? Wanted(name: picture.name, scale: scale) : nil) {
            guard let chat, opens, seen else { return }
            let pixels = CGSize(width: size.width * scale, height: size.height * scale)
            let image = await chat.picture(picture, small: true, filling: pixels)
            guard !Task.isCancelled else { return }
            self.came = Came(name: picture.name, image: image)
        }
    }

    private var words: Text {
        label.isEmpty ? Text("Picture", bundle: .module) : Text(verbatim: label)
    }

    /// The picture fills its room, which keeps the room's shape and gives way to a narrower place.
    private func tile(_ image: CGImage?, sign: Bool) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        return WellBackground(shape: shape)
            .aspectRatio(size.width / size.height, contentMode: .fit)
            .frame(idealWidth: size.width, maxWidth: size.width)
            .overlay {
                if let image {
                    Image(decorative: image, scale: 1).resizable().interpolation(.high).scaledToFill()
                        .transition(.opacity)
                } else if sign {
                    ChatPictureSign(side: min(size.width, size.height)).transition(.opacity)
                }
            }
            .clipShape(shape)
            .overlay {
                if image != nil {
                    shape.strokeBorder(theme.colors.hairline, lineWidth: 0.5).transition(.opacity)
                }
            }
            .touchTarget(shape)
    }
}

/// The sign of a picture, in the place of one that the chat cannot show.
struct ChatPictureSign: View {
    @Environment(\.theme) private var theme
    let side: CGFloat

    var body: some View {
        Image(icon: .picture).font(.system(size: min(side * 0.48, 22).rounded(), weight: .medium))
            .foregroundStyle(theme.colors.inkMuted)
    }
}

/// The pictures that came with a person's words: one whole, several as square tiles.
struct MessagePictures: View {
    @Environment(\.displayScale) private var scale
    let pictures: [ChatPicture]

    private static let whole = CGSize(width: 240, height: 180)
    private static let tile: CGFloat = 88

    var body: some View {
        if pictures.count == 1, let picture = pictures.first {
            ChatPictureThumb(picture: picture, size: picture.room(within: Self.whole, tile: Self.tile, scale: scale))
        } else {
            FlowLayout(spacing: 4) {
                ForEach(Array(pictures.enumerated()), id: \.offset) { _, picture in
                    ChatPictureThumb(picture: picture, size: CGSize(width: Self.tile, height: Self.tile))
                }
            }
        }
    }
}

/// The pictures that a step gave the agent, small, once a person opened the step.
struct ChatStepPictures: View {
    let pictures: [ChatPicture]

    private static let tall: CGFloat = 60

    var body: some View {
        FlowLayout(spacing: 6) {
            ForEach(Array(pictures.enumerated()), id: \.offset) { _, picture in
                ChatPictureThumb(picture: picture, size: picture.room(tall: Self.tall), radius: Radius.xs)
            }
        }
    }
}

/// Pictures that the agent made or showed for the people of the chat, with what it said that they
/// show as a quiet caption under them.
struct ChatShownPictures: View {
    @Environment(\.theme) private var theme
    @Environment(\.displayScale) private var scale
    let pictures: [ChatPicture]
    let text: String

    private static let box = CGSize(width: 320, height: 240)
    private static let tile: CGFloat = 88

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            FlowLayout(spacing: 8, alignsTops: true) {
                ForEach(Array(pictures.enumerated()), id: \.offset) { _, picture in
                    ChatPictureThumb(picture: picture, size: picture.room(within: Self.box, tile: Self.tile, scale: scale),
                                     radius: Radius.md, label: text)
                }
            }
            if !text.isEmpty {
                // Each picture says these words to accessibility already.
                Text(verbatim: text).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    .lineLimit(4).textSelection(.enabled).accessibilityHidden(true)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// The pictures that go with the next message, each with a key that takes it out, and a quiet mark
/// for each picture that still gets ready.
struct ChatDraftPictures: View {
    @Environment(\.theme) private var theme
    let chat: SessionChat

    var body: some View {
        SteadyScrollView(.horizontal) {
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
