// One device: its glyph, the battery outline with fill and label, and a bolt while charging.
// Sizes follow the Windows widget (crates/windows/src/widget.rs), in units of `k`, with a
// larger glyph and label.
import QtQuick
import QtQuick.Shapes
import org.kde.kirigami as Kirigami
import "logic.js" as Logic

Item {
    id: item

    /// `{key, name, kind, status, stale}` from Logic.merge.
    property var device
    property real k: 1
    property int lowThreshold: 15
    property int warnThreshold: 30
    /// Keep the bolt's room even without a bolt, so rows in a list line up.
    property bool reserveBolt: false

    readonly property bool light: Kirigami.ColorUtils.brightnessForColor(Kirigami.Theme.backgroundColor) === Kirigami.ColorUtils.Light
    readonly property var look: Logic.look(device.status, lowThreshold, warnThreshold, light)
    readonly property color grey: Logic.staleGrey(light)
    readonly property color fillColor: dim(look.fill || "transparent", 0.55)
    readonly property color fillTextColor: dim(look.fillText, 0.35)
    readonly property color textInk: dim(Kirigami.Theme.textColor, 0.4)
    // The outline takes the grey of the fill when the device is off.
    readonly property color outlineInk: look.off ? fillColor : textInk
    readonly property color boltInk: device.stale ? Kirigami.ColorUtils.linearInterpolation(Logic.boltColor(light), "#5a5a5a", 0.5) : Logic.boltColor(light)

    readonly property real glyphW: 25 * k
    readonly property real gap: 2 * k
    readonly property real battW: 36 * k
    readonly property real battH: 17 * k
    readonly property real boltW: 13 * k
    readonly property real stroke: 1.25 * k
    readonly property real inset: stroke + k
    readonly property real innerW: body.width - inset * 2
    readonly property real fillW: look.ratio > 0 ? Math.max(2 * k, innerW * look.ratio) : 0

    implicitWidth: glyphW + gap + battW + (look.bolt || reserveBolt ? boltW : 0)
    implicitHeight: 24 * k

    function dim(color, amount) {
        return device.stale ? Kirigami.ColorUtils.linearInterpolation(color, grey, amount) : color;
    }

    Kirigami.Icon {
        source: Logic.icon(item.device.kind)
        isMask: true
        color: item.textInk
        width: 23.5 * item.k
        height: width
        x: (item.glyphW - width) / 2
        anchors.verticalCenter: parent.verticalCenter
    }

    Rectangle {
        id: body
        x: item.glyphW + item.gap
        width: item.battW - 3 * item.k
        height: item.battH
        anchors.verticalCenter: parent.verticalCenter
        radius: 3.5 * item.k
        color: "transparent"
        border.width: item.stroke
        border.color: item.outlineInk
    }

    Rectangle {
        x: body.x + body.width + 0.5 * item.k
        width: 2.5 * item.k
        height: 6 * item.k
        anchors.verticalCenter: parent.verticalCenter
        radius: item.k
        color: item.outlineInk
    }

    Rectangle {
        visible: item.fillW > 0
        x: body.x + item.inset
        y: body.y + item.inset
        width: item.fillW
        height: body.height - item.inset * 2
        radius: 1.8 * item.k
        color: item.fillColor
    }

    // The label is drawn twice: contrasting over the fill, in the panel's text color elsewhere.
    Item {
        clip: true
        x: body.x
        y: body.y
        width: item.inset + item.fillW
        height: body.height

        BatteryLabel {
            text: item.look.label
            color: item.fillTextColor
            width: body.width
            height: body.height
            k: item.k
        }
    }

    Item {
        clip: true
        x: body.x + item.inset + item.fillW
        y: body.y
        width: body.width - item.inset - item.fillW
        height: body.height

        BatteryLabel {
            x: -(item.inset + item.fillW)
            text: item.look.label
            color: item.outlineInk
            width: body.width
            height: body.height
            k: item.k
        }
    }

    Shape {
        visible: item.look.bolt
        x: body.x + item.battW + item.k
        y: parent.height / 2 - 8.5 * item.k
        width: 11 * item.k
        height: 17 * item.k
        preferredRendererType: Shape.CurveRenderer

        ShapePath {
            fillColor: item.boltInk
            strokeColor: "transparent"
            strokeWidth: 0
            scale: Qt.size(item.k, item.k)

            // Same polygon as BOLT_SHAPE in the Windows widget.
            PathPolyline {
                path: [Qt.point(5, 0), Qt.point(9.5, 0), Qt.point(7, 6.5), Qt.point(10.5, 6.5), Qt.point(3, 17), Qt.point(4.8, 9.5), Qt.point(0.5, 9.5), Qt.point(5, 0)]
            }
        }
    }
}
