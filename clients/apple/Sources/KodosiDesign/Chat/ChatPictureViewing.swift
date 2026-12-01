import KodosiBridge
import SwiftUI

/// A picture of the chat that the viewer goes through, with what the agent said that it shows.
struct ViewerPicture: Identifiable, Equatable {
    let picture: ChatPicture
    let caption: String

    var id: String {
        picture.name
    }
}

extension SessionChat {
    /// The pictures of the chat that open large, each once, in the order of the conversation and
    /// then of the messages that wait.
    var viewerPictures: [ViewerPicture] {
        var seen: Set<String> = []
        var all: [ViewerPicture] = []
        func add(_ pictures: [ChatPicture], caption: String = "") {
            for picture in pictures where !picture.name.isEmpty && seen.insert(picture.name).inserted {
                all.append(ViewerPicture(picture: picture, caption: caption))
            }
        }
        for item in items {
            switch item.body {
            case let .person(said, _): add(said.pictures)
            case let .tool(tool): add(tool.pictures)
            case let .pictures(pictures, text): add(pictures, caption: text)
            case .text, .turn, .note: break
            }
        }
        for queued in queued {
            add(queued.said.pictures)
        }
        return all
    }
}

/// The picture that a person opened large in a chat.
struct ChatPictureOpening: Identifiable, Equatable {
    let id = UUID()
    let name: String
}

extension View {
    /// Shows the picture that a person opened large in `chat`: over the window on a Mac, which hears
    /// it as a preference, and over the whole screen on an iPhone or iPad.
    func showsPictures(of chat: SessionChat, opened: Binding<ChatPictureOpening?>, close: @escaping () -> Void) -> some View {
        modifier(ChatPictureViewerHost(chat: chat, opened: opened, close: close))
    }
}

private struct ChatPictureViewerHost: ViewModifier {
    let chat: SessionChat
    @Binding var opened: ChatPictureOpening?
    let close: () -> Void

    func body(content: Content) -> some View {
        #if os(macOS)
            content.preference(key: ChatPictureViewingKey.self, value: opened.map { opening in
                [ChatPictureViewing(id: opening.id, viewer: AnyView(ChatPictureViewer(chat: chat, start: opening.name, close: close)))]
            } ?? [])
        #else
            content.fullScreenCover(item: $opened) { opening in
                ChatPictureViewer(chat: chat, start: opening.name, close: close)
                    .presentationBackground(.clear)
            }
        #endif
    }
}

#if os(macOS)
    /// The viewer of a chat's pictures that is open in the window, which the window shows over all of
    /// its sessions.
    public struct ChatPictureViewing: Equatable {
        let id: UUID
        let viewer: AnyView

        public static func == (left: Self, right: Self) -> Bool {
            left.id == right.id
        }
    }

    struct ChatPictureViewingKey: PreferenceKey {
        static var defaultValue: [ChatPictureViewing] {
            []
        }

        static func reduce(value: inout [ChatPictureViewing], nextValue: () -> [ChatPictureViewing]) {
            value += nextValue()
        }
    }

    public extension View {
        /// Hears the viewer of pictures that a chat inside opens, and `nil` once it closed.
        func onChatPictureViewing(_ action: @escaping (ChatPictureViewing?) -> Void) -> some View {
            onPreferenceChange(ChatPictureViewingKey.self) { action($0.last) }
        }
    }

    /// Where the window shows the viewer of a chat's pictures.
    public struct ChatPictureLayer: View {
        let viewing: ChatPictureViewing?

        public init(viewing: ChatPictureViewing?) {
            self.viewing = viewing
        }

        public var body: some View {
            if let viewing {
                viewing.viewer.id(viewing.id)
            }
        }
    }
#endif
