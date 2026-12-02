// The number (or "–", "?", "2d") inside the battery outline.
import QtQuick

Text {
    property real k: 1

    topPadding: 0.5 * k
    horizontalAlignment: Text.AlignHCenter
    verticalAlignment: Text.AlignVCenter
    font.pixelSize: 13.7 * k
    font.bold: true
    font.features: { "tnum": 1 }
}
