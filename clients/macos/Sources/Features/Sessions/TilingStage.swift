import KodosiBridge
import KodosiDesign
import SwiftUI

struct TilingStage: View {
    static let edge: CGFloat = 6

    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Bindable var workbench: WorkbenchState
    @State private var dropTarget: String?

    private var presentedSessionIds: [String] {
        workbench.stagedSessionIds.filter { deps.session($0).map { $0.status != .closing } == true }
    }

    private var canvasSession: RuntimeSession? {
        workbench.canvasSessionId.flatMap { id in
            presentedSessionIds.contains(id) ? deps.session(id) : nil
        }
    }

    private var activeSession: RuntimeSession? {
        let presented: (String) -> RuntimeSession? = { id in
            presentedSessionIds.contains(id) ? deps.session(id) : nil
        }
        return canvasSession
            ?? workbench.focusedSessionId.flatMap(presented)
            ?? workbench.selectedSessionId.flatMap(presented)
            ?? presentedSessionIds.first.flatMap(deps.session)
    }

    private var canvasLook: TerminalLook {
        activeSession?.terminalLook ?? .dark
    }

    var body: some View {
        if presentedSessionIds.isEmpty {
            StageOverview().transition(.opacity)
                .onGeometryChange(for: CGSize.self, of: \.size) { size in
                    workbench.tileRoom = CGSize(width: size.width - 2 * Self.edge, height: size.height - 2 * Self.edge)
                }
        } else {
            let alone = workbench.focusedSessionId != nil || presentedSessionIds.count == 1
            let hide: @MainActor () -> Void = {
                workbench.canvasSessionId.map(deps.canvas.closeCanvas)
                workbench.hideCanvas()
            }
            CanvasStage(canvas: canvasSession, look: canvasLook, wide: $workbench.canvasWide,
                        width: $workbench.canvasWidth, always: alone,
                        chat: activeSession.map(workbench.showsChat) ?? false,
                        isFocused: canvasSession.map { workbench.focusedSessionId == $0.id } ?? false,
                        hide: hide)
            {
                tiles(alone: alone).onGeometryChange(for: CGSize.self, of: \.size) { workbench.tileRoom = $0 }
            }
            .padding(Self.edge)
            .environment(\.canvasPlace, CanvasPlace(open: canvasSession?.id, show: { session, section in
                workbench.openCanvas(session.id, at: section)
            }, hide: hide))
            .animation(theme.motion.snappy, value: dropTarget)
        }
    }

    private func tiles(alone: Bool) -> some View {
        SessionTilesLayout {
            ForEach(presentedSessionIds, id: \.self) { id in
                if let session = deps.session(id) {
                    let visible = workbench.focusedSessionId == nil || workbench.focusedSessionId == id
                    SessionTileView(session: session, isFocused: workbench.focusedSessionId == id)
                        .disabled(!visible)
                        .layoutValue(key: SessionTileID.self, value: id)
                        .layoutValue(key: SessionTileVisibility.self, value: visible)
                        .opacity(visible ? 1 : 0).allowsHitTesting(visible).accessibilityHidden(!visible)
                        .transaction(value: visible) { transaction in
                            transaction.animation = nil
                            transaction.disablesAnimations = true
                        }
                        .environment(\.terminalTileVisible, visible)
                        .environment(\.terminalAlone, alone)
                        .terminalScope(session.terminalLook)
                        .overlay {
                            RoundedRectangle(cornerRadius: Radius.tile, style: .continuous)
                                .strokeBorder(theme.colors.accent, lineWidth: 2)
                                .opacity(dropTarget == id ? 1 : 0)
                                .allowsHitTesting(false)
                        }
                        .dropDestination(for: SessionDrag.self) { items, _ in
                            guard let dragged = items.first?.sessionId else { return false }
                            return deps.place(dragged, at: id)
                        } isTargeted: { targeted in
                            if targeted {
                                dropTarget = id
                            } else if dropTarget == id {
                                dropTarget = nil
                            }
                        }
                }
            }
        }
    }
}

struct StageOverview: View {
    @Environment(AppDependencies.self) private var deps

    var body: some View {
        GeometryReader { proxy in
            AgentLauncher(centered: true, focus: deps.workbench.launcherFocus)
                .frame(maxWidth: .infinity)
                .padding(.horizontal, 24)
                .padding(.top, max(40, proxy.size.height / 2 - 150))
        }
    }
}
