import Foundation
import GhosttyKit

func terminalClipboardRequestsPlainText(
    mimeTypes: UnsafePointer<UnsafePointer<CChar>>,
    count: Int
) -> Bool {
    (0..<count).contains { index in
        String(cString: mimeTypes[index]) == "text/plain"
    }
}

func terminalClipboardReport(_ text: String) -> Data {
    Data("\u{1B}]52;c;\(Data(text.utf8).base64EncodedString())\u{1B}\\".utf8)
}

private func copyTerminalAction(_ action: ghostty_action_s) -> TerminalActionSnapshot? {
    switch action.tag {
    case GHOSTTY_ACTION_CELL_SIZE:
        .cellSize(
            width: action.action.cell_size.width,
            height: action.action.cell_size.height
        )
    case GHOSTTY_ACTION_OPEN_URL:
        .openURL(
            kind: TerminalOpenURLKind(action.action.open_url.kind),
            url: copyTerminalBytes(
                action.action.open_url.url,
                length: Int(exactly: action.action.open_url.len) ?? 0
            ) ?? ""
        )
    case GHOSTTY_ACTION_MOUSE_OVER_LINK:
        .mouseOverLink(copyTerminalBytes(
            action.action.mouse_over_link.url,
            length: action.action.mouse_over_link.len
        ))
    case GHOSTTY_ACTION_SELECTION_CHANGED:
        .selectionChanged
    case GHOSTTY_ACTION_MOUSE_SHAPE:
        .mouseShape(action.action.mouse_shape)
    case GHOSTTY_ACTION_MOUSE_VISIBILITY:
        .mouseVisibility(visible: action.action.mouse_visibility == GHOSTTY_MOUSE_VISIBLE)
    default:
        nil
    }
}

private func copyTerminalBytes(
    _ pointer: UnsafePointer<CChar>?,
    length: Int
) -> String? {
    guard let pointer, length > 0 else { return nil }
    let bytes = UnsafeRawBufferPointer(start: pointer, count: length)
    return String(decoding: bytes, as: UTF8.self)
}

private enum TerminalCallbacks {
    static func wakeup(userdata: UnsafeMutableRawPointer?) {
        guard let userdata else { return }
        let controller = Unmanaged<TerminalController>.fromOpaque(userdata)
            .takeUnretainedValue()
        controller.requestTick()
    }

    static func action(
        appPtr: ghostty_app_t,
        target: ghostty_target_s,
        action: ghostty_action_s
    ) -> Bool {
        guard ghostty_app_userdata(appPtr) != nil else { return false }
        guard target.tag == GHOSTTY_TARGET_SURFACE else { return false }
        guard let surfacePtr = target.target.surface else { return false }
        guard let bridgePtr = ghostty_surface_userdata(surfacePtr) else { return false }

        let bridge = Unmanaged<TerminalCallbackBridge>
            .fromOpaque(bridgePtr)
            .takeUnretainedValue()
        guard bridge.currentSession != nil, let snapshot = copyTerminalAction(action) else { return false }
        if Thread.isMainThread, case let .mouseOverLink(url) = snapshot {
            MainActor.assumeIsolated { bridge.hoverLink = url }
        }
        Task { @MainActor in
            bridge.handleAction(snapshot)
        }

        if case .openURL = snapshot {
            return true
        }
        return false
    }

    static func writeClipboard(
        userdata: UnsafeMutableRawPointer?,
        clipboard _: ghostty_clipboard_e,
        contents: UnsafePointer<ghostty_clipboard_content_s>,
        contentsLen: Int,
        confirm _: Bool
    ) {
        guard let userdata, contentsLen > 0,
              Unmanaged<TerminalCallbackBridge>.fromOpaque(userdata).takeUnretainedValue().currentSession != nil
        else { return }
        let representations = (0..<contentsLen).map { index in
            let content = contents[index]
            return TerminalPasteboardContent.Representation(
                mime: String(cString: content.mime),
                data: Data(bytes: content.data, count: content.len)
            )
        }
        TerminalPasteboardContent.write(representations)
    }

