import KodosiBridge
import KodosiDesign
import SwiftUI

struct DosiCanvas: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let canvas: RuntimeSession

    var body: some View {
        let look: TerminalLook = theme.isDark ? .dark : .light
        ZStack {
            CanvasBody(look: look, seam: 0, depth: 0, radius: Radius.tile)
            CanvasPanel(session: canvas, look: look, wide: true, widen: nil) {
                deps.workbench.dosiCanvasShown = false
            }
            .id(canvas.id)
        }
        .padding(TilingStage.edge)
        .environment(\.canvasPlace, CanvasPlace { shown, section in deps.canvas.open(shown, at: section) })
        .accessibilityIdentifier("dosi.canvas.pane")
    }
}

struct DosiCanvasComputer: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let canvas: RuntimeSession
    @State private var open = false
    @State private var hovered = false

    var body: some View {
        let labels = deps.deviceLabels
        let name = labels.host(canvas)
        Button { open.toggle() } label: {
            HStack(spacing: 5) {
                Image(icon: symbol(of: canvas)).font(scaled: 10.5, weight: .semibold)
                Text(verbatim: name).lineLimit(1).truncationMode(.middle)
                Image(icon: .chevrons).font(scaled: 9, weight: .semibold).foregroundStyle(theme.colors.inkFaint)
            }
            .appTextStyle(.footnote).fontWeight(.medium)
            .foregroundStyle(open || hovered ? theme.colors.ink : theme.colors.inkMuted)
            .padding(.horizontal, 9).controlHeight(24)
            .background { BezelBackground(shape: Capsule(), fill: theme.buttonFace(lit: open || hovered), bezel: .quiet) }
        }
        .buttonStyle(PressScaleStyle())
        .onHover { hovered = $0 }
        .animation(theme.motion.hover, value: hovered)
        .accessibilityLabel(Text("Computer")).accessibilityValue(Text(verbatim: name))
        .accessibilityIdentifier("dosi.canvas.computer")
        .kodosiPopover(isPresented: $open, arrowEdge: .bottom, alignment: .leading) {
            VStack(alignment: .leading, spacing: 1) {
                ForEach(deps.dosi.canvases) { other in
                    Button {
                        open = false
                        deps.workbench.showDosiCanvas(on: other.hostDeviceId)
                    } label: {
                        HStack(spacing: 6) {
                            MenuRow(title: labels.host(other), symbol: symbol(of: other), selected: other.id == canvas.id)
                                .truncationMode(.middle)
                            if other.id != canvas.id, deps.canvas.hasNews(other) {
                                BreathingDot(color: theme.colors.glowOrange, size: 6).padding(.trailing, 6)
                            }
                        }
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("dosi.canvas.computer.\(AccessibilityIdentifier.token(other.id))")
                }
            }
            .padding(6).frame(width: 220)
        }
    }

    private func symbol(of canvas: RuntimeSession) -> KodosiIcon {
        canvas.hostOffline ? .offline : .computer(deps.hostSystem(canvas.hostDeviceId))
    }
}
