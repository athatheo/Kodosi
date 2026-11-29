import Foundation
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

    /// Lets a person copy the whole message: on a Mac with a key that shows while the pointer is on
    /// it, on an iPhone or iPad from the menu of a long press, which also selects a part of it or
    /// reads it aloud. A message still being written has no copy yet. An answer has the key at its
    /// bottom, where a reader of a long one ends up.
    func copiesMessage(
        _ text: String?, at edge: VerticalEdge = .top,
        preview: some Shape = RoundedRectangle(cornerRadius: Radius.md, style: .continuous),
    ) -> some View {
        modifier(MessageCopy(text: text, edge: edge, preview: AnyShape(preview)))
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
    let edge: VerticalEdge
    let preview: AnyShape
    #if os(macOS)
        @State private var hovered = false
    #else
        @State private var selecting = false
    #endif

    func body(content: Content) -> some View {
        #if os(macOS)
            content
                .contentShape(Rectangle())
                .overlay(alignment: edge == .top ? .topTrailing : .bottomTrailing) {
                    if hovered, let text {
                        MessageCopyKey(text: text)
                            .offset(y: edge == .top ? -10 : 10)
                            .transition(.opacity.combined(with: .scale(scale: 0.94, anchor: .trailing)))
                    }
                }
                .onHover { hovered = $0 }
                .animation(theme.motion.hover, value: hovered)
                .accessibilityActions { copyAction }
        #else
            content
                .environment(\.messageMenu, true)
                .contentShape(.contextMenuPreview, preview)
                .contextMenu {
                    if let text {
                        Button { Pasteboard.copy(text) } label: {
                            Label { Text("Copy", bundle: .module) } icon: { Image(systemName: "doc.on.doc") }
                        }
                        Button { selecting = true } label: {
                            Label { Text("Select text", bundle: .module) } icon: { Image(systemName: "selection.pin.in.out") }
                        }
                        if MessageReader.shared.reading == text {
                            Button { MessageReader.shared.stop() } label: {
                                Label { Text("Stop reading", bundle: .module) } icon: { Image(systemName: "stop.circle") }
                            }
                        } else {
                            Button { MessageReader.shared.read(text) } label: {
                                Label { Text("Read aloud", bundle: .module) } icon: { Image(systemName: "speaker.wave.2") }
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

#if os(macOS)
    private struct MessageCopyKey: View {
        @Environment(\.theme) private var theme
        let text: String
        @State private var copied = false

        var body: some View {
            IconButton(
                title: copied ? "Copied" : "Copy", bundle: .module, symbol: copied ? "checkmark" : "doc.on.doc",
                identifier: "chat.message.copy", size: 24, active: copied,
            ) {
                Pasteboard.copy(text)
                copied = true
            }
            .padding(2)
            .raisedCapsule(fill: theme.colors.lifted, elevation: .lifted)
        }
    }
#endif

struct PersonBubble: View {
    @Environment(\.theme) private var theme
    let text: String
    /// The agents and people that the words name with `@`, drawn as chips.
    var targets: [ProjectMention] = []
    /// The pictures that came with the words.
    var pictures = 0
    var copies = false

    var body: some View {
        HStack(spacing: 0) {
            Spacer(minLength: 56)
            let bubble = VStack(alignment: .trailing, spacing: 6) {
                if !text.isEmpty {
                    ProjectMessageText(text: text, targets: targets)
                        .appTextStyle(.body).lineSpacing(2).foregroundStyle(theme.colors.ink).messageTextSelection()
                }
                if pictures > 0 {
                    ChatPictureTiles(count: pictures)
                }
            }
            .projectBubble()
            if copies, !text.isEmpty {
                bubble.copiesMessage(text, preview: ProjectBubble())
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
        Button(action: action) { Label { Text("Latest", bundle: .module) } icon: { Image(systemName: "arrow.down") } }
            .buttonStyle(.kodosi(.secondary, size: .small)).padding(8)
            .transition(.move(edge: .bottom).combined(with: .opacity))
    }
}
