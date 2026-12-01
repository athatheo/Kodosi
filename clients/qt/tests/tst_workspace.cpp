#include "SessionFixture.hpp"
#include "presentation/DesktopSettings.hpp"
#include "presentation/DesktopStateModel.hpp"
#include "presentation/Link.hpp"
#include "presentation/Workspace.hpp"
#include "runtime/RuntimeBridge.hpp"
#include <QJsonArray>
#include <algorithm>
#include <QJsonDocument>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QWindow>
#include <QtTest/QTest>

class Commands final : public kodosi::CommandDispatcher {
public:
    QList<QJsonObject> values;
    Result send(QByteArrayView bytes) override
    {
        values.append(QJsonDocument::fromJson(bytes.toByteArray()).object());
        return {};
    }
};
struct Fixture {
    QTemporaryDir dir;
    QString root;
    Commands commands;
    kodosi::SessionCatalogModel sessions;
    kodosi::DesktopStateModel desktop {
        std::make_unique<QSettings>(root + QStringLiteral("/ui.ini"), QSettings::IniFormat)
    };
    kodosi::DesktopSettings settings {
        std::make_unique<QSettings>(root + QStringLiteral("/terminal.ini"), QSettings::IniFormat)
    };
    kodosi::Workspace workspace { commands, sessions, desktop, settings };
    explicit Fixture(const QString& place = {})
        : root(place.isEmpty() ? dir.path() : place)
    {
        desktop.attachSessionCatalog(&sessions);
    }
};
QJsonObject onMini(int value, int restoredFrom = 0, const QString& owner = test::id(50),
    const QString& host = QStringLiteral("mini"))
{
    auto entry = test::session(value, true);
    entry.insert(QStringLiteral("ownerUserId"), owner);
    entry.insert(QStringLiteral("hostDeviceId"), host);
    if (restoredFrom != 0)
        entry.insert(QStringLiteral("restoredFrom"), test::id(restoredFrom));
    return entry;
}
bool opened(const Commands& commands, const QString& id)
{
    return std::ranges::any_of(commands.values, [&](const QJsonObject& command) {
        return command.value(QStringLiteral("type")).toString() == QStringLiteral("session.openRemote")
            && command.value(QStringLiteral("sessionId")).toString() == id;
    });
}
QJsonObject sharingQuestion(int value, const QJsonValue& asker = QJsonValue::Null)
{
    return QJsonObject { { QStringLiteral("type"), QStringLiteral("sharing.approval") },
        { QStringLiteral("approvalId"), test::id(value) }, { QStringLiteral("operation"), QStringLiteral("session.share") },
        { QStringLiteral("title"), QStringLiteral("Share “Terminal” with Ana?") },
        { QStringLiteral("message"), QStringLiteral("Ana gets full control: they can type anything as you on Mini.") },
        { QStringLiteral("consent"), QStringLiteral("I trust Ana with my computer.") },
        { QStringLiteral("confirm"), QStringLiteral("Share") }, { QStringLiteral("asker"), asker },
        { QStringLiteral("readSeconds"), 5 } };
}
QJsonObject accountEvent(const QString& userId, int epoch)
{
    QJsonObject event { { QStringLiteral("type"), userId.isEmpty() ? QStringLiteral("auth.required") : QStringLiteral("auth.ready") },
        { QStringLiteral("accountEpoch"), epoch } };
    if (!userId.isEmpty())
        event.insert(QStringLiteral("userId"), userId);
    return event;
}
class WorkspaceTest final : public QObject {
    Q_OBJECT
private slots:
    void aClosedWindowAsksUntilThePersonChoosesWhetherKodosiKeepsRunning()
    {
        QTemporaryDir dir;
        const auto file = dir.path() + QStringLiteral("/terminal.ini");
        {
            kodosi::DesktopSettings settings { std::make_unique<QSettings>(file, QSettings::IniFormat) };
            QVERIFY(!settings.keepRunningChosen());
            settings.setKeepRunning(true);
            QVERIFY(settings.keepRunningChosen());
        }
        kodosi::DesktopSettings again { std::make_unique<QSettings>(file, QSettings::IniFormat) };
        QVERIFY(again.keepRunningChosen());
        QVERIFY(again.keepRunning());
    }
    void projectChangesPublishTheMatchingDraftAndIdentity()
    {
        Fixture f;
        f.workspace.projects().open(test::id(10));
        f.workspace.projects().setPresentation(QStringLiteral("message"), QStringLiteral("Project ten draft"));
        f.workspace.projects().open(test::id(11));
        QString observedProject, observedDraft;
        connect(&f.workspace.projects(), &kodosi::ProjectsModel::contentChanged, &f.workspace, [&] {
            observedProject = f.workspace.projects().selectedProjectId();
            observedDraft = f.workspace.projects().presentation().value(QStringLiteral("message")).toString();
        });
        f.workspace.projects().open(test::id(10));
        QCOMPARE(observedProject, test::id(10));
        QCOMPARE(observedDraft, QStringLiteral("Project ten draft"));
    }

