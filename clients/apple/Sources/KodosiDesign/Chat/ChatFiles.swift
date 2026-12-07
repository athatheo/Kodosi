import KodosiBridge
import SwiftUI
import UniformTypeIdentifiers
#if os(macOS)
    import AppKit
#else
    import PhotosUI
#endif

extension SessionChat {
    var unsent: Bool {
        typed || ((quote != nil || !pictures.isEmpty || !files.isEmpty || preparing > 0) && question == nil)
    }

    var sendable: Bool {
        unsent && canWrite && !sending && (question != nil || preparing == 0)
    }

    var room: Int {
        Self.mostFiles - pictures.count - files.count - preparing
    }

    func attach(_ items: [NSItemProvider]) -> Bool {
        var took = false
        for item in items {
            #if os(macOS)
                if item.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
                    attach(file: { try await item.file() }, copied: false)
                    took = true
                    continue
                }
            #else
                if item.pictureType == nil, item.fileType != nil {
                    attach(file: { try await FileCopy.make(of: item) }, copied: true)
                    took = true
                    continue
                }
            #endif
            if item.pictureType != nil {
                attach { try await FileCopy.picture(of: item) }
                took = true
            }
        }
        return took
    }
}

#if os(macOS)
    private extension NSItemProvider {
        func file() async throws -> URL {
            try await withCheckedThrowingContinuation { answer in
                _ = loadObject(ofClass: URL.self) { url, error in
                    answer.resume(with: Result {
                        guard let url, url.isFileURL else { throw error ?? CocoaError(.fileReadUnknown) }
                        return url
                    })
                }
            }
        }
    }
#endif

struct MessageFiles: View {
    @Environment(\.theme) private var theme
    let files: [String]
    var size: CGFloat = 26

    var body: some View {
        FlowLayout(spacing: 4) {
            ForEach(Array(files.enumerated()), id: \.offset) { _, name in
                HStack(spacing: 5) {
                    FileIcon(name: name, kind: .page, size: (size * 0.62).rounded())
                    Text(verbatim: name).appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                        .lineLimit(1).truncationMode(.middle)
                }
                .padding(.leading, 5).padding(.trailing, 8)
                .frame(height: size).frame(maxWidth: 200)
                .well(Radius.xs)
                .accessibilityElement(children: .combine)
            }
        }
    }
}

struct ChatDraftFiles: View {
    @Environment(\.theme) private var theme
    let chat: SessionChat

    var body: some View {
        SteadyScrollView(.horizontal) {
            HStack(spacing: 10) {
                ForEach(Array(chat.pictures.enumerated()), id: \.element.id) { index, picture in
                    ChatDraftPictureView(picture: picture)
                        .accessibilityIdentifier("chat.draft.picture.\(index)")
                        .overlay(alignment: .topTrailing) {
                            removeKey("chat.draft.picture.remove.\(index)") { chat.remove(picture) }
                        }
                }
                ForEach(Array(chat.files.enumerated()), id: \.element.id) { index, file in
                    ChatDraftFileView(file: file)
                        .accessibilityIdentifier("chat.draft.file.\(index)")
                        .overlay(alignment: .topTrailing) {
                            removeKey("chat.draft.file.remove.\(index)") { chat.remove(file) }
                        }
                }
                ForEach(0 ..< chat.preparing, id: \.self) { index in
                    ChatDraftPictureView(picture: nil)
                        .accessibilityIdentifier("chat.draft.preparing.\(index)")
                }
            }
            .padding(.top, 10).padding(.horizontal, 10).padding(.trailing, 6)
        }
        .scrollIndicators(.hidden)
    }

    private func removeKey(_ identifier: String, action: @escaping () -> Void) -> some View {
        IconButton(title: "Remove", bundle: .module, symbol: .close, identifier: identifier, size: 20, action: action)
            .raisedCapsule(fill: theme.colors.lifted, elevation: .lifted)
            .offset(x: 7, y: -7)
    }
}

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
        .accessibilityLabel(picture == nil ? Text("Getting ready", bundle: .module) : Text("Picture", bundle: .module))
    }
}

private struct ChatDraftFileView: View {
    @Environment(\.theme) private var theme
    let file: ChatDraftFile

