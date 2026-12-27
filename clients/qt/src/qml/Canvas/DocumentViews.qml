pragma Singleton
pragma ComponentBehavior: Bound

import QtQuick

QtObject {
    id: root

    property Item parking: null
    property var pages: ({})
    property var parked: []
    readonly property int mostViews: 4

    readonly property Component marks: Component { MarksPage {} }
    /// A Code page stays here for the moment in which it writes what was typed last.
    readonly property Component code: Component { CodePage {} }
    readonly property Component page: Component {
        CanvasDocument {
            id: document

            Timer {
                interval: 300000
                running: document.parent === root.parking
                onTriggered: root.close(document.sessionId, document.key)
            }
        }
    }

    /// Opens the page for the marks on a thing of a canvas. One that still waits for its last stroke comes back.
    function openMarks(place: CanvasMarks, asked: bool, takesKeys: bool): MarksPage {
        const [sessionId, key, run] = [place.thing.sessionId, place.thing.key, place.thing.session.incarnationId];
        const waiting = Array.from(parking.children).find(page => page instanceof MarksPage && page.sessionId === sessionId && page.key === key);
        const how = { asked: asked, takesKeys: takesKeys, place: place };
        return waiting ? Object.assign(waiting, how) : marks.createObject(parking, Object.assign({ sessionId: sessionId, key: key, run: run }, how));
    }
    function nameOf(sessionId: string, key: string): string {
        return sessionId + "\n" + key;
    }
    function show(sessionId: string, key: string, view: string, place: Item): CanvasDocument {
        const name = nameOf(sessionId, key);
        parked = parked.filter(other => other !== name);
        if (!pages[name]) {
            pages[name] = page.createObject(parking, { sessionId: sessionId, key: key, view: view });
            closeOldest();
        }
        const shown = pages[name];
        shown.parent = place;
        shown.anchors.fill = place;
        return shown;
    }
    function hide(sessionId: string, key: string, place: Item): void {
        const name = nameOf(sessionId, key);
        const shown = pages[name];
        if (!shown || shown.parent !== place)
            return;
        shown.leave();
        shown.anchors.fill = undefined;
        shown.parent = parking;
        parked = parked.filter(other => other !== name).concat([name]);
        closeOldest();
    }
    function closeOldest(): void {
        while (Object.keys(pages).length > mostViews && parked.length > 0)
            closeNamed(parked[0]);
    }
    function closeAll(): void {
        const names = Object.keys(pages);
        for (const name of names)
            closeNamed(name);
    }
    function close(sessionId: string, key: string): void {
        closeNamed(nameOf(sessionId, key));
    }
    function closeNamed(name: string): void {
        const shown = pages[name];
        delete pages[name];
        parked = parked.filter(other => other !== name);
        if (shown)
            shown.destroy();
    }
}
