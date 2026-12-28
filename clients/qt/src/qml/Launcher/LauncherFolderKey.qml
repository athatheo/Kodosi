pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// The folder that the session starts in.
PickerKey {
    id: root

    required property var launcher
    required property string computer
    required property string computerName
    required property string directory
    property string purpose: "launcher"
    readonly property FolderNames names: FolderNames {
        launcher: root.launcher
        computer: root.computer
    }

    signal picked(string path)

    title: names.name(directory)
    Accessible.name: qsTr("Folder")
    tip: open ? "" : names.shown(directory)
    glyph: KIcon { size: KodosiTheme.scaled(13); name: "folder"; solid: true; color: KodosiTheme.tileTeal }
    menu: LauncherDropdown {
        id: folderMenu

        onOpened: {
            folders.reset()
            root.launcher.listFolders()
        }
        onClosed: {
            if (root.computer)
                root.launcher.closeFolders()
        }

        contentItem: LauncherFolders {
            id: folders

            launcher: root.launcher
            names: root.names
            computer: root.computer
            computerName: root.computerName
            directory: root.directory
            onPicked: path => {
                root.picked(path)
                folderMenu.close()
            }
            onChooseLocal: {
                folderMenu.close()
                Models.DesktopFiles.requestDirectory(root.purpose, root.directory)
            }
            onClosed: folderMenu.close()
        }
    }
}
