import QtQuick
import QtWebEngine

WebEngineView {
    id: root

    signal linkRequested(url target)

    function cancelDialog(request: var): void {
        request.accepted = true;
        request.dialogReject();
    }

    settings.javascriptCanOpenWindows: false
    settings.javascriptCanAccessClipboard: false
    settings.localContentCanAccessFileUrls: false
    settings.localContentCanAccessRemoteUrls: false
    settings.errorPageEnabled: false
    settings.focusOnNavigationEnabled: false
    settings.navigateOnDropEnabled: false
    settings.screenCaptureEnabled: false
    settings.webRTCPublicInterfacesOnly: true

    onNewWindowRequested: request => {
        if (request.userInitiated)
            root.linkRequested(request.requestedUrl);
    }
    onContextMenuRequested: request => request.accepted = true
    onJavaScriptConsoleMessage: () => {}
    onPermissionRequested: permission => permission.deny()
    onFileDialogRequested: request => root.cancelDialog(request)
    onJavaScriptDialogRequested: request => root.cancelDialog(request)
    onColorDialogRequested: request => root.cancelDialog(request)
}