    static func readClipboard(
        userdata: UnsafeMutableRawPointer?,
        clipboard _: ghostty_clipboard_e,
        opaquePtr: UnsafeMutableRawPointer,
        mimeTypes: UnsafePointer<UnsafePointer<CChar>>,
        mimeTypesLen: Int,
        list _: Bool
    ) -> ghostty_clipboard_read_result_e {
        guard let userdata else {
            return GHOSTTY_CLIPBOARD_READ_UNAVAILABLE
        }

        let bridge = Unmanaged<TerminalCallbackBridge>
            .fromOpaque(userdata)
            .takeUnretainedValue()
        guard bridge.currentSession != nil else { return GHOSTTY_CLIPBOARD_READ_UNAVAILABLE }
        switch ghostty_clipboard_request_type(opaquePtr) {
        case GHOSTTY_CLIPBOARD_REQUEST_PASTE:
            break
        case GHOSTTY_CLIPBOARD_REQUEST_OSC_52_READ:
            TerminalDebugLog.log(.input, "clipboard read focused=\(bridge.hasFocus)")
            if bridge.hasFocus {
                Task { @MainActor in bridge.askToShareClipboard() }
            }
            return GHOSTTY_CLIPBOARD_READ_UNAVAILABLE
        default:
            return GHOSTTY_CLIPBOARD_READ_UNSUPPORTED
        }
        guard let surface = bridge.rawSurface else {
            return GHOSTTY_CLIPBOARD_READ_UNAVAILABLE
        }
        let string: String
        switch TerminalPasteboardContent.paste() {
        case let .text(text):
            string = text
        case .files:
            TerminalDebugLog.log(.input, "clipboard paste read files")
            Task { @MainActor in bridge.pasteFiles(TerminalPasteboardContent.files()) }
            return GHOSTTY_CLIPBOARD_READ_UNAVAILABLE
        case let .picture(picture):
            TerminalDebugLog.log(.input, "clipboard paste read picture bytes=\(picture.count)")
            Task { @MainActor in bridge.pastePicture(picture) }
            return GHOSTTY_CLIPBOARD_READ_UNAVAILABLE
        case nil:
            TerminalDebugLog.log(.input, "clipboard paste read empty")
            return GHOSTTY_CLIPBOARD_READ_UNAVAILABLE
        }

        guard terminalClipboardRequestsPlainText(
            mimeTypes: mimeTypes,
            count: mimeTypesLen
        ) else {
            TerminalDebugLog.log(.input, "clipboard paste requested unsupported MIME type")
            return GHOSTTY_CLIPBOARD_READ_UNSUPPORTED
        }

        TerminalDebugLog.log(
            .input,
            "clipboard paste read bytes=\(string.utf8.count) lines=\(TerminalInputText.lineCount(in: string))"
        )
        "text/plain".withCString { mime in
            string.withCString { data in
                var content = ghostty_clipboard_content_s(
                    mime: mime,
                    data: data,
                    len: string.utf8.count
                )
                withUnsafePointer(to: &content) { contentPointer in
                    var completion = ghostty_clipboard_complete_s(
                        contents: contentPointer,
                        contents_len: 1,
                        available: nil,
                        available_len: 0,
                        confirmed: false,
                        remember: false
                    )
                    ghostty_surface_complete_clipboard_request(
                        surface,
                        &completion,
                        opaquePtr
                    )
                }
            }
        }
        TerminalDebugLog.log(.input, "clipboard paste complete")
        return GHOSTTY_CLIPBOARD_READ_STARTED
    }