    void aProjectSendKeepsEditsMadeBeforeItsAcknowledgement()
    {
        Fixture f;
        f.workspace.projects().open(test::id(10));
        f.workspace.projects().setPresentation(QStringLiteral("message"), QStringLiteral("First message"));
        f.workspace.projects().act({{QStringLiteral("type"), QStringLiteral("post")}, {QStringLiteral("text"), QStringLiteral("First message")}});
        const auto command = f.commands.values.last();
        f.workspace.projects().setPresentation(QStringLiteral("message"), QStringLiteral("Next draft"));
        f.workspace.apply({{QStringLiteral("type"), QStringLiteral("project.result")},
            {QStringLiteral("requestId"), command.value(QStringLiteral("requestId"))},
            {QStringLiteral("operation"), QStringLiteral("project.act")},
            {QStringLiteral("projectId"), test::id(10)}, {QStringLiteral("action"), QStringLiteral("post")}}, 0);
        QCOMPARE(f.workspace.projects().presentation().value(QStringLiteral("message")).toString(), QStringLiteral("Next draft"));
        f.workspace.projects().open(test::id(11));
        f.workspace.projects().open(test::id(10));
        QCOMPARE(f.workspace.projects().presentation().value(QStringLiteral("message")).toString(), QStringLiteral("Next draft"));
    }
    void aListThatSaysTheSameKeepsTheViews()
    {
        Fixture f;
        const auto shown = [](const QString& activity) {
            auto entry = test::session(1);
            entry.insert(QStringLiteral("working"), true);
            entry.insert(QStringLiteral("activity"), activity);
            return test::snapshot({ entry });
        };
        f.workspace.apply(shown(QStringLiteral("Reading the logs")), 0);
        QSignalSpy views(&f.sessions, &kodosi::SessionCatalogModel::folderGroupsChanged);
        QSignalSpy applied(&f.sessions, &kodosi::SessionCatalogModel::authoritativeSnapshotApplied);
        f.workspace.apply(shown(QStringLiteral("Reading the logs")), 0);
        QCOMPARE(views.count(), 0);
        QCOMPARE(applied.count(), 1);
        f.workspace.apply(shown(QStringLiteral("Writing the fix")), 0);
        QCOMPARE(views.count(), 1);
        QCOMPARE(f.sessions.sessions().first().toMap().value(QStringLiteral("activity")).toString(), QStringLiteral("Writing the fix"));
    }
    void aTerminalSaysTheContextWindowOfItsAgentAndWhetherItChangesWhileItRuns()
    {
        Fixture f;
        auto entry = test::session(1);
        entry.insert(QStringLiteral("program"), QStringLiteral("copilot"));
        entry.insert(QStringLiteral("programSettings"),
            QJsonObject { { QStringLiteral("model"), QStringLiteral("gpt-6.1-sol") }, { QStringLiteral("context"), QStringLiteral("long_context") } });
        entry.insert(QStringLiteral("programPending"), QJsonObject { { QStringLiteral("context"), QStringLiteral("default") } });
        entry.insert(QStringLiteral("programLive"),
            QJsonObject { { QStringLiteral("model"), true }, { QStringLiteral("effort"), true }, { QStringLiteral("context"), true },
                { QStringLiteral("fast"), false }, { QStringLiteral("permissions"), QJsonArray {} }, { QStringLiteral("keeps"), false } });
        f.sessions.apply(test::snapshot({ entry }));
        const auto shown = f.sessions.presentationForSession(test::id(1));
        QCOMPARE(shown.value(QStringLiteral("programSettings")).toMap().value(QStringLiteral("context")).toString(), QStringLiteral("long_context"));
        QCOMPARE(shown.value(QStringLiteral("programPending")).toMap().value(QStringLiteral("context")).toString(), QStringLiteral("default"));
        QVERIFY(shown.value(QStringLiteral("programLive")).toMap().value(QStringLiteral("context")).toBool());
    }
    void folderGroupsKeepNamesAndRemoteDirectoriesPresentationOnly()
    {
        Fixture f;
        auto local = test::session(1);
        local.insert(QStringLiteral("workingDir"), QStringLiteral("/repo/project"));
        auto remote = test::session(2, true, false);
        remote.insert(QStringLiteral("workingDir"), QStringLiteral("/host/project"));
        remote.insert(QStringLiteral("ownerName"), QStringLiteral("Ana"));
        remote.insert(QStringLiteral("hostName"), QStringLiteral("Studio"));
        auto unopened = remote;
        unopened.insert(QStringLiteral("id"), test::id(3));
        unopened.insert(QStringLiteral("incarnationId"), test::id(103));
        unopened.remove(QStringLiteral("workingDir"));
        auto mine = test::session(4, true, true);
        mine.insert(QStringLiteral("workingDir"), QStringLiteral("/home/me/website"));
        mine.insert(QStringLiteral("hostName"), QStringLiteral("Mini"));
        mine.insert(QStringLiteral("hostDeviceId"), QStringLiteral("mini"));
        f.sessions.apply(test::snapshot({ unopened, remote, mine, local }));
        QStringList labels;
        for (const auto& group : f.sessions.folderGroups()) {
            const auto fields = group.toMap();
            labels.append(QStringList { fields.value(QStringLiteral("computerTitle")).toString(),
                fields.value(QStringLiteral("computerStart")).toBool() ? QStringLiteral("start") : QString {},
                fields.value(QStringLiteral("name")).toString(),
                fields.value(QStringLiteral("canStart")).toBool() ? fields.value(QStringLiteral("directory")).toString() : QString {},
                fields.value(QStringLiteral("computerId")).toString() }.join(QLatin1Char('|')));
        }
        QCOMPARE(labels, (QStringList { QStringLiteral("This computer|start|project|/repo/project|"),
            QStringLiteral("Mini|start|website|/home/me/website|mini"), QStringLiteral("Ana|start|project||"),
            QStringLiteral("Ana||||") }));
        const auto hosted = f.sessions.presentationForSession(test::id(2));
        QVERIFY(hosted.value(QStringLiteral("workingDirectory")).toString().isEmpty());
        QCOMPARE(hosted.value(QStringLiteral("displayDirectory")).toString(), QStringLiteral("/host/project"));
    }
    void remoteActivationAndClose()
    {
        Fixture f;
        auto remote = test::session(1, true, false);
        remote.insert(QStringLiteral("connectionState"), QStringLiteral("offline"));
        f.workspace.apply(test::snapshot({ remote }), 0);
        QVERIFY(f.workspace.sessionActions().activate(test::id(1)));
        QCOMPARE(f.commands.values.last().value(QStringLiteral("type")).toString(),
            QStringLiteral("session.openRemote"));
        QCOMPARE(f.desktop.selectedSessionId(), test::id(1));
        QVERIFY(f.workspace.sessionActions().close(test::id(1)));
        const auto command = f.commands.values.last();
        QCOMPARE(command.value(QStringLiteral("type")).toString(), QStringLiteral("session.close"));
        QCOMPARE(command.value(QStringLiteral("expectedRuntimeIncarnationId")).toString(), test::id(101));
        QVERIFY(f.workspace.sessionActions().minimize(test::id(1)));
        QCOMPARE(f.commands.values.last().value(QStringLiteral("type")).toString(),QStringLiteral("session.disconnect"));
        QVERIFY(f.sessions.containsSession(test::id(1)));
        QVERIFY(!f.workspace.sessionActions().share(test::id(1), {}));
    }
    void theHostMarksTerminalsThatNeedYouAndHearsWhatYouSee()
    {
        Fixture f;
        auto marked = test::session(1);
        marked.insert(QStringLiteral("attention"), true);
        f.workspace.apply(test::snapshot({ marked, test::session(2) }), 0);
        QCOMPARE(f.sessions.attention(), QStringList { test::id(1) });
        f.sessions.setVisible(test::id(2), true);
        QVERIFY(f.commands.values.isEmpty());
        f.workspace.apply({ { QStringLiteral("type"), QStringLiteral("system.ready") } }, 0);
        const auto visible = [&] { return f.commands.values.last().value(QStringLiteral("sessionIds")).toArray(); };
        QCOMPARE(f.commands.values.last().value(QStringLiteral("type")).toString(), QStringLiteral("session.visible"));
        QCOMPARE(visible(), QJsonArray { test::id(2) });
        QCOMPARE(f.commands.values.last().value(QStringLiteral("watching")), QJsonValue(false));
        QCOMPARE(f.commands.values.last().value(QStringLiteral("onScreen")), QJsonValue(false));
        f.sessions.setVisible(test::id(1), true);
        f.sessions.setVisible(test::id(1), true);
        QCOMPARE(visible(), (QJsonArray { test::id(1), test::id(2) }));
        const auto sent = f.commands.values.size();
        f.sessions.setVisible(test::id(1), false);
        QCOMPARE(f.commands.values.size(), sent);
        f.sessions.setVisible(test::id(1), false);
        QCOMPARE(visible(), QJsonArray { test::id(2) });
        f.workspace.apply(test::snapshot({ test::session(1), test::session(2) }), 0);
        QVERIFY(f.sessions.attention().isEmpty());
    }
    void aFullStageRefusesALinkedTerminalAndDisconnectsOneThatWasOnItsWay()
    {
        Fixture f;
        f.desktop.setStageLayoutMode(kodosi::DesktopStateModel::Grid);
        f.workspace.apply(accountEvent(test::id(50), 1), 1);
        QJsonArray sessions;
        for (int value = 1; value <= 6; ++value)
            sessions.append(test::session(value));
        f.workspace.apply(test::snapshot(sessions), 1);
        for (int value = 1; value <= 5; ++value)
            QVERIFY(f.workspace.sessionActions().activate(test::id(value)));
        QVERIFY(f.workspace.sessionActions().activate(test::id(7)));
        QVERIFY(opened(f.commands, test::id(7)));
        QVERIFY(f.workspace.sessionActions().activate(test::id(6)));
        QVERIFY(!f.workspace.sessionActions().activate(test::id(8)));
        QVERIFY(!opened(f.commands, test::id(8)));
        sessions.append(test::session(7, true));
        f.workspace.apply(test::snapshot(sessions), 1);
        QVERIFY(!f.desktop.stagedSessionIds().contains(test::id(7)));
        const auto last = f.commands.values.last();
        QCOMPARE(last.value(QStringLiteral("type")).toString(), QStringLiteral("session.disconnect"));
        QCOMPARE(last.value(QStringLiteral("sessionId")).toString(), test::id(7));
    }
    void thePreviousAndNextKeysGoRoundTheSessionsOnTheStage()
    {
        Fixture f;
        f.workspace.apply(accountEvent(test::id(50), 1), 1);
        f.workspace.apply(test::snapshot({ test::session(1), test::session(2) }), 1);
        QVERIFY(f.workspace.sessionActions().activate(test::id(1)));
        QVERIFY(f.workspace.sessionActions().activate(test::id(2)));
        f.desktop.selectAdjacentSession(1);
        QCOMPARE(f.desktop.selectedSessionId(), test::id(1));
        f.desktop.selectAdjacentSession(-1);
        QCOMPARE(f.desktop.selectedSessionId(), test::id(2));
    }
    void accountChangeClearsViewsAndPending()
    {
        Fixture f;
        f.workspace.apply({ { QStringLiteral("type"), QStringLiteral("auth.ready") },
            { QStringLiteral("userId"), test::id(50) }, { QStringLiteral("accountEpoch"), 1 } }, 1);
        f.workspace.apply(test::snapshot({ test::session(1) }), 0);
        QVERIFY(f.workspace.sessionActions().activate(test::id(1)));
        QVERIFY(f.workspace.sessionActions().close(test::id(1)));
        f.desktop.setLauncherPrompt(QStringLiteral("fix the build"));
        f.desktop.setLauncherFolder(QStringLiteral("/work/atlas"));
        f.desktop.setLauncherRemoteFolder(QStringLiteral("studio"), QStringLiteral("/home/me/atlas"));
        f.workspace.apply({ { QStringLiteral("type"), QStringLiteral("auth.required") },
            { QStringLiteral("accountEpoch"), 2 } }, 2);
        QVERIFY(f.desktop.stagedSessionIds().isEmpty());
        QVERIFY(f.desktop.launcherPrompt().isEmpty() && f.desktop.launcherFolder().isEmpty());
        QVERIFY(f.desktop.launcherRemoteFolders().isEmpty());
        QVERIFY(!f.workspace.sessionActions().busy());
        QVERIFY(!f.workspace.account().signedIn());
    }
    void theStageComesBackForItsAccountAfterARestart()
    {
        QTemporaryDir dir;
        const auto both = test::snapshot({ test::session(1), test::session(2) });
        {
            Fixture first(dir.path());
            first.workspace.apply(accountEvent(test::id(50), 1), 1);
            first.workspace.apply(both, 1);
            QVERIFY(first.workspace.sessionActions().activate(test::id(2)));
        }
        Fixture restarted(dir.path());
        restarted.workspace.apply(accountEvent(test::id(50), 1), 1);
        restarted.workspace.apply(test::snapshot({}), 1);
        QVERIFY(restarted.desktop.stagedSessionIds().isEmpty());
        restarted.workspace.apply(both, 1);
        QCOMPARE(restarted.desktop.stagedSessionIds(), QStringList { test::id(2) });
        QCOMPARE(restarted.desktop.selectedSessionId(), test::id(2));

        restarted.workspace.apply(accountEvent({}, 2), 2);
        restarted.workspace.apply(both, 2);
        QVERIFY(restarted.desktop.stagedSessionIds().isEmpty());
        QVERIFY(restarted.workspace.sessionActions().activate(test::id(1)));
        restarted.workspace.apply(accountEvent(test::id(50), 3), 3);
        restarted.workspace.apply(both, 3);
        QCOMPARE(restarted.desktop.stagedSessionIds(), QStringList { test::id(2) });

        Fixture signedOut(dir.path());
        signedOut.workspace.apply(accountEvent({}, 1), 1);
        signedOut.workspace.apply(both, 1);
        QCOMPARE(signedOut.desktop.stagedSessionIds(), QStringList { test::id(1) });
        QVERIFY(signedOut.workspace.sessionActions().close(test::id(1)));
        signedOut.workspace.apply(test::snapshot({ test::session(2) }), 1);
        Fixture again(dir.path());
        again.workspace.apply(accountEvent({}, 1), 1);
        again.workspace.apply(both, 1);
        QVERIFY(again.desktop.stagedSessionIds().isEmpty());
    }
    void aTerminalThatTheHostStartedAgainTakesThePlaceOfTheOneBefore()
    {
        QTemporaryDir dir;
        {
            Fixture first(dir.path());
            first.workspace.apply(accountEvent({}, 1), 1);
            first.workspace.apply(test::snapshot({ test::session(1) }), 1);
            QVERIFY(first.workspace.sessionActions().activate(test::id(1)));
        }
        Fixture restarted(dir.path());
        restarted.workspace.apply(accountEvent({}, 1), 1);
        restarted.workspace.apply(accountEvent(test::id(50), 2), 2);
        const auto restores = std::ranges::count_if(restarted.commands.values, [](const QJsonObject& command) {
            return command.value(QStringLiteral("type")).toString() == QStringLiteral("session.restore");
        });
        QCOMPARE(restores, 1);
        restarted.workspace.apply(accountEvent({}, 3), 3);
        auto again = test::session(2);
        again.insert(QStringLiteral("restoredFrom"), test::id(1));
        restarted.workspace.apply(test::snapshot({ again }), 3);
        QCOMPARE(restarted.desktop.stagedSessionIds(), QStringList { test::id(2) });
    }
    void theStageComesBackWhileASavedSignInWaitsForTheServer()
    {
        QTemporaryDir dir;
        const QJsonObject restoring { { QStringLiteral("type"), QStringLiteral("auth.restoring") },
            { QStringLiteral("reason"), QStringLiteral("offline") }, { QStringLiteral("accountEpoch"), 1 } };
        {
            Fixture first(dir.path());
            first.workspace.apply(restoring, 1);
            first.workspace.apply(test::snapshot({ test::session(1) }), 1);
            QVERIFY(first.workspace.sessionActions().activate(test::id(1)));
        }
        Fixture restarted(dir.path());
        restarted.workspace.apply(restoring, 1);
        auto again = test::session(2);
        again.insert(QStringLiteral("restoredFrom"), test::id(1));
        restarted.workspace.apply(test::snapshot({ again }), 1);
        QCOMPARE(restarted.desktop.stagedSessionIds(), QStringList { test::id(2) });
    }
    void aNotificationOpensItsTerminalOrTheOneThatStartedAgainOrElseTheList()
    {
        Fixture f;
        QObject dialog;
        f.desktop.setModalVisible(&dialog, true);
        QSignalSpy dismissed(&f.desktop, &kodosi::DesktopStateModel::dialogsDismissed);
        f.workspace.sessionActions().openNotified(test::id(1), {});
        QCOMPARE(dismissed.size(), 1);
        auto again = test::session(2);
        again.insert(QStringLiteral("restoredFrom"), test::id(9));
        auto friendsAgain = test::session(3, true, false);
        friendsAgain.insert(QStringLiteral("restoredFrom"), test::id(8));
        f.workspace.apply(test::snapshot({ test::session(1), again, friendsAgain }), 0);
        QCOMPARE(f.desktop.selectedSessionId(), test::id(1));

        f.desktop.setActiveView(kodosi::DesktopStateModel::Settings);
        f.workspace.sessionActions().openNotified(test::id(9), {});
        QCOMPARE(f.desktop.selectedSessionId(), test::id(2));
        QCOMPARE(f.desktop.activeView(), kodosi::DesktopStateModel::Sessions);

        for (const int gone : { 8, 7 }) {
            f.desktop.setActiveView(kodosi::DesktopStateModel::Settings);
            f.desktop.setSidebarOpen(false);
            f.workspace.sessionActions().openNotified(test::id(gone), {});
            QCOMPARE(f.desktop.selectedSessionId(), test::id(2));
            QCOMPARE(f.desktop.activeView(), kodosi::DesktopStateModel::Sessions);
            QVERIFY(f.desktop.sidebarOpen());
        }
        QVERIFY(f.workspace.error().isEmpty());
        QVERIFY(f.desktop.lastError().isEmpty());
        QVERIFY(!opened(f.commands, test::id(8)) && !opened(f.commands, test::id(7)));
    }
    void singleViewGivesTheStageBackToTheChosenTerminalUnlessThePersonUsedItsStandIn()
    {
        Fixture f;
        f.workspace.apply(accountEvent(test::id(50), 1), 1);
        f.workspace.apply(test::snapshot({ onMini(1), onMini(2), onMini(3) }), 1);
        for (const int shown : { 1, 2, 3 })
            QVERIFY(f.workspace.sessionActions().activate(test::id(shown)));
        f.workspace.apply(test::snapshot({ onMini(4, 1), onMini(5, 2), onMini(6, 3) }), 1);
        QCOMPARE(f.desktop.stagedSessionIds(), (QStringList { test::id(4), test::id(5), test::id(6) }));
        QCOMPARE(f.desktop.selectedSessionId(), test::id(6));

        f.workspace.apply(test::snapshot({ onMini(4) }), 1);
        QCOMPARE(f.desktop.selectedSessionId(), test::id(4));
        f.workspace.apply(test::snapshot({ onMini(4), onMini(7, 6) }), 1);
        QCOMPARE(f.desktop.selectedSessionId(), test::id(7));

        f.workspace.apply(test::snapshot({ onMini(4) }), 1);
        QCOMPARE(f.desktop.selectedSessionId(), test::id(4));
        f.desktop.keepShown();
        f.workspace.apply(test::snapshot({ onMini(4), onMini(8, 7) }), 1);
        QCOMPARE(f.desktop.stagedSessionIds(), (QStringList { test::id(4), test::id(8) }));
        QCOMPARE(f.desktop.selectedSessionId(), test::id(4));
    }
    void aTerminalThatAnotherComputerStartedAgainTakesThePlaceAndFocusOfTheOneThatEnded()
    {
        Fixture f;
        f.workspace.apply(accountEvent(test::id(50), 1), 1);
        f.workspace.apply(test::snapshot({ onMini(1), onMini(2) }), 1);
        QVERIFY(f.workspace.sessionActions().activate(test::id(1)));
        QVERIFY(f.workspace.sessionActions().activate(test::id(2)));
        QVERIFY(f.desktop.selectSession(test::id(1)));
        QCOMPARE(f.desktop.stageLayoutMode(), kodosi::DesktopStateModel::Focus);
        f.workspace.projects().open(test::id(10));
        f.workspace.projects().setPresentation(QStringLiteral("terminal"), test::id(1));
        f.workspace.apply(test::snapshot({ onMini(2) }), 1);
        QCOMPARE(f.desktop.stagedSessionIds(), QStringList { test::id(2) });
        QCOMPARE(f.desktop.selectedSessionId(), test::id(2));
        QCOMPARE(f.desktop.stageLayoutMode(), kodosi::DesktopStateModel::Focus);
        f.workspace.apply(test::snapshot({ onMini(2), onMini(3, 1) }), 1);
        QCOMPARE(f.desktop.stagedSessionIds(), (QStringList { test::id(3), test::id(2) }));
        QCOMPARE(f.desktop.selectedSessionId(), test::id(3));
        QCOMPARE(f.desktop.stageLayoutMode(), kodosi::DesktopStateModel::Focus);
        QVERIFY(opened(f.commands, test::id(3)));
        QCOMPARE(f.workspace.projects().presentation().value(QStringLiteral("terminal")).toString(), test::id(3));
    }
    void aTerminalFollowsNoRestartOnAnotherComputerOfAnotherPersonOrAfterAClose()
    {
        Fixture f;
        f.workspace.apply(accountEvent(test::id(50), 1), 1);
        f.workspace.apply(test::snapshot({ onMini(1), onMini(2) }), 1);
        QVERIFY(f.workspace.sessionActions().activate(test::id(1)));
        QVERIFY(f.workspace.sessionActions().activate(test::id(2)));
        QVERIFY(f.workspace.sessionActions().close(test::id(2)));
        f.workspace.apply(test::snapshot({}), 1);
        QVERIFY(f.desktop.stagedSessionIds().isEmpty());
        QJsonArray restarts { onMini(3, 1, test::id(50), QStringLiteral("air")), onMini(4, 1, test::id(51)), onMini(5, 2) };
        f.workspace.apply(test::snapshot(restarts), 1);
        QVERIFY(f.desktop.stagedSessionIds().isEmpty());
        restarts.append(onMini(6, 1));
        f.workspace.apply(test::snapshot(restarts), 1);
        QCOMPARE(f.desktop.stagedSessionIds(), QStringList { test::id(6) });
    }
    void aTerminalWhoseCloseFailedStillFollowsItsRestart()
    {
        Fixture f;
        f.workspace.apply(accountEvent(test::id(50), 1), 1);
        f.workspace.apply(test::snapshot({ onMini(1) }), 1);
        QVERIFY(f.workspace.sessionActions().activate(test::id(1)));
        QVERIFY(f.workspace.sessionActions().close(test::id(1)));
        f.workspace.apply({ { QStringLiteral("type"), QStringLiteral("session.error") },
            { QStringLiteral("requestId"), f.commands.values.last().value(QStringLiteral("requestId")) },
            { QStringLiteral("operation"), QStringLiteral("session.close") },
            { QStringLiteral("message"), QStringLiteral("The computer did not answer.") } }, 1);
        f.workspace.apply(test::snapshot({ onMini(2, 1) }), 1);
        QCOMPARE(f.desktop.stagedSessionIds(), QStringList { test::id(2) });
    }
    void aTerminalWithoutAccessOrThatClosesKeepsItsTileButOpensNoMore()
    {
        Fixture f;
        f.workspace.apply(accountEvent(test::id(50), 1), 1);
        f.workspace.apply(test::snapshot({ onMini(1), onMini(2), onMini(3) }), 1);
        QVERIFY(f.workspace.sessionActions().activate(test::id(1)));
        QVERIFY(f.workspace.sessionActions().activate(test::id(2)));
        const auto with = [](QJsonObject entry, const QString& field, const QString& value) {
            entry.insert(field, value);
            return entry;
        };
        f.workspace.apply(test::snapshot({ with(onMini(1), QStringLiteral("connectionState"), QStringLiteral("blocked")),
                              with(onMini(2), QStringLiteral("status"), QStringLiteral("closing")),
                              with(onMini(3), QStringLiteral("connectionState"), QStringLiteral("blocked")) }),
            1);
        QCOMPARE(f.desktop.stagedSessionIds(), (QStringList { test::id(1), test::id(2) }));
        QVERIFY(!f.desktop.stageSession(test::id(3), true));
        QVERIFY(!f.desktop.stageSession(test::id(2), true));
        QCOMPARE(f.desktop.stagedSessionIds(), (QStringList { test::id(1), test::id(2) }));
    }
    void aTerminalThatMakesRoomInTheSingleViewIsDisconnected()
    {
        Fixture f;
        f.workspace.apply(accountEvent(test::id(50), 1), 1);
        QJsonArray sessions;
        for (int value = 1; value <= 7; ++value)
            sessions.append(onMini(value));
        f.workspace.apply(test::snapshot(sessions), 1);
        for (int value = 1; value <= 7; ++value)
            QVERIFY(f.workspace.sessionActions().activate(test::id(value)));
        QCOMPARE(f.desktop.stagedSessionIds().size(), 6);
        QVERIFY(!f.desktop.stagedSessionIds().contains(test::id(1)));
        const auto last = f.commands.values.last();
        QCOMPARE(last.value(QStringLiteral("type")).toString(), QStringLiteral("session.disconnect"));
        QCOMPARE(last.value(QStringLiteral("sessionId")).toString(), test::id(1));
    }
    void aListKeepsTheOrderOfADropUntilTheRuntimeAnswersAlsoThroughAListThatItSentBefore()
    {
        Fixture f;
        const auto shown = [&f] {
            QStringList ids;
            for (const auto& session : f.sessions.folderGroups().first().toMap().value(QStringLiteral("sessions")).toList())
                ids.append(session.toMap().value(QStringLiteral("id")).toString());
            return ids;
        };
        const auto answer = [&f](const QString& type) {
            return QJsonObject { { QStringLiteral("type"), type },
                { QStringLiteral("requestId"), f.commands.values.last().value(QStringLiteral("requestId")) },
                { QStringLiteral("operation"), QStringLiteral("session.arrange") },
                { QStringLiteral("message"), QStringLiteral("The runtime is busy.") } };
        };
        const QStringList listed { test::id(1), test::id(2), test::id(3) };
        const auto listing = test::snapshot({ test::session(1), test::session(2), test::session(3) });
        f.workspace.apply(accountEvent(test::id(50), 1), 1);
        f.workspace.apply(listing, 1);
        QCOMPARE(shown(), listed);
        const QStringList arranged { test::id(3), test::id(1), test::id(2) };
        f.workspace.sessionActions().arrange(arranged);
        QCOMPARE(shown(), arranged);
        const auto sent = f.commands.values.last();
        QCOMPARE(sent.value(QStringLiteral("type")).toString(), QStringLiteral("session.arrange"));
        QCOMPARE(sent.value(QStringLiteral("sessionIds")).toArray(), QJsonArray::fromStringList(arranged));
        f.workspace.apply(listing, 1);
        QCOMPARE(shown(), arranged);
        const auto older = answer(QStringLiteral("session.result"));
        f.workspace.sessionActions().arrange({ test::id(2), test::id(3), test::id(1) });
        f.workspace.apply(older, 1);
        f.workspace.apply(listing, 1);
        QCOMPARE(shown(), (QStringList { test::id(2), test::id(3), test::id(1) }));
        f.workspace.apply(answer(QStringLiteral("session.result")), 1);
        f.workspace.apply(listing, 1);
        QCOMPARE(shown(), listed);
        f.workspace.sessionActions().arrange(arranged);
        f.workspace.apply(answer(QStringLiteral("session.error")), 1);
        QCOMPARE(shown(), listed);
    }
    void thePinnedSessionsKeepTheOrderThatThePersonPutThemIn()
    {
        QTemporaryDir dir;
        {
            Fixture first(dir.path());
            first.workspace.apply(accountEvent(test::id(50), 1), 1);
            first.desktop.togglePin(test::id(1));
            first.desktop.togglePin(test::id(2));
            first.desktop.arrangePins({ test::id(2), test::id(1) });
        }
        Fixture reopened(dir.path());
        reopened.workspace.apply(accountEvent(test::id(50), 1), 1);
        QCOMPARE(reopened.desktop.pinnedSessionIds(), (QStringList { test::id(2), test::id(1) }));
    }
    void aRequestThatWaitsWhenTheAppFallsBehindEndsWithTheWordsAndTheChosenProjectStays()
    {
        Fixture f;
        const auto words = QStringLiteral("Kodosi cannot tell if that worked. Check before you try again.");
        f.workspace.projects().open(test::id(11));
        f.workspace.projects().rename(QStringLiteral("Plans"));
        QVERIFY(f.workspace.projects().busy());
        f.workspace.abandonPending(words);
        QVERIFY(!f.workspace.projects().busy());
        QCOMPARE(f.workspace.error(), words);
        QCOMPARE(f.workspace.projects().selectedProjectId(), test::id(11));
    }
    void friendDeviceAndShareCommandsStaySeparate()
    {
        Fixture f;
        f.workspace.apply({ { QStringLiteral("type"), QStringLiteral("auth.ready") },
            { QStringLiteral("userId"), test::id(50) }, { QStringLiteral("accountEpoch"), 1 } }, 1);
        f.workspace.apply(test::snapshot({ test::session(1), test::session(2, true, true) }), 0);
        QVERIFY(f.workspace.sessionActions().share(test::id(1), { test::id(51) }));
        auto command = f.commands.values.last();
        QCOMPARE(command.value(QStringLiteral("type")).toString(), QStringLiteral("session.share"));
        QVERIFY(!command.contains(QStringLiteral("access")));
        QCOMPARE(command.value(QStringLiteral("userIds")).toArray().size(), 1);
        QVERIFY(f.workspace.sessionActions().share(test::id(2), { test::id(51) }));
        QCOMPARE(f.commands.values.last().value(QStringLiteral("sessionId")).toString(), test::id(2));
        QVERIFY(f.workspace.sessionActions().attachProject(test::id(2), test::id(10)));
        f.workspace.people().verify(QStringLiteral("friend"), QStringLiteral(" kodosi:friend:abcd \n"));
        command = f.commands.values.last();
        QCOMPARE(command.value(QStringLiteral("type")).toString(), QStringLiteral("friends.verify"));
        QCOMPARE(command.value(QStringLiteral("invite")).toString(), QStringLiteral("kodosi:friend:abcd"));
        const QJsonObject invite { { QStringLiteral("type"), QStringLiteral("friends.result") },
            { QStringLiteral("operation"), QStringLiteral("friends.invite") },
            { QStringLiteral("text"), QStringLiteral("kodosi:owner:abcd") },
            { QStringLiteral("accountUserId"), test::id(50) }, { QStringLiteral("accountEpoch"), 1 } };
        QSignalSpy copied(&f.workspace.people(), &kodosi::PeopleModel::inviteCopied);
        f.workspace.apply(invite, 1);
        QCOMPARE(copied.count(), 0);
        f.workspace.people().copyInvite();
        QCOMPARE(f.commands.values.last().value(QStringLiteral("type")).toString(),
            QStringLiteral("friends.invite"));
        f.workspace.apply(invite, 1);
        f.workspace.apply(invite, 1);
        QCOMPARE(copied.count(), 1);
    }
    void eachSharingQuestionShowsOnceInTheOrderItCameUntilItIsAnsweredOrEnds()
    {
        Fixture f;
        auto& sharing = f.workspace.sharing();
        const auto ended = [](int value) {
            return QJsonObject { { QStringLiteral("type"), QStringLiteral("sharing.approvalEnded") },
                { QStringLiteral("approvalId"), test::id(value) }, { QStringLiteral("outcome"), QStringLiteral("expired") } };
        };
        const auto shown = [&] { return sharing.question().value(QStringLiteral("approvalId")).toString(); };
        QSignalSpy changed(&sharing, &kodosi::SharingModel::questionChanged);
        for (const int value : { 1, 2, 3, 1 })
            f.workspace.apply(sharingQuestion(value), 0);
        QCOMPARE(shown(), test::id(1));
        QCOMPARE(sharing.question().value(QStringLiteral("confirm")).toString(), QStringLiteral("Share"));
        f.workspace.apply(ended(2), 0);
        QCOMPARE(changed.count(), 1);
        sharing.answer(test::id(1), false);
        QCOMPARE(f.commands.values.size(), 1);
        const auto answer = f.commands.values.last();
        QCOMPARE(answer.value(QStringLiteral("type")).toString(), QStringLiteral("sharing.answer"));
        QCOMPARE(answer.value(QStringLiteral("approvalId")).toString(), test::id(1));
        QCOMPARE(answer.value(QStringLiteral("allow")), QJsonValue(false));
        QCOMPARE(shown(), test::id(3));
        f.workspace.apply(ended(1), 0);
        QCOMPARE(shown(), test::id(3));
        f.workspace.apply(ended(3), 0);
        QVERIFY(sharing.question().isEmpty());
        QCOMPARE(f.commands.values.size(), 1);

        f.workspace.apply(sharingQuestion(4), 0);
        f.workspace.apply({ { QStringLiteral("type"), QStringLiteral("system.ready") } }, 0);
        QVERIFY(sharing.question().isEmpty());
        f.workspace.apply(sharingQuestion(4), 0);
        QCOMPARE(shown(), test::id(4));
    }
    void onlyAQuestionAskedOutsideTheAppBringsBackTheWindow()
    {
        Fixture f;
        QWindow window;
        f.desktop.attachWindow(&window);
        f.workspace.apply(sharingQuestion(1), 0);
        QVERIFY(!window.isVisible());
        f.workspace.apply(sharingQuestion(2, QStringLiteral("The kodosi command asked for this.")), 0);
        QVERIFY(window.isVisible());
    }
    void aRequestThatTheOwnerDidNotAllowEndsWithoutANotice()
    {
        Fixture f;
        f.workspace.apply(accountEvent(test::id(50), 1), 1);
        f.workspace.apply(test::snapshot({ test::session(1) }), 1);
        const auto end = [&](const QString& type, const QString& message, bool refused) {
            const auto request = f.commands.values.last();
            QJsonObject error { { QStringLiteral("type"), type }, { QStringLiteral("requestId"), request.value(QStringLiteral("requestId")) },
                { QStringLiteral("operation"), request.value(QStringLiteral("type")) }, { QStringLiteral("message"), message } };
            if (refused)
                error.insert(QStringLiteral("refused"), true);
            f.workspace.apply(error, 1);
        };
        QVERIFY(f.workspace.sessionActions().share(test::id(1), { test::id(51) }));
        QVERIFY(f.workspace.sessionActions().busy());
        end(QStringLiteral("session.error"), QStringLiteral("You did not allow this in Kodosi."), true);
        QVERIFY(!f.workspace.sessionActions().busy());
        f.workspace.people().befriend(QStringLiteral("ana"));
        end(QStringLiteral("friends.error"), QStringLiteral("Kodosi did not get your OK in time."), true);
        QVERIFY(f.workspace.error().isEmpty());
        f.workspace.people().befriend(QStringLiteral("ben"));
        end(QStringLiteral("friends.error"), QStringLiteral("No one has this username."), false);
        QCOMPARE(f.workspace.error(), QStringLiteral("No one has this username."));
    }
    void aTerminalDroppedOnAProjectShowsThereOnlyOnceItJoined()
    {
        Fixture f;
        f.workspace.apply(accountEvent(test::id(50), 1), 1);
        f.workspace.apply(test::snapshot({ onMini(1), test::session(2, true, false) }), 1);
        QVERIFY(!f.workspace.sessionActions().dropOnProject(test::id(2), test::id(10)));
        QVERIFY(f.workspace.sessionActions().dropOnProject(test::id(1), test::id(10)));
        const auto attach = f.commands.values.last();
        QCOMPARE(attach.value(QStringLiteral("type")).toString(), QStringLiteral("session.attachProject"));
        QCOMPARE(attach.value(QStringLiteral("projectId")).toString(), test::id(10));
        QVERIFY(f.desktop.stagedSessionIds().isEmpty());
        QVERIFY(f.workspace.projects().selectedProjectId().isEmpty());
        f.workspace.apply({ { QStringLiteral("type"), QStringLiteral("session.result") },
            { QStringLiteral("requestId"), attach.value(QStringLiteral("requestId")) },
            { QStringLiteral("operation"), QStringLiteral("session.attachProject") } }, 1);
        QCOMPARE(f.desktop.activeView(), kodosi::DesktopStateModel::Projects);
        QCOMPARE(f.workspace.projects().selectedProjectId(), test::id(10));
        QCOMPARE(f.workspace.projects().presentation().value(QStringLiteral("terminal")).toString(), test::id(1));
        QCOMPARE(f.desktop.stagedSessionIds(), QStringList { test::id(1) });
    }
    void closingProjectReturnsToSessionsAndProjectsFoldPersists()
    {
        QTemporaryDir dir;
        {
            Fixture first(dir.path());
            first.desktop.setProjectsCollapsed(true);
        }
        Fixture reopened(dir.path());
        QVERIFY(reopened.desktop.projectsCollapsed());
        reopened.workspace.apply(accountEvent(test::id(50), 1), 1);
        reopened.desktop.setActiveView(kodosi::DesktopStateModel::Projects);
        reopened.workspace.projects().open(test::id(10));
        QCOMPARE(reopened.desktop.activeView(), kodosi::DesktopStateModel::Projects);
        reopened.workspace.projects().open({});
        QCOMPARE(reopened.desktop.activeView(), kodosi::DesktopStateModel::Sessions);
        reopened.workspace.projects().open(test::id(10));
        reopened.desktop.setActiveView(kodosi::DesktopStateModel::Settings);
        reopened.workspace.projects().open({});
        QCOMPARE(reopened.desktop.activeView(), kodosi::DesktopStateModel::Settings);
        // Creating a project switches to Projects; losing device enrollment returns to Sessions.
        reopened.desktop.setActiveView(kodosi::DesktopStateModel::Sessions);
        reopened.workspace.projects().create(QStringLiteral("Launch"));
        const auto createId = reopened.commands.values.last().value(QStringLiteral("requestId")).toString();
        reopened.workspace.apply({ { QStringLiteral("type"), QStringLiteral("project.result") },
            { QStringLiteral("requestId"), createId },
            { QStringLiteral("operation"), QStringLiteral("project.create") } }, 1);
        QCOMPARE(reopened.desktop.activeView(), kodosi::DesktopStateModel::Projects);
        QCOMPARE(reopened.workspace.projects().selectedProjectId(), createId);
        reopened.workspace.apply({ { QStringLiteral("type"), QStringLiteral("devices.list") },
            { QStringLiteral("devices"), QJsonArray {} },
            { QStringLiteral("selfDeviceId"), QStringLiteral("dev-1") },
            { QStringLiteral("localDeviceEnrolled"), false } }, 1);
        QVERIFY(reopened.workspace.projects().selectedProjectId().isEmpty());
        QCOMPARE(reopened.desktop.activeView(), kodosi::DesktopStateModel::Sessions);
        reopened.desktop.setActiveView(kodosi::DesktopStateModel::Projects);
        reopened.workspace.projects().open(test::id(10));
        reopened.workspace.apply({ { QStringLiteral("type"), QStringLiteral("auth.ready") },
            { QStringLiteral("userId"), test::id(50) },
            { QStringLiteral("enrolled"), false } }, 1);
        QVERIFY(reopened.workspace.projects().selectedProjectId().isEmpty());
        QCOMPARE(reopened.desktop.activeView(), kodosi::DesktopStateModel::Sessions);
    }
    void theStageLayoutAndTheSelectedTerminalStayAfterARestart()
    {
        QTemporaryDir dir;
        auto restartOf = [](int number, int restoredFrom) {
            auto entry = test::session(number);
            entry.insert(QStringLiteral("restoredFrom"), test::id(restoredFrom));
            return entry;
        };
        {
            Fixture first(dir.path());
            first.workspace.apply(accountEvent(test::id(50), 1), 1);
            first.workspace.apply(test::snapshot({ test::session(1), test::session(2) }), 1);
            QVERIFY(first.workspace.sessionActions().activate(test::id(1)));
            QVERIFY(first.workspace.sessionActions().activate(test::id(2)));
            QCOMPARE(first.desktop.selectedSessionId(), test::id(2));
        }
        {
            Fixture reopened(dir.path());
            reopened.workspace.apply(accountEvent(test::id(50), 1), 1);
            reopened.workspace.apply(test::snapshot({}), 1);
            reopened.workspace.apply(test::snapshot({ restartOf(3, 1), restartOf(4, 2) }), 1);
            QCOMPARE(reopened.desktop.selectedSessionId(), test::id(4));
            QCOMPARE(reopened.desktop.stageLayoutMode(), kodosi::DesktopStateModel::Focus);
            reopened.desktop.setStageLayoutMode(kodosi::DesktopStateModel::Grid);
        }
        Fixture grid(dir.path());
        QCOMPARE(grid.desktop.stageLayoutMode(), kodosi::DesktopStateModel::Grid);
        grid.workspace.apply(accountEvent(test::id(50), 1), 1);
        grid.workspace.apply(test::snapshot({ test::session(3), test::session(4) }), 1);
        QCOMPARE(grid.desktop.stageLayoutMode(), kodosi::DesktopStateModel::Grid);
        QCOMPARE(grid.desktop.selectedSessionId(), test::id(4));
    }
    void aPathInTheAnswerOfAnotherComputersDosiIsOnThatComputer()
    {
        Fixture f;
        const auto answered = [&f](const QString& id, const QString& computer) {
            QJsonObject item { { QStringLiteral("id"), id }, { QStringLiteral("turn"), QStringLiteral("t1") },
                { QStringLiteral("at"), 1000 },
                { QStringLiteral("body"), QJsonObject { { QStringLiteral("kind"), QStringLiteral("text") },
                                              { QStringLiteral("text"), QStringLiteral("See /home/ana/plan.md") },
                                              { QStringLiteral("live"), false } } } };
            if (!computer.isEmpty())
                item.insert(QStringLiteral("computer"), computer);
            f.workspace.apply({ { QStringLiteral("type"), QStringLiteral("dosi.item") }, { QStringLiteral("item"), item } }, 0);
        };
        answered(QStringLiteral("elsewhere"), QStringLiteral("studio"));
        answered(QStringLiteral("here"), {});
        QHash<QString, QString> computers;
        for (const auto& row : f.workspace.dosi().rows())
            computers.insert(row.toMap().value(QStringLiteral("id")).toString(), row.toMap().value(QStringLiteral("computer")).toString());
        QCOMPARE(computers.value(QStringLiteral("here")), QString());
        const auto decision = kodosi::decideLink(QStringLiteral("/home/ana/plan.md"), computers.value(QStringLiteral("elsewhere")));
        QCOMPARE(decision.action, kodosi::LinkDecision::Action::Refuse);
        QCOMPARE(decision.reason, QStringLiteral("The file is on studio."));
    }
};
QTEST_MAIN(WorkspaceTest)
#include "tst_workspace.moc"
