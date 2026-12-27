pragma ComponentBehavior: Bound

import Kodosi 1.0
import QtQuick
import Kodosi.Models 1.0 as Models

/// The sheets and the questions of the window.
Item {
    id: root

    required property Commands commands
    /// It takes the keyboard after a sheet that started a session.
    required property SessionStage stage

    /// The sessions go on without the window.
    signal kept

    /// Asks once whether the sessions go on without the window. False when the person has answered.
    function askToKeepRunning(): bool {
        if (!Models.Tray.available || Models.DesktopSettings.keepRunningChosen || Models.ApplicationLifecycle.hostForeground
                || Models.Sessions.localCount() === 0)
            return false;
        (keepRunningQuestion.made() as KeepRunningQuestion).open();
        return true;
    }

    Connections {
        function onLauncher(projectId: string): void {
            if (projectId.length > 0 || !root.stage?.focusLauncher())
                (launcherSheet.made() as LauncherSheet).openFor(projectId);
        }
        function onHistory(): void {
            (historySheet.made() as HistoryView).openModal();
        }
        function onPalette(): void {
            (paletteSheet.made() as CommandPalette).open();
        }
        function onMachines(computer: string): void {
            (machinesSheet.made() as MachinesSheet).openAt(computer);
        }
        function onAbout(): void {
            (aboutSheet.made() as AboutDialog).open();
        }
        function onSignIn(): void {
            (signInSheet.made() as SignInSheet).open();
        }
        function onSignOut(): void {
            (signOutQuestion.made() as SignOutDialog).open();
        }
        function onBlock(handle: string, name: string): void {
            (blockQuestion.made() as BlockPersonDialog).ask(handle, name);
        }
        function onReport(handle: string, name: string): void {
            (reportSheet.made() as ReportDialog).ask({ kind: "person", username: handle }, name, "");
        }
        function onReportContent(subject: var, excerpt: string): void {
            (reportSheet.made() as ReportDialog).ask(subject, "", excerpt);
        }
        function onQuit(restarts: bool): void {
            (quitQuestion.made() as QuitDialog).request(restarts);
        }
        function onDetails(sessionId: string): void {
            (detailsSheet.made() as SessionDetails).openSession(sessionId);
        }
        function onShare(sessionId: string): void {
            (shareSheet.made() as ShareSheet).openSession(sessionId);
        }
        function onClose(sessionIds: var): void {
            if (Models.Sessions.of(sessionIds[0] ?? "").fields.away === true)
                (awayQuestion.made() as OfflineSessionDialog).ask(sessionIds);
            else
                (closeQuestion.made() as CloseSessionDialog).ask(sessionIds[0] ?? "");
        }

        target: Ask
    }
    Connections {
        function onAsked(link: url, shown: string, onCanvas: bool): void {
            (linkQuestion.made() as LinkDialog).ask(link, shown, onCanvas);
        }
        function onRefused(shown: string, reason: string): void {
            (linkQuestion.made() as LinkDialog).refuse(shown, reason);
        }

        target: Models.Links
    }
    Connections {
        function onRestartOffered(): void {
            Ask.quit(true);
        }

        target: Models.ApplicationLifecycle
    }

    Later {
        id: launcherSheet
        sourceComponent: LauncherSheet {
            onStarted: root.stage?.takeKeys()
        }
    }
    Later {
        id: historySheet
        sourceComponent: HistoryView {
            onResumed: root.stage?.takeKeys()
        }
    }
    Later {
        id: paletteSheet
        sourceComponent: CommandPalette {
            commands: root.commands
        }
    }
    Later {
        id: machinesSheet
        sourceComponent: MachinesSheet {}
    }
    Later {
        id: aboutSheet
        sourceComponent: AboutDialog {}
    }
    Later {
        id: signInSheet
        sourceComponent: SignInSheet {}
    }
    Later {
        id: signOutQuestion
        sourceComponent: SignOutDialog {}
    }
    Later {
        id: blockQuestion
        sourceComponent: BlockPersonDialog {}
    }
    Later {
        id: reportSheet
        sourceComponent: ReportDialog {}
    }
    Later {
        id: quitQuestion
        sourceComponent: QuitDialog {
            onAboutToShow: Models.Windows.bringToFront()
        }
    }
    Later {
        id: keepRunningQuestion
        sourceComponent: KeepRunningQuestion {
            onKept: root.kept()
        }
    }
    Later {
        id: detailsSheet
        sourceComponent: SessionDetails {}
    }
    Later {
        id: shareSheet
        sourceComponent: ShareSheet {}
    }
    Later {
        id: closeQuestion
        sourceComponent: CloseSessionDialog {}
    }
    Later {
        id: awayQuestion
        sourceComponent: OfflineSessionDialog {}
    }
    Later {
        id: linkQuestion
        sourceComponent: LinkDialog {}
    }
    StartupOverlay {}
    SharingApprovalDialog {}
}
