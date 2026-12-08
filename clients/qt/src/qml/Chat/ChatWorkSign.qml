pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick

Loader {
    id: root

    required property string mark
    required property string glyph
    required property Look look
    required property int size
    readonly property string label: mark === "question" ? qsTranslate("ChatStep", "Needs your answer")
        : mark === "failed" ? qsTranslate("ChatStep", "Failed")
        : mark === "done" ? qsTranslate("ChatStep", "Done") : ""

    width: KodosiTheme.scaled(15)
    height: Math.max(root.size + 5, KodosiTheme.scaled(15))
    sourceComponent: mark.length ? statusGlyph : toolGlyph

    Component {
        id: statusGlyph
        StatusSign {
            session: ({ sign: root.mark, signLabel: root.label, asks: true })
            size: root.size
            look: root.look
            Accessible.ignored: true
        }
    }
    Component {
        id: toolGlyph
        Item {
            KIcon {
                anchors.centerIn: parent
                width: KodosiTheme.scaled(11)
                height: width
                name: root.glyph
                color: root.look.inkFaint
                Accessible.ignored: true
            }
        }
    }
}