    static func confirmReadClipboard(
        userdata: UnsafeMutableRawPointer?,
        confirmation: UnsafePointer<ghostty_clipboard_confirm_s>,
        opaquePtr: UnsafeMutableRawPointer,
        request: ghostty_clipboard_request_e
    ) {
        guard let userdata else { return }

        let bridge = Unmanaged<TerminalCallbackBridge>
            .fromOpaque(userdata)
            .takeUnretainedValue()
        guard let surface = bridge.rawSurface else { return }
        guard bridge.currentSession != nil, request == GHOSTTY_CLIPBOARD_REQUEST_PASTE else {
            TerminalDebugLog.log(.input, "host-managed clipboard confirmation denied")
            ghostty_surface_deny_clipboard_request(surface, opaquePtr)
            return
        }
        // Ghostty asks here, synchronously on the pasting thread, only for text that could run something:
        // a line break outside a bracketed paste, or a bracketed paste's end marker. Drops are declined; ⌘V is not.
        if Thread.isMainThread, MainActor.assumeIsolated({ bridge.declineDroppedPaste() }) {
            TerminalDebugLog.log(.input, "dropped text declined as unsafe to paste")
            ghostty_surface_deny_clipboard_request(surface, opaquePtr)
            return
        }

        let value = confirmation.pointee
        let textBytes = value.contents.flatMap { contents in
            guard value.contents_len > 0 else { return nil as UnsafeRawBufferPointer? }
            return UnsafeRawBufferPointer(
                start: contents.pointee.data,
                count: contents.pointee.len
            )
        }
        let text = textBytes.map { String(decoding: $0, as: UTF8.self) } ?? ""
        TerminalDebugLog.log(
            .input,
            "clipboard paste confirm request=\(request.rawValue) bytes=\(text.utf8.count) lines=\(TerminalInputText.lineCount(in: text))"
        )
        var completion = ghostty_clipboard_complete_s(
            contents: value.contents,
            contents_len: value.contents_len,
            available: value.available,
            available_len: value.available_len,
            confirmed: true,
            remember: false
        )
        ghostty_surface_complete_clipboard_request(
            surface,
            &completion,
            opaquePtr
        )
        TerminalDebugLog.log(.input, "clipboard paste confirmed")
    }
}

func terminalControllerWakeupCallback(userdata: UnsafeMutableRawPointer?) {
    TerminalCallbacks.wakeup(userdata: userdata)
}

func terminalControllerActionCallback(
    appPtr: ghostty_app_t,
    target: ghostty_target_s,
    action: ghostty_action_s
) -> Bool {
    TerminalCallbacks.action(appPtr: appPtr, target: target, action: action)
}

func terminalControllerCloseSurfaceCallback(
    userdata _: UnsafeMutableRawPointer?,
    processAlive: Bool
) {
    TerminalDebugLog.log(.lifecycle, "callback close processAlive=\(processAlive)")
}

func terminalControllerWriteClipboardCallback(
    userdata: UnsafeMutableRawPointer?,
    clipboard: ghostty_clipboard_e,
    contents: UnsafePointer<ghostty_clipboard_content_s>,
    contentsLen: Int,
    confirm: Bool
) {
    TerminalCallbacks.writeClipboard(
        userdata: userdata,
        clipboard: clipboard,
        contents: contents,
        contentsLen: contentsLen,
        confirm: confirm
    )
}

func terminalControllerReadClipboardCallback(
    userdata: UnsafeMutableRawPointer?,
    clipboard: ghostty_clipboard_e,
    opaquePtr: UnsafeMutableRawPointer,
    mimeTypes: UnsafePointer<UnsafePointer<CChar>>,
    mimeTypesLen: Int,
    list: Bool
) -> ghostty_clipboard_read_result_e {
    TerminalCallbacks.readClipboard(
        userdata: userdata,
        clipboard: clipboard,
        opaquePtr: opaquePtr,
        mimeTypes: mimeTypes,
        mimeTypesLen: mimeTypesLen,
        list: list
    )
}

func terminalControllerConfirmReadClipboardCallback(
    userdata: UnsafeMutableRawPointer?,
    confirmation: UnsafePointer<ghostty_clipboard_confirm_s>,
    opaquePtr: UnsafeMutableRawPointer,
    request: ghostty_clipboard_request_e
) {
    TerminalCallbacks.confirmReadClipboard(
        userdata: userdata,
        confirmation: confirmation,
        opaquePtr: opaquePtr,
        request: request
    )
}
