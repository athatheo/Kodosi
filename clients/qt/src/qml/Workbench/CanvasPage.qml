import Kodosi 1.0
import QtQuick
import QtWebEngine
import Kodosi.Models 1.0 as Models

LocalWebView {
    id: root

    required property string address
    required property string sessionId
    property point place
    property bool prepared: false
    property string shown: ""

    function selection(done: var): void {
        runJavaScript("getSelection().toString()", WebEngineScript.ApplicationWorld, result => done(String(result || "")));
    }
    function show(): void {
        if (!prepared || address.length === 0 || address === shown)
            return;
        if (shown.length > 0 && !loading)
            place = scrollPosition;
        shown = address;
        url = shown;
    }

    WebEngineProfilePrototype {
        id: privateProfile
    }

    backgroundColor: KodosiTheme.sheet
    settings.pluginsEnabled: true
    settings.pdfViewerEnabled: true
    settings.playbackRequiresUserGesture: true

    Component.onCompleted: {
        const page = privateProfile.instance();
        if (!Models.CanvasWeb.preparePage(page))
            return;
        root.profile = page;
        root.prepared = true;
        root.show();
    }
    onAddressChanged: show()
    onNavigationRequested: request => {
        const target = request.url.toString();
        const page = target.split("#")[0] === root.shown;
        const empty = target === "about:blank" || target === "about:srcdoc";
        if (page || (empty && !request.isMainFrame))
            return;
        request.reject();
        if (request.navigationType === WebEngineNavigationRequest.LinkClickedNavigation && request.userInitiated)
            root.linkRequested(request.url);
    }
    onLinkRequested: target => Models.Canvas.follow(root.sessionId, target)
    onLoadingChanged: info => {
        if (info.status !== WebEngineLoadingInfo.LoadSucceededStatus || info.url.toString() !== root.shown)
            return;
        if (root.place.x || root.place.y) {
            runJavaScript("scrollTo(" + root.place.x + ", " + root.place.y + ")", WebEngineScript.ApplicationWorld);
            root.place = Qt.point(0, 0);
        }
    }
}
