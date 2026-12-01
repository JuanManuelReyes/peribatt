// peribatt for the KDE Plasma panel: runs `peribatt-cli --json` on a timer and draws every
// device like the Windows taskbar widget. Rules and colors live in logic.js.
import QtQuick
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import org.kde.plasma.plasma5support as P5Support
import "logic.js" as Logic

PlasmoidItem {
    id: root

    /// key -> what the previous runs said about the device (see Logic.merge).
    property var memory: ({})
    property var devices: []
    property var errors: []
    readonly property int lowThreshold: Plasmoid.configuration.lowThreshold
    readonly property int warnThreshold: Plasmoid.configuration.warnThreshold

    preferredRepresentation: compactRepresentation
    compactRepresentation: CompactRepresentation {}
    fullRepresentation: FullRepresentation {}

    toolTipMainText: Plasmoid.title
    toolTipSubText: devices.map(Logic.summary).concat(errors).join("\n")

    P5Support.DataSource {
        id: runner
        engine: "executable"
        onNewData: (source, data) => {
            disconnectSource(source);
            root.apply(data["exit code"], data["stdout"], data["stderr"]);
        }
    }

    function refresh() {
        runner.connectSource(Plasmoid.configuration.command);
    }

    function apply(exitCode, stdout, stderr) {
        const parsed = Logic.parse(exitCode, stdout, stderr);
        devices = Logic.merge(memory, parsed, Date.now());
        errors = parsed.errors;
    }

    Plasmoid.contextualActions: [
        PlasmaCore.Action {
            text: i18n("Refresh now")
            icon.name: "view-refresh"
            onTriggered: root.refresh()
        }
    ]

    Timer {
        interval: Math.max(10, Plasmoid.configuration.intervalSecs) * 1000
        running: true
        repeat: true
        triggeredOnStart: true
        onTriggered: root.refresh()
    }
}
