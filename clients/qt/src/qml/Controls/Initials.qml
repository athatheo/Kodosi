import QtQuick
import Kodosi.Models 1.0 as Models

Text {
    id: root

    required property real circle
    // Kodosi NF's capitals are this part of the font size high.
    readonly property real capitals: 0.7

    width: circle * 0.7
    horizontalAlignment: Text.AlignHCenter
    textFormat: Text.PlainText
    font.family: Models.Appearance.initialsFamily
    font.weight: Font.ExtraBold
    font.pixelSize: Math.round(circle * 0.31 / capitals)
    fontSizeMode: Text.HorizontalFit
    minimumPixelSize: 1
}
