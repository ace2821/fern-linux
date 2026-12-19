// Motyw SDDM Fern Linux: zielona, spokojna karta logowania.
//
// Elementy: lista użytkowników (userModel), pole hasła, wybór sesji
// (sessionModel), komunikat błędu i akcje zasilania (sddm.reboot/powerOff/
// suspend). Tło: background.png wygenerowane przez ../generate-background.py.
//
// Uwaga: sddm, userModel, sessionModel i config wstrzykuje greeter SDDM
// jako właściwości kontekstu QML. qmllint ich nie zna i zgłasza dla nich
// ostrzeżenia "unqualified access" -- to oczekiwane, nie błąd.
//
// Importy w wersjach 2.15 działają zarówno pod greeterem Qt5, jak i Qt6
// (SDDM 0.21 dostarcza oba; pakiet Archa ma SddmComponents w obu drzewach).

import QtQuick 2.15
import QtQuick.Controls 2.15
import QtQuick.Layouts 1.15
import SddmComponents 2.0 as SDDM

Rectangle {
    id: root

    // Rozmiar nadpisuje greeter (SizeRootObjectToView); to tylko zapas
    // na wypadek uruchomienia w podglądzie.
    width: 1920
    height: 1080

    // --- paleta motywu (theme.conf; wartości zapasowe gdy klucza brak) ---
    readonly property color accentColor: config.accentColor || "#4caf50"
    readonly property color cardColor: config.cardColor || "#d90b1f12"
    readonly property color textColor: config.textColor || "#e8f5e9"
    readonly property color errorColor: config.errorColor || "#ff8a80"

    // Wybrany użytkownik (z listy albo wpisany ręcznie) i komunikat błędu.
    property string userName: userModel.lastUser
    property string errorMessage: ""

    // Czas dla zegara w rogu ekranu.
    property date now: new Date()

    function tryLogin() {
        if (userName.length === 0) {
            errorMessage = textConstants.promptSelectUser
            return
        }
        errorMessage = ""
        sddm.login(userName, passwordField.text, sessionCombo.currentIndex)
    }

    SDDM.TextConstants {
        id: textConstants
    }

    Connections {
        target: sddm

        onLoginSucceeded: {
            root.errorMessage = ""
        }
        onLoginFailed: {
            root.errorMessage = textConstants.loginFailed
            passwordField.text = ""
            passwordField.forceActiveFocus()
        }
        onInformationMessage: {
            root.errorMessage = message
        }
    }

    // --- tło ---
    Image {
        anchors.fill: parent
        source: config.background || "background.png"
        fillMode: Image.PreserveAspectCrop
        asynchronous: true
        smooth: true
    }

    // --- zegar (góra-po prawej) ---
    Timer {
        interval: 1000
        running: true
        repeat: true
        onTriggered: root.now = new Date()
    }

    Column {
        anchors.top: parent.top
        anchors.right: parent.right
        anchors.margins: 40
        spacing: 2

        Text {
            anchors.right: parent.right
            text: Qt.formatTime(root.now, "HH:mm")
            color: root.textColor
            opacity: 0.9
            font.pixelSize: 30
            font.weight: Font.Light
        }
        Text {
            anchors.right: parent.right
            // Domyślny format daty wg locale (Qt5 i Qt6 zgodnie).
            text: Qt.formatDate(root.now)
            color: root.textColor
            opacity: 0.55
            font.pixelSize: 13
        }
    }

    // --- nazwa hosta (dół-po lewej) ---
    Text {
        anchors.bottom: parent.bottom
        anchors.left: parent.left
        anchors.margins: 40
        text: sddm.hostName
        color: root.textColor
        opacity: 0.5
        font.pixelSize: 13
    }

    // --- karta logowania ---
    Rectangle {
        id: card

        anchors.centerIn: parent
        width: 400
        implicitHeight: cardColumn.implicitHeight + 56
        radius: 18
        color: root.cardColor
        border.width: 1
        border.color: Qt.rgba(root.accentColor.r, root.accentColor.g,
                             root.accentColor.b, 0.25)

        ColumnLayout {
            id: cardColumn

            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.margins: 28
            spacing: 14

            Image {
                source: "logo.png"
                Layout.alignment: Qt.AlignHCenter
                Layout.preferredWidth: 160
                Layout.preferredHeight: 90
                fillMode: Image.PreserveAspectFit
                smooth: true
                mipmap: true
            }

            Label {
                Layout.fillWidth: true
                horizontalAlignment: Text.AlignHCenter
                text: "Fern Linux"
                color: root.textColor
                font.pixelSize: 20
                font.weight: Font.DemiBold
                font.letterSpacing: 1
            }

            // Lista użytkowników z userModel (klik wybiera użytkownika).
            ListView {
                id: userList

                Layout.fillWidth: true
                // Wysokość z liczby użytkowników: 44 px na wiersz
                // + 4 px odstępu, maks. 150 px (dalej przewijanie).
                Layout.preferredHeight: Math.min(Math.max(userModel.count * 48 - 4, 0), 150)
                visible: userModel.count > 0
                clip: true
                spacing: 4
                model: userModel
                currentIndex: userModel.lastIndex >= 0 ? userModel.lastIndex : 0
                boundsBehavior: Flickable.StopAtBounds
                ScrollBar.vertical: ScrollBar {}

                Component.onCompleted: {
                    if (currentIndex >= 0) {
                        positionViewAtIndex(currentIndex, ListView.Contain)
                    }
                }

                delegate: ItemDelegate {
                    id: userItem

                    width: userList.width
                    height: 44
                    padding: 8
                    highlighted: ListView.isCurrentItem

                    // Domyślny wybór: ostatni użytkownik (albo pierwszy).
                    // Role modelu czytamy tu, bo poza delegatem nie ma
                    // dostępu do model.name.
                    Component.onCompleted: {
                        if (index === userList.currentIndex
                                && root.userName.length === 0) {
                            root.userName = model.name
                        }
                    }

                    onClicked: {
                        userList.currentIndex = index
                        root.userName = model.name
                        passwordField.forceActiveFocus()
                    }

                    background: Rectangle {
                        radius: 8
                        color: userItem.highlighted
                               ? Qt.rgba(root.accentColor.r, root.accentColor.g,
                                         root.accentColor.b, 0.18)
                               : userItem.hovered
                                 ? Qt.rgba(1, 1, 1, 0.06)
                                 : "transparent"
                        border.width: userItem.highlighted ? 1 : 0
                        border.color: Qt.rgba(root.accentColor.r,
                                              root.accentColor.g,
                                              root.accentColor.b, 0.6)
                    }

                    contentItem: RowLayout {
                        spacing: 10

                        // Awatar: pierwsza litera imienia/nazwy.
                        Rectangle {
                            Layout.preferredWidth: 28
                            Layout.preferredHeight: 28
                            radius: 14
                            color: Qt.rgba(root.accentColor.r,
                                           root.accentColor.g,
                                           root.accentColor.b, 0.85)

                            Text {
                                anchors.centerIn: parent
                                text: (model.realName && model.realName.length > 0
                                       ? model.realName
                                       : model.name).charAt(0).toUpperCase()
                                color: "#0b1f12"
                                font.bold: true
                                font.pixelSize: 14
                            }
                        }

                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 0

                            Text {
                                Layout.fillWidth: true
                                elide: Text.ElideRight
                                text: model.realName && model.realName.length > 0
                                      ? model.realName
                                      : model.name
                                color: root.textColor
                                font.pixelSize: 15
                            }
                            Text {
                                Layout.fillWidth: true
                                elide: Text.ElideRight
                                visible: text.length > 0
                                text: model.realName && model.realName !== model.name
                                      ? model.name
                                      : ""
                                color: root.textColor
                                opacity: 0.6
                                font.pixelSize: 12
                            }
                        }
                    }
                }
            }

            // Zapas na wypadek systemu bez użytkowników w userModel
            // (np. wszyscy poniżej MinimumUid) -- można wpisać nazwę ręcznie.
            TextField {
                Layout.fillWidth: true
                Layout.preferredHeight: 42
                visible: userModel.count === 0
                placeholderText: textConstants.userName
                font.pixelSize: 15
                color: root.textColor
                onTextChanged: root.userName = text

                background: Rectangle {
                    radius: 9
                    color: Qt.rgba(1, 1, 1, 0.07)
                    border.width: 1
                    border.color: parent.activeFocus
                                  ? root.accentColor
                                  : Qt.rgba(1, 1, 1, 0.16)
                }
            }

            TextField {
                id: passwordField

                Layout.fillWidth: true
                Layout.preferredHeight: 42
                placeholderText: textConstants.password
                echoMode: TextInput.Password
                font.pixelSize: 15
                color: root.textColor
                placeholderTextColor: Qt.rgba(root.textColor.r, root.textColor.g,
                                              root.textColor.b, 0.45)
                selectByMouse: true
                onAccepted: root.tryLogin()

                background: Rectangle {
                    radius: 9
                    color: Qt.rgba(1, 1, 1, 0.07)
                    border.width: 1
                    border.color: passwordField.activeFocus
                                  ? root.accentColor
                                  : Qt.rgba(1, 1, 1, 0.16)

                    Behavior on border.color {
                        ColorAnimation { duration: 120 }
                    }
                }
            }

            Label {
                Layout.fillWidth: true
                visible: text.length > 0
                text: root.errorMessage
                color: root.errorColor
                font.pixelSize: 13
                wrapMode: Text.WordWrap
                horizontalAlignment: Text.AlignHCenter
            }

            Button {
                id: loginButton

                Layout.fillWidth: true
                Layout.preferredHeight: 40
                text: textConstants.login
                font.pixelSize: 15
                font.weight: Font.DemiBold
                enabled: root.userName.length > 0
                onClicked: root.tryLogin()

                contentItem: Text {
                    text: loginButton.text
                    color: "#0b1f12"
                    font: loginButton.font
                    horizontalAlignment: Text.AlignHCenter
                    verticalAlignment: Text.AlignVCenter
                }

                background: Rectangle {
                    radius: 9
                    color: loginButton.down
                           ? Qt.darker(root.accentColor, 1.2)
                           : loginButton.hovered
                             ? Qt.lighter(root.accentColor, 1.1)
                             : root.accentColor
                    opacity: loginButton.enabled ? 1.0 : 0.5
                }
            }

            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 1
                color: Qt.rgba(1, 1, 1, 0.12)
            }

            // Wybór sesji (sessionModel: labwc, trinit --user itd.).
            RowLayout {
                Layout.fillWidth: true
                spacing: 8

                Label {
                    text: textConstants.session
                    color: root.textColor
                    opacity: 0.7
                    font.pixelSize: 13
                }

                ComboBox {
                    id: sessionCombo

                    Layout.fillWidth: true
                    model: sessionModel
                    textRole: "name"
                    currentIndex: sessionModel.lastIndex
                    font.pixelSize: 14
                }
            }

            // Akcje zasilania (widoczne tylko, gdy SDDM może je wykonać).
            RowLayout {
                Layout.fillWidth: true
                spacing: 4

                Item {
                    Layout.fillWidth: true
                }

                ActionButton {
                    text: textConstants.suspend
                    labelColor: root.textColor
                    visible: sddm.canSuspend
                    onClicked: sddm.suspend()
                }
                ActionButton {
                    text: textConstants.reboot
                    labelColor: root.textColor
                    visible: sddm.canReboot
                    onClicked: sddm.reboot()
                }
                ActionButton {
                    text: textConstants.shutdown
                    labelColor: root.textColor
                    visible: sddm.canPowerOff
                    onClicked: sddm.powerOff()
                }
            }
        }
    }

    // Po starcie fokus na haśle (nazwa użytkownika jest już wybrana).
    Component.onCompleted: passwordField.forceActiveFocus()
}
