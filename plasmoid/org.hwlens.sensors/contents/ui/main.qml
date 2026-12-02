// HWLens Sensors: shows the sensors chosen in HWLens.
// HWLens writes them to $XDG_RUNTIME_DIR/hwlens/widget.json on every poll;
// this widget reads that file through the "executable" data engine.
import QtQuick
import QtQuick.Layouts
import org.kde.plasma.plasmoid
import org.kde.plasma.core as PlasmaCore
import org.kde.plasma.components as PlasmaComponents
import org.kde.plasma.plasma5support as P5Support
import org.kde.kirigami as Kirigami

PlasmoidItem {
    id: root

    property var sensors: []
    property bool stale: true
    readonly property string command: 'cat "$XDG_RUNTIME_DIR/hwlens/widget.json" 2>/dev/null'

    Plasmoid.icon: "utilities-system-monitor"
    toolTipMainText: "HWLens"
    toolTipSubText: stale ? "HWLens is not running"
                          : sensors.map(s => s.label + ": " + s.value).join("\n")

    P5Support.DataSource {
        id: reader
        engine: "executable"
        connectedSources: []
        onNewData: (sourceName, data) => {
            disconnectSource(sourceName);
            try {
                const f = JSON.parse(data["stdout"]);
                root.sensors = f.sensors;
                // HWLens polls at most every 10 s; older data means it stopped.
                root.stale = (Date.now() / 1000 - f.updated) > 15;
            } catch (e) {
                root.sensors = [];
                root.stale = true;
            }
        }
    }

    Timer {
        interval: 1000
        running: true
        repeat: true
        triggeredOnStart: true
        onTriggered: reader.connectSource(root.command)
    }

    compactRepresentation: MouseArea {
        id: compact
        readonly property bool vertical: Plasmoid.formFactor === PlasmaCore.Types.Vertical
        Layout.minimumWidth: vertical ? -1 : grid.implicitWidth + Kirigami.Units.smallSpacing * 2
        Layout.minimumHeight: vertical ? grid.implicitHeight : -1
        onClicked: root.expanded = !root.expanded

        GridLayout {
            id: grid
            anchors.centerIn: parent
            flow: compact.vertical ? GridLayout.TopToBottom : GridLayout.LeftToRight
            columnSpacing: Kirigami.Units.largeSpacing
            rowSpacing: 0

            Kirigami.Icon {
                visible: root.stale || root.sensors.length === 0
                source: "utilities-system-monitor"
                Layout.preferredWidth: Kirigami.Units.iconSizes.smallMedium
                Layout.preferredHeight: Kirigami.Units.iconSizes.smallMedium
            }
            Repeater {
                model: root.stale ? [] : root.sensors
                delegate: PlasmaComponents.Label {
                    required property var modelData
                    text: modelData.value
                    font.bold: modelData.alert
                    color: modelData.alert ? Kirigami.Theme.negativeTextColor : Kirigami.Theme.textColor
                    font.features: { "tnum": 1 }
                }
            }
        }
    }

    fullRepresentation: ColumnLayout {
        Layout.minimumWidth: Kirigami.Units.gridUnit * 16
        Layout.minimumHeight: Kirigami.Units.gridUnit * 6

        Kirigami.Heading {
            level: 3
            text: "HWLens"
        }
        PlasmaComponents.Label {
            visible: root.stale || root.sensors.length === 0
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: root.stale ? "HWLens is not running."
                             : "No sensors selected. In HWLens, right-click a sensor → Show in Plasma Widget."
            opacity: 0.7
        }
        GridLayout {
            columns: 2
            columnSpacing: Kirigami.Units.largeSpacing * 2
            Layout.fillWidth: true
            Repeater {
                model: root.stale ? [] : root.sensors
                delegate: PlasmaComponents.Label {
                    required property var modelData
                    required property int index
                    text: modelData.label
                    Layout.row: index
                    Layout.column: 0
                    Layout.fillWidth: true
                }
            }
            Repeater {
                model: root.stale ? [] : root.sensors
                delegate: PlasmaComponents.Label {
                    required property var modelData
                    required property int index
                    text: modelData.value
                    Layout.row: index
                    Layout.column: 1
                    horizontalAlignment: Text.AlignRight
                    font.bold: modelData.alert
                    color: modelData.alert ? Kirigami.Theme.negativeTextColor : Kirigami.Theme.textColor
                    font.features: { "tnum": 1 }
                }
            }
        }
        Item { Layout.fillHeight: true }
    }
}
