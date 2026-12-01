pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

ColumnLayout {
    id: root

    readonly property var viewers: Models.DesktopSettings.viewers

    spacing: 18

    component Choice: ListRow {
        id: choice

        required property string name

        KSwitch {
            Accessible.id: objectName
            Accessible.name: choice.title
            checked: Models.DesktopSettings.viewers[choice.name] === true
            objectName: "settings.documents." + choice.name

            onToggled: {
                const wanted = checked;
                checked = Qt.binding(() => Models.DesktopSettings.viewers[choice.name] === true);
                Models.DesktopSettings.setViewer(choice.name, wanted);
            }
        }
    }

    ListGroup {
        Layout.fillWidth: true

        Choice {
            name: "documents"
            iconName: "live-doc"
            tint: KodosiTheme.tileBlue
            title: qsTr("Document viewer")
            subtitle: ".docx"
        }
        Choice {
            visible: root.viewers.documents === true
            name: "documentPages"
            iconName: "copy"
            tint: KodosiTheme.tileTeal
            title: qsTr("Pages")
            subtitle: qsTr("When off, the text fits the canvas")
        }
        Choice {
            visible: root.viewers.documents === true
            name: "darkDocuments"
            iconName: "moon"
            tint: KodosiTheme.tileGraphite
            title: qsTr("Dark pages")
            subtitle: qsTr("When Kodosi is dark")
        }
    }
    ListGroup {
        Layout.fillWidth: true

        Choice {
            name: "sheets"
            iconName: "sheet"
            tint: KodosiTheme.tileGreen
            title: qsTr("Sheet viewer")
            subtitle: ".xlsx"
        }
        Choice {
            visible: root.viewers.sheets === true
            name: "darkSheets"
            iconName: "moon"
            tint: KodosiTheme.tileGraphite
            title: qsTr("Dark sheets")
            subtitle: qsTr("When Kodosi is dark")
        }
    }
    ListGroup {
        Layout.fillWidth: true

        Choice {
            name: "presentations"
            iconName: "presentation"
            tint: KodosiTheme.tileAmber
            title: qsTr("Presentation viewer")
            subtitle: ".pptx"
        }
    }
    ListGroup {
        Layout.fillWidth: true

        Choice {
            name: "texts"
            iconName: "edit"
            tint: KodosiTheme.tileGraphite
            title: qsTr("Text viewer")
            subtitle: ".txt, .json, .yaml, .toml, .xml"
        }
    }
    ListGroup {
        Layout.fillWidth: true
        footer: qsTr("When a viewer is off, you save a copy of its files or open them in their own app.")

        Choice {
            name: "pdfs"
            iconName: "doc-rich"
            tint: KodosiTheme.tileRed
            title: qsTr("PDF viewer")
            subtitle: ".pdf"
        }
        Choice {
            visible: root.viewers.pdfs === true
            name: "darkPdfs"
            iconName: "moon"
            tint: KodosiTheme.tileGraphite
            title: qsTr("Dark pages")
            subtitle: qsTr("When Kodosi is dark")
        }
    }
    PlainLabel {
        Layout.fillWidth: true
        visible: text.length > 0
        color: KodosiTheme.danger
        font.pixelSize: KodosiTheme.fontFootnote
        text: Models.DesktopSettings.settingsError
        wrapMode: Text.WordWrap
    }
}
