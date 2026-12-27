import QtQuick
import QtWebChannel
import QtWebEngine
import Kodosi.Models 1.0 as Models

WebEngineView {
    id: root

    /// The person writes in the page.
    property bool typing: false
    /// Waits in a page until the view shows what it changed. That is up to three frames later. A page out of sight has none.
    readonly property string shows: "for (let left = document.hidden ? 0 : 3; left; left--) await new Promise(requestAnimationFrame);"
    /// The last step in the page, and who waits for it.
    property int steps: 0
    property var stepped: null
    /// What the app's own scripts tell from a page that has them.
    readonly property QtObject teller: QtObject {
        id: tells

        function typing(on: bool): void {
            root.typing = on;
        }
        function did(step: int, said: var): void {
            if (step !== root.steps)
                return;
            const done = root.stepped;
            root.stepped = null;
            done?.(said);
        }

        WebChannel.id: "teller"
    }

    signal linkRequested(url target)

    /// One of the app's own scripts for pages on a canvas.
    function script(name: string): var {
        return { name: name, sourceUrl: `qrc:/kodosi/canvas/${name}.js`, injectionPoint: WebEngineScript.DocumentReady, worldId: webChannelWorld };
    }
    /// Does something in the page. `done` gets what it said once the view shows it, or nothing.
    function step(script: string, done: var): void {
        // The previous request may go unanswered.
        tells.did(steps, null);
        if (loading) {
            done(null);
            return;
        }
        stepped = done;
        ++steps;
        runJavaScript(`(async () => {
            let said;
            try { said = await ${script}; } catch {}
            ${shows}
            tellStep(${steps}, said ?? null);
        })()`, webChannelWorld);
    }
    /// Takes a picture of what the view shows below this height, in every pixel of the screen. `done` gets it with the
    /// line at its top and what hangs over it, or nothing.
    function still(from: real, top: real, over: var, done: var): void {
        const dots = Screen.devicePixelRatio;
        const size = Qt.size(Math.round(width * dots), Math.round(height * dots));
        if (!grabToImage(result => Models.CanvasFiles.makeStill(result.image, Math.round(from * dots),
                (mime, data) => done(mime && { mime: mime, data: data, top: top, over: over })), size))
            done();
    }
    function cancelDialog(request: var): void {
        request.accepted = true;
        request.dialogReject();
    }

    onLoadingChanged: if (loading) typing = false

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
