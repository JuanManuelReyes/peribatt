// What sits in the panel: one DeviceItem per device, in a row (a column on vertical panels).
import QtQuick
import QtQuick.Layouts
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import org.kde.kirigami as Kirigami

MouseArea {
    id: compact

    readonly property bool vertical: Plasmoid.formFactor === PlasmaCore.Types.Vertical
    // On a 46 px panel k is 1.53: 36 px glyph, 26 px battery, 21 px numbers.
    // A vertical panel fits the widest item.
    readonly property real k: Math.max(0.6, vertical ? width / 90 : height / 30)

    Layout.minimumWidth: vertical ? 0 : grid.implicitWidth
    Layout.preferredWidth: vertical ? -1 : grid.implicitWidth
    Layout.minimumHeight: vertical ? grid.implicitHeight : 0
    Layout.preferredHeight: vertical ? grid.implicitHeight : -1

    hoverEnabled: true
    onClicked: root.expanded = !root.expanded

    Grid {
        id: grid
        anchors.centerIn: parent
        columns: compact.vertical ? 1 : Math.max(1, devices.count)
        columnSpacing: 12 * compact.k
        rowSpacing: 4 * compact.k

        Repeater {
            id: devices
            model: root.devices

            DeviceItem {
                device: modelData
                k: compact.k
                lowThreshold: root.lowThreshold
                warnThreshold: root.warnThreshold
            }
        }

        // Nothing to show yet, or peribatt-cli failed (the tooltip says why).
        Kirigami.Icon {
            visible: devices.count === 0
            source: root.errors.length > 0 ? "dialog-warning" : "battery-missing-symbolic"
            width: 22 * compact.k
            height: width
        }
    }
}