    var body: some View {
        HStack(spacing: 7) {
            FileIcon(name: file.name, kind: .page, size: 26)
            Text(verbatim: file.name).appTextStyle(.caption).foregroundStyle(theme.colors.ink)
                .lineLimit(2).truncationMode(.middle)
        }
        .padding(.leading, 8).padding(.trailing, 12)
        .frame(height: 48).frame(maxWidth: 160, alignment: .leading)
        .well(Radius.sm)
        .accessibilityElement(children: .combine)
    }
}

#if os(iOS)
    struct ChatAttachKey: View {
        @Environment(\.theme) private var theme
        let chat: SessionChat
        @State private var pickingPhotos = false
        @State private var pickingFiles = false
        @State private var picked: [PhotosPickerItem] = []

        var body: some View {
            let enabled = chat.canWrite && chat.room > 0
            Menu {
                Button { pickingPhotos = true } label: {
                    Label { Text("Photos", bundle: .module) } icon: { Image(icon: .picture) }
                }
                Button { pickingFiles = true } label: {
                    Label { Text("Files", bundle: .module) } icon: { Image(icon: .folder) }
                }
            } label: {
                Image(icon: .add).font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(enabled ? theme.colors.ink : theme.colors.inkFaint)
                    .frame(width: 30, height: 30)
                    .background { BezelBackground(shape: Circle(), fill: theme.buttonFace(), bezel: .quiet) }
                    .touchTarget()
            }
            .menuStyle(.button)
            .buttonStyle(PressScaleStyle())
            .disabled(!enabled)
            .accessibilityLabel(Text("Attach", bundle: .module))
            .accessibilityIdentifier("chat.attach")
            .photosPicker(isPresented: $pickingPhotos, selection: $picked, maxSelectionCount: max(1, chat.room), matching: .images,
                          preferredItemEncoding: .current)
            .onChange(of: picked) { _, items in
                guard !items.isEmpty else { return }
                picked = []
                for item in items {
                    chat.attach { try await item.loadTransferable(type: Data.self) }
                }
            }
            .fileImporter(isPresented: $pickingFiles, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
                for file in (try? result.get()) ?? [] {
                    chat.attach(file: { try await FileCopy.make(of: file) }, copied: true)
                }
            }
        }
    }
#endif

extension View {
    func takesFiles(_ chat: SessionChat) -> some View {
        modifier(ChatFileDropping(chat: chat))
    }
}

private struct ChatFileDropping: ViewModifier {
    #if os(macOS)
        private static let kinds: [UTType] = [.fileURL, .image]
    #else
        private static let kinds: [UTType] = [.data]
    #endif
    let chat: SessionChat
    @State private var targeted = false

    func body(content: Content) -> some View {
        content
            .overlay { DropSlot(radius: Radius.lg, shown: targeted).padding(6) }
            .onDrop(of: Self.kinds, isTargeted: Binding(get: { targeted }, set: { targeted = $0 && chat.canWrite })) { items in
                chat.canWrite && chat.attach(items)
            }
    }
}

#if os(macOS)
    struct ChatFilePaste: ViewModifier {
        let chat: SessionChat
        let focused: Bool
        @State private var monitor: Any?
        private static let keyOfV: UInt16 = 9

        func body(content: Content) -> some View {
            content
                .onChange(of: focused, initial: true) { _, focused in
                    stop()
                    if focused {
                        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [chat] event in
                            guard Self.pastes(event), chat.canWrite, Self.attach(from: .general, to: chat) else { return event }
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

        static func pastes(_ event: NSEvent) -> Bool {
            guard event.modifierFlags.intersection([.command, .control, .option, .shift]) == .command,
                  let key = event.charactersIgnoringModifiers?.lowercased()
            else { return false }
            return key == "v" || event.keyCode == keyOfV && !key.allSatisfy(\.isASCII)
        }

        static func attach(from board: NSPasteboard, to chat: SessionChat) -> Bool {
            let files = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
            for file in files {
                chat.attach(file: { file }, copied: false)
            }
            if !files.isEmpty {
                return true
            }
            guard board.string(forType: .string) == nil else { return false }
            let kinds: [NSPasteboard.PasteboardType] = [
                .png, .init(UTType.jpeg.identifier), .init(UTType.gif.identifier),
                .init(UTType.webP.identifier), .init(UTType.heic.identifier), .tiff,
            ]
            let pictures = (board.pasteboardItems ?? []).compactMap { item in
                kinds.lazy.compactMap { item.data(forType: $0) }.first
            }
            for picture in pictures {
                chat.attach { picture }
            }
            return !pictures.isEmpty
        }
    }
#endif
