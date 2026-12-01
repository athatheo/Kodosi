import Foundation
import KodosiBridge
import SwiftUI

extension EnvironmentValues {
    /// The folder of the terminal, from which a path in an agent's prose names a file.
    @Entry var proseFolder: String?
    /// The paths of the files that the terminal's canvas shows, whose names in an agent's prose
    /// lead to them.
    @Entry var proseShown: [String] = []
    /// A long press on the message opens its own menu, so its texts do not take the long press.
    @Entry var messageMenu = false
}

extension View {
    /// Selectable text, except in a message whose long press opens the message's own menu.
    func messageTextSelection() -> some View {
        modifier(MessageTextSelection())
    }

    /// Lets a person copy the whole message. On an iPhone or iPad a long press opens the message's
    /// menu, which also selects a part of it or reads it aloud. On a Mac, a bubble with free room
    /// `beside` it shows a key in that room while the pointer is on it, so that the key never
    /// covers a word. A message still being written has no copy yet.
    func copiesMessage(
        _ text: String?, beside: Bool = false,
        preview: some Shape = RoundedRectangle(cornerRadius: Radius.md, style: .continuous),
    ) -> some View {
        modifier(MessageCopy(text: text, beside: beside, preview: AnyShape(preview)))
    }
}

private struct MessageTextSelection: ViewModifier {
    @Environment(\.messageMenu) private var messageMenu

    func body(content: Content) -> some View {
        if messageMenu {
            content
        } else {
            content.textSelection(.enabled)
        }
    }
}

private struct MessageCopy: ViewModifier {
    @Environment(\.theme) private var theme
    let text: String?
    let beside: Bool
    let preview: AnyShape
    #if os(macOS)
        @State private var hovered = false
        /// The key's own width and the gap between it and the bubble.
        private static let room: CGFloat = 28
    #else
        @State private var selecting = false
    #endif

    func body(content: Content) -> some View {
        #if os(macOS)
            if beside, let text {
                // The bubble's frame reaches into the room before it, so that the pointer stays on
                // the message on its way to the key, and the layout gets that room back.
                content
                    .padding(.leading, Self.room)
                    .contentShape(Rectangle())
                    .overlay(alignment: .bottomLeading) {
                        CopyKey(text: text, identifier: "chat.message.copy", size: 22)
                            .padding(.bottom, 5)
                            .opacity(hovered ? 1 : 0)
                            .allowsHitTesting(hovered)
                            .accessibilityHidden(true)
                    }
                    .onHover { hovered = $0 }
                    .padding(.leading, -Self.room)
                    .animation(theme.motion.hover, value: hovered)
                    .accessibilityActions { copyAction }
            } else {
                content.accessibilityActions { copyAction }
            }
        #else
            content
                .environment(\.messageMenu, true)
                .contentShape(.contextMenuPreview, preview)
                .contextMenu {
                    if let text {
                        Button { Pasteboard.copy(text) } label: {
                            Label { Text("Copy", bundle: .module) } icon: { Image(icon: .copy) }
                        }
                        Button { selecting = true } label: {
                            Label { Text("Select text", bundle: .module) } icon: { Image(icon: .focus) }
                        }
                        if MessageReader.shared.reading == text {
                            Button { MessageReader.shared.stop() } label: {
                                Label { Text("Stop reading", bundle: .module) } icon: { Image(icon: .stopCircle) }
                            }
                        } else {
                            Button { MessageReader.shared.read(text) } label: {
                                Label { Text("Read aloud", bundle: .module) } icon: { Image(icon: .speaker) }
                            }
                        }
                    }
                }
                .sheet(isPresented: $selecting) { SelectableTextSheet(text: text ?? "") }
                .accessibilityActions { copyAction }
        #endif
    }

    @ContentBuilder
    private var copyAction: some View {
        if let text {
            Button { Pasteboard.copy(text) } label: { Text("Copy", bundle: .module) }
        }
    }
}

/// A key that copies words, and shows for a moment that it did.
struct CopyKey: View {
    let text: String
    let identifier: String
    var size: CGFloat = 24
    @State private var copied = false

    var body: some View {
        IconButton(
            title: copied ? "Copied" : "Copy", bundle: .module, symbol: copied ? .check : .copy,
            identifier: identifier, size: size, active: copied,
        ) {
            Pasteboard.copy(text)
            copied = true
        }
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(2))
            copied = false
        }
    }
}

/// The keys under the last words of a turn: one copies the words and, on an iPhone or iPad, one
/// reads them aloud. They stand at the start of the words, with their signs on the words' edge.
struct MessageKeys: View {
    let text: String
    /// The row of the words, which tells the keys of one turn from those of another.
    let row: String
    #if os(iOS)
        private static let size: CGFloat = 30
    #else
        private static let size: CGFloat = 24
    #endif

