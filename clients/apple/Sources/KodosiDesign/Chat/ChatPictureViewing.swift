import KodosiBridge
import SwiftUI

struct ViewerPicture: Identifiable, Equatable {
    let picture: ChatPicture
    let caption: String

    var id: String {
        picture.name
    }
}

extension ChatTool {
    var pictureCaption: String {
        pictureTarget.isEmpty ? "" : ChatWords.deed(kind).done(pictureTarget)
    }

    var pictureReference: Bool {
        state == .done && !pictureTarget.isEmpty && pictures.allSatisfy(\.name.isEmpty)
    }

    var detailPictures: [ChatPicture] {
        pictureReference ? [] : pictures
    }
}

extension SessionChat {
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
            case let .tool(tool): add(tool.pictures, caption: tool.pictureCaption)
            case let .pictures(pictures, text): add(pictures, caption: text)
            case .text, .reasoning, .canvasFile, .sources, .turn, .note: break
            }
        }
        for queued in queued {
            add(queued.said.pictures)
        }
        return all
    }
}

struct ChatPictureOpening: Identifiable, Equatable {
    let id = UUID()
    let name: String
}

extension View {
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
            content.fullScreenCover(item: $opened, onDismiss: close) { opening in
                ChatPictureViewer(chat: chat, start: opening.name) {
                    withTransaction(\.disablesAnimations, true) { opened = nil }
                }
                .presentationBackground(.clear)
            }
        #endif
    }
}

#if os(macOS)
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
        func onChatPictureViewing(_ action: @escaping (ChatPictureViewing?) -> Void) -> some View {
            onPreferenceChange(ChatPictureViewingKey.self) { action($0.last) }
        }
    }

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
