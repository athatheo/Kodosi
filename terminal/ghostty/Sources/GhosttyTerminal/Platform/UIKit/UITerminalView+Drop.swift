#if os(iOS)
import UIKit
import UniformTypeIdentifiers

extension UITerminalView: UIDropInteractionDelegate {
    public func dropInteraction(_: UIDropInteraction, canHandle session: any UIDropSession) -> Bool {
        takesDroppedFiles && session.hasItemsConforming(toTypeIdentifiers: [UTType.data.identifier])
    }

    public func dropInteraction(_: UIDropInteraction, sessionDidUpdate _: any UIDropSession) -> UIDropProposal {
        UIDropProposal(operation: takesDroppedFiles ? .copy : .forbidden)
    }

    public func dropInteraction(_: UIDropInteraction, performDrop session: any UIDropSession) {
        guard takesDroppedFiles else { return }
        (delegate as? any TerminalSurfacePasteDelegate)?.terminalDidPasteFiles(session.items.map(\.itemProvider))
    }
}
#endif