    var body: some View {
        HStack(spacing: 2) {
            CopyKey(text: text, identifier: "chat.message.copy.\(row)", size: Self.size)
            #if os(iOS)
                let reading = MessageReader.shared.reading == text
                IconButton(
                    title: reading ? "Stop reading" : "Read aloud", bundle: .module, symbol: reading ? .stop.fill : .speaker,
                    identifier: "chat.message.read.\(row)", size: Self.size, active: reading,
                ) {
                    if reading {
                        MessageReader.shared.stop()
                    } else {
                        MessageReader.shared.read(text)
                    }
                }
            #endif
        }
        .padding(.leading, -Self.size * 0.28)
    }
}

struct PersonBubble: View {
    @Environment(\.theme) private var theme
    let text: String
    /// The agents and people that the words name with `@`, drawn as chips.
    var targets: [ProjectMention] = []
    /// The pictures that came with the words, and the names of the other files.
    var pictures: [ChatPicture] = []
    var files: [String] = []
    var copies = false

    var body: some View {
        HStack(spacing: 0) {
            Spacer(minLength: 56)
            let bubble = VStack(alignment: .trailing, spacing: 6) {
                if !pictures.isEmpty {
                    // As far from the bubble's sides as from its top, with corners that follow the bubble's.
                    MessagePictures(pictures: pictures).padding(.horizontal, -4)
                }
                if !text.isEmpty {
                    ProjectMessageText(text: text, targets: targets)
                        .appTextStyle(.body).lineSpacing(2).foregroundStyle(theme.colors.ink).messageTextSelection()
                }
                if !files.isEmpty {
                    MessageFiles(files: files)
                }
            }
            .projectBubble()
            if copies, !text.isEmpty {
                bubble.copiesMessage(text, beside: true, preview: ProjectBubble())
            } else {
                bubble
            }
        }
    }
}

struct FollowsEnd: ViewModifier {
    @Binding var following: Bool
    @Binding var position: ScrollPosition
    @Binding var viewport: CGFloat
    @State private var phase = ScrollPhase.idle
    @State private var aim: CGFloat?

    func body(content: Content) -> some View {
        content
            .scrollPosition($position)
            .defaultScrollAnchor(.bottom, for: .initialOffset)
            .onScrollGeometryChange(for: ScrollGeometry.self) { $0 } action: { old, new in
                viewport = new.containerSize.height
                let end = max(0, new.contentSize.height - new.containerSize.height)
                let offset = new.contentOffset.y + new.contentInsets.top
                if new.contentSize != old.contentSize || new.containerSize != old.containerSize || new.contentInsets != old.contentInsets {
                    if following, abs(offset - end) > 0.5 {
                        scroll(to: end)
                    }
                } else if following, let aim, abs(offset - aim) < 0.5, abs(offset - end) > 0.5 {
                    // Re-scroll if our previous scroll target landed after content grew further.
                    scroll(to: end)
                } else if offset >= end - 40 {
                    following = true
                } else if old.contentOffset.y - new.contentOffset.y > Self.leaves(phase) {
                    following = false
                }
            }
            .onScrollPhaseChange { _, new in phase = new }
    }

    private func scroll(to end: CGFloat) {
        aim = end
        withTransaction(\.disablesAnimations, true) { position.scrollTo(y: end) }
    }

    /// Minimum upward delta to disengage auto-follow. Touch scrolling always enters an active
    /// phase, whereas macOS wheel scrolling fires during `.idle`. Ignoring `.idle` on iOS keeps
    /// keyboard animations and programmatic scrolls from breaking follow mode.
    private static func leaves(_ phase: ScrollPhase) -> CGFloat {
        switch phase {
        case .tracking, .interacting, .decelerating:
            0.5
        case .idle:
            #if os(iOS)
                .infinity
            #else
                8
            #endif
        default:
            .infinity
        }
    }
}

extension View {
    func followsEnd(_ following: Binding<Bool>, position: Binding<ScrollPosition>, viewport: Binding<CGFloat>) -> some View {
        modifier(FollowsEnd(following: following, position: position, viewport: viewport))
    }
}

struct LatestKey: View {
    let action: () -> Void

    var body: some View {
        Button(action: action) { Label { Text("Latest", bundle: .module) } icon: { Image(icon: .arrowDown) } }
            .buttonStyle(.kodosi(.secondary, size: .small)).padding(8)
            .transition(.move(edge: .bottom).combined(with: .opacity))
    }
}
