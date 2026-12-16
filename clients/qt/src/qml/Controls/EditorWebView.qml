import Kodosi 1.0
import QtQuick
import QtWebChannel
import QtWebEngine
import Kodosi.Models 1.0 as Models

LocalWebView {
    id: root

    required property string entryPoint
    required property string hostScript
    required property QtObject pageBridge
    signal rendererLost()

    url: entryPoint
    profile: Models.CanvasWeb.viewProfile
    webChannel: WebChannel {
        registeredObjects: [root.pageBridge]
    }
    userScripts.collection: [{
        name: "channel",
        sourceUrl: "qrc:///qtwebchannel/qwebchannel.js",
        injectionPoint: WebEngineScript.DocumentCreation,
        worldId: WebEngineScript.MainWorld
    }]

    onNavigationRequested: request => {
        if (request.url.toString() === root.entryPoint)
            return;
        request.reject();
        if (request.navigationType === WebEngineNavigationRequest.LinkClickedNavigation && request.userInitiated)
            root.linkRequested(request.url);
    }
    onLoadingChanged: info => {
        if (info.status === WebEngineLoadingInfo.LoadSucceededStatus && info.url.toString() === root.entryPoint)
            runJavaScript(root.hostScript, WebEngineScript.MainWorld);
    }
    onRenderProcessTerminated: {
        root.rendererLost();
        root.reload();
    }
}
