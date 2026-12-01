// The popup on click: every device with its name, then any error from peribatt-cli.
import QtQuick
import QtQuick.Layouts
import org.kde.plasma.components as PlasmaComponents3
import org.kde.plasma.extras as PlasmaExtras
import org.kde.kirigami as Kirigami

PlasmaExtras.Representation {
    Layout.minimumWidth: Kirigami.Units.gridUnit * 14
    Layout.minimumHeight: column.implicitHeight + Kirigami.Units.largeSpacing * 2

    ColumnLayout {
        id: column
        anchors.fill: parent
        anchors.margins: Kirigami.Units.largeSpacing
        spacing: Kirigami.Units.smallSpacing

        Repeater {
            model: root.devices

            RowLayout {
                spacing: Kirigami.Units.largeSpacing
                Layout.fillWidth: true

                DeviceItem {
                    device: modelData
                    reserveBolt: true
                    lowThreshold: root.lowThreshold
                    warnThreshold: root.warnThreshold
                    Layout.preferredWidth: implicitWidth
                    Layout.preferredHeight: implicitHeight
                }

                PlasmaComponents3.Label {
                    text: modelData.name
                    elide: Text.ElideRight
                    opacity: modelData.stale ? 0.6 : 1
                    Layout.fillWidth: true
                }
            }
        }

        PlasmaComponents3.Label {
            visible: root.devices.length === 0 && root.errors.length === 0
            text: i18n("No devices found yet")
            opacity: 0.7
        }

        Repeater {
            model: root.errors

            PlasmaComponents3.Label {
                text: modelData
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                color: Kirigami.Theme.negativeTextColor
                Layout.fillWidth: true
            }
        }

        Item {
            Layout.fillHeight: true
        }
    }
}
