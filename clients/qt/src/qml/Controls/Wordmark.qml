import QtQuick

Item {
    id: root

    property real size: 16

    implicitWidth: wordmark.width
    implicitHeight: wordmark.height
    Accessible.role: Accessible.StaticText
    Accessible.name: qsTr("Kodosi")

    Image {
        id: wordmark
        height: root.size * 1.2
        width: height * 2813 / 617
        sourceSize.height: height * 2
        fillMode: Image.PreserveAspectFit
        smooth: true
        mipmap: true
        source: "qrc:/qt/qml/Kodosi/qml/assets/kodosi-wordmark.png"
    }
}
