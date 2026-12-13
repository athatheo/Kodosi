pragma ComponentBehavior: Bound
import Kodosi 1.0
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import Kodosi.Models 1.0 as Models

ColumnLayout {
    id: root

    readonly property string signInNotice: qsTr("Agents in your private sessions on this computer can use copied sign-ins. Passkeys stay in your browser.")
    readonly property bool busy: Models.Canvas.browserWork.length > 0

    spacing: 18

    onVisibleChanged: {
        if (visible)
            Models.Canvas.openBrowserSettings();
    }

    ListGroup {
        Layout.fillWidth: true

        ListRow {
            iconName: "browser-a"
            tint: KodosiTheme.tileBlue
            title: qsTr("Kodosi Browser")
            subtitle: !Models.Canvas.browserKnown ? qsTr("Looking on this computer")
                : Models.Canvas.browserGetting >= 0 ? qsTr("Downloading, %1%").arg(Models.Canvas.browserGetting)
                : Models.Canvas.browserEngine.length > 0
                    ? [Models.Canvas.browserEngine].concat(Models.Canvas.browserDone["engine"] ?? []).join(" · ")
                : qsTr("Downloads when the shared browser first opens")

            KButton {
                Accessible.id: objectName
                compact: true
                visible: Models.Canvas.browserKnown && Models.Canvas.browserGetting < 0
                enabled: !root.busy
                working: Models.Canvas.browserWork === "engine"
                objectName: "settings.browser.get"
                text: Models.Canvas.browserEngine.length > 0 ? qsTr("Check for updates") : qsTr("Download")

                onClicked: Models.Canvas.getBrowser()
            }
        }
    }
    Timer {
        interval: 400
        repeat: true
        running: root.visible && (Models.Canvas.browserWork === "engine" || Models.Canvas.browserGetting >= 0)

        onTriggered: Models.Canvas.refreshBrowser()
    }
    ListGroup {
        Layout.fillWidth: true
        footer: qsTr("Applies right away without restarting the browser.")

        ListRow {
            id: adblock

            iconName: "shield"
            tint: KodosiTheme.tileTeal
            title: qsTr("Block ads and trackers")
            subtitle: qsTr("Uses EasyList and EasyPrivacy filter lists")

            KSwitch {
                Accessible.id: objectName
                Accessible.name: adblock.title
                checked: Models.Canvas.browserAdblock
                enabled: Models.Canvas.browserKnown && !root.busy
                objectName: "settings.browser.adblock"

                onToggled: {
                    const wanted = checked;
                    checked = Qt.binding(() => Models.Canvas.browserAdblock);
                    Models.Canvas.setBrowserPrivacy(
                        Models.Canvas.browserFormPredictions,
                        Models.Canvas.browserCrossSiteCookies,
                        wanted,
                        Models.Canvas.browserExcludedHosts
                    );
                }
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true
        visible: Models.Canvas.browserExcludedHosts.length > 0
        title: qsTr("Excluded sites")

        Repeater {
            model: Models.Canvas.browserExcludedHosts

            ListRow {
                id: excludedHost

                required property string modelData

                iconName: "shield-off"
                tint: KodosiTheme.tileAmber
                title: modelData

                KButton {
                    Accessible.id: objectName
                    compact: true
                    enabled: !root.busy
                    objectName: "settings.browser.excluded." + excludedHost.modelData
                    text: qsTr("Remove")

                    onClicked: {
                        const remaining = Models.Canvas.browserExcludedHosts.filter(host => host !== excludedHost.modelData);
                        Models.Canvas.setBrowserPrivacy(
                            Models.Canvas.browserFormPredictions,
                            Models.Canvas.browserCrossSiteCookies,
                            Models.Canvas.browserAdblock,
                            remaining
                        );
                    }
                }
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true
        footer: qsTr("Changing these restarts Kodosi Browser and reloads its pages.")

        ListRow {
            id: formPredictions

            iconName: "form"
            tint: KodosiTheme.tileGreen
            title: qsTr("Form predictions from Google")
            subtitle: qsTr("Sends Google a code for each form to help fill it in")

            KSwitch {
                Accessible.id: objectName
                Accessible.name: formPredictions.title
                checked: Models.Canvas.browserFormPredictions
                enabled: Models.Canvas.browserKnown && !root.busy
                objectName: "settings.browser.formPredictions"

                onToggled: {
                    const wanted = checked;
                    checked = Qt.binding(() => Models.Canvas.browserFormPredictions);
                    Models.Canvas.setBrowserPrivacy(
                        wanted,
                        Models.Canvas.browserCrossSiteCookies,
                        Models.Canvas.browserAdblock,
                        Models.Canvas.browserExcludedHosts
                    );
                }
            }
        }
        ListRow {
            id: crossSiteCookies

            iconName: "eye"
            tint: KodosiTheme.tilePurple
            title: qsTr("Cross-site cookies")
            subtitle: qsTr("Sites inside a page, like a YouTube video, recognize you")

            KSwitch {
                Accessible.id: objectName
                Accessible.name: crossSiteCookies.title
                checked: Models.Canvas.browserCrossSiteCookies
                enabled: Models.Canvas.browserKnown && !root.busy
                objectName: "settings.browser.crossSiteCookies"

                onToggled: {
                    const wanted = checked;
                    checked = Qt.binding(() => Models.Canvas.browserCrossSiteCookies);
                    Models.Canvas.setBrowserPrivacy(
                        Models.Canvas.browserFormPredictions,
                        wanted,
                        Models.Canvas.browserAdblock,
                        Models.Canvas.browserExcludedHosts
                    );
                }
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true
        footer: [root.signInNotice]
            .concat(Qt.platform.os === "windows" ? [qsTr("Chrome keeps its sign-ins locked on Windows, so sign in on the canvas.")] : [])
            .join(" ")

        ListRow {
            visible: Models.Canvas.browserKnown && Models.Canvas.browserSources.length === 0
            iconName: "web"
            tint: KodosiTheme.tileGraphite
            title: qsTr("No other browser on this computer")
        }
        Repeater {
            model: Models.Canvas.browserSources

            ListRow {
                id: source

                required property string modelData

                iconName: "web"
                tint: KodosiTheme.tileTeal
                title: modelData
                subtitle: Models.Canvas.browserDone[modelData] ?? ""

                KButton {
                    Accessible.id: objectName
                    compact: true
                    enabled: !root.busy
                    working: Models.Canvas.browserWork === source.modelData
                    objectName: "settings.browser.copy." + source.modelData
                    text: qsTr("Copy…")

                    onClicked: {
                        copyDialog.sourceName = source.modelData;
                        domain.clear();
                        allSites.checked = false;
                        copyDialog.open();
                    }
                }
            }
        }
    }
    ListGroup {
        Layout.fillWidth: true

        ListRow {
            iconName: "key"
            tint: KodosiTheme.tileAmber
            title: qsTr("Copied sign-ins")
            subtitle: Models.Canvas.browserSites > 0 ? qsTr("For %n sites", "", Models.Canvas.browserSites) : qsTr("None")

            KButton {
                Accessible.id: objectName
                compact: true
                enabled: !root.busy && Models.Canvas.browserSites > 0
                working: Models.Canvas.browserWork === "forget"
                objectName: "settings.browser.forget"
                text: qsTr("Remove")

                onClicked: Models.Canvas.forgetSignIns()
            }
        }
        ListRow {
            iconName: "trash"
            tint: KodosiTheme.tileRed
            title: qsTr("Browsing data")
            subtitle: Models.Canvas.browserDone["clear"] ?? qsTr("Sign-ins and site data of your private sessions")

            KButton {
                Accessible.id: objectName
                compact: true
                variant: KButton.Danger
                enabled: !root.busy
                working: Models.Canvas.browserWork === "clear"
                objectName: "settings.browser.clear"
                text: qsTr("Remove all…")

                onClicked: clearConfirmation.open()
            }
        }
    }
    PlainLabel {
        Layout.fillWidth: true
        visible: Models.Canvas.browserProblem.length > 0
        text: Models.Canvas.browserProblem
        color: KodosiTheme.ink
        wrapMode: Text.WordWrap
        padding: 10
        leftPadding: 12
        background: Raised {
            radius: KodosiTheme.radiusMd
        }
    }
    KDialog {
        id: copyDialog

        property string sourceName: ""
        standardButtons: Dialog.Ok | Dialog.Cancel
        title: qsTr("Copy sign-ins")
        onOpened: {
            const copy = standardButton(Dialog.Ok);
            copy.text = Qt.binding(() => allSites.checked ? qsTr("Copy all sites") : qsTr("Copy"));
            copy.enabled = Qt.binding(() => !root.busy && (allSites.checked || domain.text.trim().length > 0));
            domain.forceActiveFocus();
        }
        onAccepted: Models.Canvas.copySignIns(sourceName, domain.text, allSites.checked)

        ColumnLayout {
            spacing: 12
            PlainLabel {
                Layout.fillWidth: true
                Layout.preferredWidth: 330
                text: copyDialog.sourceName
                elide: Text.ElideMiddle
            }
            KTextField {
                id: domain

                Layout.fillWidth: true
                enabled: !allSites.checked
                placeholderText: qsTr("Exact domain (example.com)")
                objectName: "settings.browser.domain"
                Accessible.id: objectName
                Accessible.name: placeholderText
            }
            PlainLabel {
                Layout.fillWidth: true
                Layout.preferredWidth: 330
                color: KodosiTheme.inkMuted
                text: qsTr("Copying just mail.example.com excludes sign-ins for example.com.")
                wrapMode: Text.WordWrap
            }
            RowLayout {
                PlainLabel {
                    id: scopeLabel

                    Layout.fillWidth: true
                    text: qsTr("All sites")
                }
                KSwitch {
                    id: allSites

                    objectName: "settings.browser.allSites"
                    Accessible.id: objectName
                    Accessible.name: scopeLabel.text
                }
            }
            PlainLabel {
                Layout.fillWidth: true
                Layout.preferredWidth: 330
                color: KodosiTheme.inkMuted
                text: root.signInNotice
                wrapMode: Text.WordWrap
            }
        }
    }
    KDialog {
        id: clearConfirmation

        destructive: true
        standardButtons: Dialog.Ok | Dialog.Cancel
        title: qsTr("Remove all browsing data?")
        onOpened: standardButton(Dialog.Ok).text = qsTr("Remove all")

        onAccepted: Models.Canvas.removeBrowsingData()

        PlainLabel {
            color: KodosiTheme.inkMuted
            text: qsTr("Sites forget you in your private sessions on this computer, and open pages reload.")
            width: 380
            wrapMode: Text.WordWrap
        }
    }
}
