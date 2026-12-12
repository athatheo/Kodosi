pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import QtQuick.Templates as T

Item {
    id: root

    property var suggestions: []
    property int highlighted: 0
    property Look look: KodosiTheme.look
    property string identifier: ""

    signal picked(var target)
    signal menuRequested(var target, Item row, point position)

    implicitHeight: list.contentHeight + 10

    Raised { anchors.fill: parent; radius: KodosiTheme.radiusLg; look: root.look; fill: root.look.lifted; elevation: 2 }
    SuggestionList {
        id: list

        anchors.fill: parent
        anchors.margins: 5
        model: root.suggestions
        spacing: 1
        highlighted: root.highlighted

        delegate: AbstractButton {
            id: suggestion

            required property var modelData
            readonly property bool current: ListView.isCurrentItem

            width: list.width
            height: 32
            hoverEnabled: true
            focusPolicy: Qt.NoFocus
            objectName: root.identifier + "." + modelData.id
            Accessible.id: objectName
            Accessible.name: modelData.name
            contentItem: RowLayout {
                spacing: 9
                Item {
                    Layout.leftMargin: 8
                    Layout.preferredWidth: 22
                    Layout.preferredHeight: 22
                    PersonAvatar { visible: suggestion.modelData.kind === "person"; name: suggestion.modelData.name; key: suggestion.modelData.id; size: 22 }
                    AgentMark { visible: suggestion.modelData.kind === "terminal"; program: suggestion.modelData.program; size: 22 }
                }
                PlainLabel { text: suggestion.modelData.name; color: root.look.ink; font.weight: Font.Medium }
                PlainLabel { Layout.fillWidth: true; text: suggestion.modelData.detail; color: root.look.inkFaint; font.pixelSize: KodosiTheme.fontCaption; elide: Text.ElideRight }
            }
            background: Item {
                Bezel {
                    anchors.fill: parent
                    visible: suggestion.hovered && !suggestion.current
                    radius: KodosiTheme.radiusSm
                    quiet: true
                    look: root.look
                    fill: root.look.buttonFace(true)
                }
                SelectionPill {
                    anchors.fill: parent
                    visible: suggestion.current
                    look: root.look
                }
            }
            onClicked: root.picked(modelData)
            T.ContextMenu.onRequested: position => {
                const list = root
                const row = suggestion
                const target = modelData
                // Qt crashes if the menu takes focus and rebuilds the list while this row handles the event.
                Qt.callLater(() => list.menuRequested(target, row, position))
            }
        }
    }
}
