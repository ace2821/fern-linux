// Płaski przycisk akcji (zasilanie) w motywie SDDM Fern.
// Osobny plik, żeby Main.qml był czytelny, a styl powtarzał się raz.

import QtQuick 2.15
import QtQuick.Controls 2.15

Button {
    id: control

    property color labelColor: "#e8f5e9"

    flat: true
    font.pixelSize: 13
    horizontalPadding: 10
    verticalPadding: 6

    contentItem: Text {
        text: control.text
        color: control.labelColor
        opacity: control.hovered ? 1.0 : 0.65
        font: control.font
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
    }

    background: Rectangle {
        radius: 6
        color: control.hovered ? Qt.rgba(1, 1, 1, 0.08) : "transparent"
    }
}
