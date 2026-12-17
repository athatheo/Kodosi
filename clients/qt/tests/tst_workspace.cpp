#include "SessionFixture.hpp"
#include "presentation/AgentLauncherModel.hpp"
#include "presentation/AgentPictures.hpp"
#include "presentation/DesktopSettings.hpp"
#include "presentation/DesktopStateModel.hpp"
#include "presentation/Link.hpp"
#include "presentation/Workspace.hpp"
#include "runtime/RuntimeBridge.hpp"
#include <QImage>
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
    Fixture()
        : root(dir.path())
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
    void aLatePollCannotEraseAnUpdateButAFreshPollCanDiscoverARestart()
    {
        Commands commands;
        kodosi::AgentLauncherModel launcher(commands);
        const auto reply = [&](const QJsonObject& request, int revision, const QString& agent) {
            QJsonArray tasks;
            if (!agent.isEmpty())
                tasks.append(QJsonObject { { QStringLiteral("agent"), agent }, { QStringLiteral("kind"), QStringLiteral("update") },
                    { QStringLiteral("status"), QStringLiteral("running") } });
            launcher.apply({ { QStringLiteral("type"), QStringLiteral("provider.result") },
                { QStringLiteral("requestId"), request.value(QStringLiteral("requestId")) },
                { QStringLiteral("result"), QJsonObject { { QStringLiteral("revision"), revision }, { QStringLiteral("tasks"), tasks } } } });
        };
        launcher.watchTasks(true);
        const auto initial = commands.values.last();
        launcher.updateAgent(QStringLiteral("codex"));
        reply(commands.values.last(), 8, QStringLiteral("codex"));
        reply(initial, 0, {});
        QCOMPARE(launcher.tasks().keys(), QStringList { QStringLiteral("codex") });
        QCOMPARE(commands.values.last().value(QStringLiteral("after")).toInt(), 8);
        const auto next = commands.values.last();
        launcher.installAgent(QStringLiteral("copilot"));
        const auto late = commands.values.last();
        reply(next, 1, QStringLiteral("claude"));
        QCOMPARE(launcher.tasks().keys(), QStringList { QStringLiteral("claude") });
        QCOMPARE(commands.values.last().value(QStringLiteral("after")).toInt(), 1);
        reply(late, 9, QStringLiteral("copilot"));
        QCOMPARE(launcher.tasks().keys(), QStringList { QStringLiteral("claude") });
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
    void dosiFileRepliesPreserveNewerEditsAndStopAtSignOut()
    {
        Fixture f;
        f.workspace.apply(accountEvent(test::id(50), 1), 1);
        auto* file = f.workspace.dosi().memory();
        const auto reply = [&](const QJsonObject& command, const QString& text) {
            f.workspace.apply({ { QStringLiteral("type"), QStringLiteral("dosi.result") },
                { QStringLiteral("operation"), command.value(QStringLiteral("type")) },
                { QStringLiteral("requestId"), command.value(QStringLiteral("requestId")) },
                { QStringLiteral("memory"), QJsonObject { { QStringLiteral("text"), text }, { QStringLiteral("edited"), true } } } }, 1);
        };
        file->load();
        reply(f.commands.values.last(), QStringLiteral("first"));
        file->load();
        const auto refresh = f.commands.values.last();
        file->setText(QStringLiteral("second"));
        file->save();
        const auto write = f.commands.values.last();
        QCOMPARE(write.value(QStringLiteral("text")).toString(), QStringLiteral("second"));
        file->setText(QStringLiteral("third"));
        reply(refresh, QStringLiteral("earlier"));
        QVERIFY(file->saving());
        reply(write, QStringLiteral("second"));
        QVERIFY(file->dirty() && !file->saving());
        QCOMPARE(file->text(), QStringLiteral("third"));
        file->restore();
        QVERIFY(f.commands.values.last().value(QStringLiteral("text")).isNull());
        f.workspace.abandonPending(QStringLiteral("lost"));
        QVERIFY(file->dirty() && !file->saving());
        QCOMPARE(file->text(), QStringLiteral("third"));
        file->save();
        const auto late = f.commands.values.last();
        f.workspace.apply(accountEvent({}, 2), 2);
        reply(late, QStringLiteral("third"));
        QVERIFY(!file->loaded() && file->text().isEmpty());
    }
    void accountChangeClearsViewsAndPending()
    {
        Fixture f;
        f.workspace.apply({ { QStringLiteral("type"), QStringLiteral("auth.ready") },
            { QStringLiteral("userId"), test::id(50) }, { QStringLiteral("accountEpoch"), 1 } }, 1);
        f.workspace.apply(test::snapshot({ test::session(1) }), 0);
        QVERIFY(f.workspace.sessionActions().activate(test::id(1)));
        QVERIFY(f.workspace.sessionActions().close(test::id(1)));
        f.desktop.setLauncherPrompt(QStringLiteral("fix the build\nthen report back"));
        f.desktop.setLauncherCommand(QStringLiteral("pwd"));
        f.desktop.setLauncherFolder(QStringLiteral("/work/atlas"));
        f.desktop.setLauncherRemoteFolder(QStringLiteral("studio"), QStringLiteral("/home/me/atlas"));
        f.workspace.apply({ { QStringLiteral("type"), QStringLiteral("auth.required") },
            { QStringLiteral("accountEpoch"), 2 } }, 2);
        QVERIFY(f.desktop.stagedSessionIds().isEmpty());
        QVERIFY(f.desktop.launcherPrompt().isEmpty() && f.desktop.launcherCommand().isEmpty());
        QVERIFY(f.desktop.launcherFolder().isEmpty());
        QVERIFY(f.desktop.launcherRemoteFolders().isEmpty());
        QVERIFY(!f.workspace.sessionActions().busy());
        QVERIFY(!f.workspace.account().signedIn());
    }
    void aReplacementSignInDoesNotInheritUsageUnderTheSameAccountName()
    {
        Commands commands;
        kodosi::AgentLauncherModel launcher(commands);
        const auto reply = [&](const QJsonObject& request, const QJsonObject& result) {
            launcher.apply({ { QStringLiteral("type"), QStringLiteral("provider.result") },
                { QStringLiteral("requestId"), request.value(QStringLiteral("requestId")) },
                { QStringLiteral("result"), result } });
        };
        const auto signIn = [&](const QString& identity) {
            launcher.refresh(true);
            const QJsonObject account { { QStringLiteral("name"), QStringLiteral("default") },
                { QStringLiteral("identity"), identity } };
            const QJsonObject work { { QStringLiteral("name"), QStringLiteral("work") },
                { QStringLiteral("identity"), QStringLiteral("office") } };
            const QJsonObject info { { QStringLiteral("agent"), QStringLiteral("codex") },
                { QStringLiteral("installed"), true }, { QStringLiteral("reportsUsage"), true },
                { QStringLiteral("accounts"), QJsonArray { account, work } } };
            reply(commands.values.last(), { { QStringLiteral("agents"), QJsonArray { info } } });
        };
        const auto usage = [](int used) {
            const QJsonObject limit { { QStringLiteral("minutes"), 300 }, { QStringLiteral("used"), used } };
            const QJsonObject account { { QStringLiteral("agent"), QStringLiteral("codex") },
                { QStringLiteral("account"), QStringLiteral("default") },
                { QStringLiteral("limits"), QJsonArray { limit } } };
            auto work = account;
            work.insert(QStringLiteral("account"), QStringLiteral("work"));
            return QJsonObject { { QStringLiteral("accounts"), QJsonArray { account, work } } };
        };

        auto visible = connect(&launcher, &kodosi::AgentLauncherModel::usageSourcesChanged,
            &launcher, &kodosi::AgentLauncherModel::refreshUsage);
        launcher.refreshUsage();
        QVERIFY(commands.values.isEmpty());
        signIn(QStringLiteral("one"));
        QVERIFY(launcher.loadingUsage());
        reply(commands.values.last(), usage(75));
        QCOMPARE(launcher.usageNearest().toMap().value(QStringLiteral("used")).toInt(), 75);

        signIn(QStringLiteral("one"));
        QVERIFY(!launcher.loadingUsage());
        launcher.refreshUsage();
        const auto stale = commands.values.last();
        signIn(QStringLiteral("two"));
        QCOMPARE(launcher.usage().keys(), QStringList { QStringLiteral("codex/work") });
        QCOMPARE(launcher.usageNearest().toMap().value(QStringLiteral("used")).toInt(), 75);
        QVERIFY(launcher.loadingUsage());
        const auto current = commands.values.last();
        reply(stale, usage(79));
        QCOMPARE(launcher.usage().keys(), QStringList { QStringLiteral("codex/work") });
        QCOMPARE(launcher.usageNearest().toMap().value(QStringLiteral("used")).toInt(), 75);
        QVERIFY(launcher.loadingUsage());
        reply(current, usage(2));
        QCOMPARE(launcher.usageNearest().toMap().value(QStringLiteral("used")).toInt(), 2);

        disconnect(visible);
        signIn(QStringLiteral("three"));
        QVERIFY(!launcher.loadingUsage());
        QVERIFY(!launcher.usage().contains(QStringLiteral("codex/default")));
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
    void aRemoteCanvasReturnsToItsAccountWhenTheHostRestarts()
    {
        Fixture f;
        f.workspace.apply(accountEvent(test::id(50), 1), 1);
        f.workspace.apply(test::snapshot({ onMini(1), onMini(2) }), 1);
        QVERIFY(f.workspace.sessionActions().activate(test::id(1)));
        QVERIFY(f.workspace.sessionActions().activate(test::id(2)));
        f.desktop.togglePin(test::id(1));
        f.desktop.openCanvas(test::id(1));
        f.workspace.apply(test::snapshot({ onMini(2) }), 1);

        f.workspace.apply(accountEvent(test::id(51), 2), 2);
        f.workspace.apply(test::snapshot({ onMini(3, 1) }), 2);
        QVERIFY(f.desktop.stagedSessionIds().isEmpty());
        QVERIFY(f.desktop.pinnedSessionIds().isEmpty());
        QVERIFY(f.desktop.canvasSessionId().isEmpty());

        f.workspace.apply(accountEvent(test::id(50), 3), 3);
        f.workspace.apply(test::snapshot({ onMini(2), onMini(4, 1, test::id(50), QStringLiteral("air")) }), 3);
        QVERIFY(f.desktop.canvasSessionId().isEmpty());
        f.workspace.apply(test::snapshot({ onMini(2), onMini(3, 1) }), 3);
        QCOMPARE(f.desktop.stagedSessionIds(), (QStringList { test::id(3), test::id(2) }));
        QCOMPARE(f.desktop.pinnedSessionIds(), QStringList { test::id(3) });
        QCOMPARE(f.desktop.canvasSessionId(), test::id(3));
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
    void aNewSessionOpensInTheProjectSentToTheRuntime()
    {
        Fixture f;
        f.workspace.apply(accountEvent(test::id(50), 1), 1);
        auto& projects = f.workspace.projects();
        projects.open(test::id(10));
        const auto chosen = test::id(11);
        QVERIFY(f.workspace.sessionActions().create({}, {}, {}, {}, chosen));
        const auto request = f.commands.values.last();
        QCOMPARE(request.value(QStringLiteral("type")).toString(), QStringLiteral("session.create"));
        QCOMPARE(request.value(QStringLiteral("projectId")).toString(), chosen);

        auto session = test::session(1);
        session.insert(QStringLiteral("projectId"), chosen);
        f.workspace.apply({ { QStringLiteral("type"), QStringLiteral("session.result") },
            { QStringLiteral("requestId"), request.value(QStringLiteral("requestId")) },
            { QStringLiteral("operation"), QStringLiteral("session.create") },
            { QStringLiteral("sessionId"), test::id(1) } }, 1);
        f.workspace.apply(test::snapshot({ session }), 1);
        QCOMPARE(projects.selectedProjectId(), chosen);
        QCOMPARE(projects.presentation().value(QStringLiteral("terminal")).toString(), test::id(1));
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
    void anEchoAndALateReplyCannotClearTheNextProjectDraft()
    {
        Fixture f;
        const auto user = test::id(50);
        const auto project = test::id(11);
        f.workspace.apply(accountEvent(user, 1), 1);
        auto& projects = f.workspace.projects();
        projects.open(project);
        const auto first = QStringLiteral("First");
        const auto second = QStringLiteral("Second");
        const auto message = QStringLiteral("message");
        projects.setPresentation(message, first);
        projects.act({ { QStringLiteral("type"), QStringLiteral("post") }, { QStringLiteral("text"), first } });
        const auto id = f.commands.values.last().value(QStringLiteral("requestId"));
        QVERIFY(projects.presentation().value(message).toString().isEmpty());
        QVERIFY(projects.content().value(QStringLiteral("messages")).toList().isEmpty());
        QCOMPARE(projects.messages().size(), 1);
        projects.setPresentation(message, second);
        const QJsonObject posted { { QStringLiteral("id"), id }, { QStringLiteral("position"), 1 },
            { QStringLiteral("authorId"), user }, { QStringLiteral("text"), first } };
        f.workspace.apply({ { QStringLiteral("type"), QStringLiteral("project.snapshot") },
            { QStringLiteral("content"), QJsonObject { { QStringLiteral("projectId"), project },
                { QStringLiteral("messages"), QJsonArray { posted } } } } }, 1);
        f.workspace.apply({ { QStringLiteral("type"), QStringLiteral("project.error") },
            { QStringLiteral("operation"), QStringLiteral("project.act") }, { QStringLiteral("requestId"), id },
            { QStringLiteral("message"), QStringLiteral("Late") } }, 1);
        QCOMPARE(projects.messages(), QVariantList { posted.toVariantMap() });
        QCOMPARE(projects.presentation().value(message).toString(), second);
        QVERIFY(!projects.presentation().contains(QStringLiteral("returnedPost")));
    }
    void aLostProjectAnswerKeepsTheOriginalWordsSeparateFromNewTyping()
    {
        Fixture f;
        f.workspace.apply(accountEvent(test::id(50), 1), 1);
        auto& projects = f.workspace.projects();
        projects.open(test::id(11));
        const auto message = QStringLiteral("message");
        const auto first = QStringLiteral("  First\nline");
        projects.setPresentation(message, first);
        projects.act({ { QStringLiteral("type"), QStringLiteral("post") }, { QStringLiteral("text"), first.trimmed() } });
        projects.setPresentation(message, QStringLiteral("Next"));
        f.workspace.abandonPending(QStringLiteral("Unknown"));
        QCOMPARE(projects.presentation().value(message).toString(), QStringLiteral("Next"));
        QVERIFY(projects.messages().isEmpty());
        projects.resolvePost(true);
        QCOMPARE(projects.presentation().value(message).toString(), first + QStringLiteral("\nNext"));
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
    void dosiFileReceiptsOnlyMatchDistinctFilesOnTheirOwnCanvas()
    {
        Fixture f;
        auto session = test::session(7);
        const auto files = QJsonDocument::fromJson(R"({"sequence":2,"items":[
            {"key":"/one/report.md","name":"Report","kind":"document","revision":1,"bytes":3,"changed":1},
            {"key":"/two/report.md","name":"Report","kind":"document","revision":1,"bytes":3,"changed":2}
        ]})").object();
        session.insert(QStringLiteral("dosi"), true);
        session.insert(QStringLiteral("canvas"), files);
        const auto publish = [&] { f.sessions.applyDosiCanvases({ { QStringLiteral("canvases"), QJsonArray { session } } }); };
        publish();
        const auto report = [&](const char* id, const char* file, const char* computer = "") {
            const auto body = QJsonObject { { QStringLiteral("kind"), QStringLiteral("tool") },
                { QStringLiteral("action"), QStringLiteral("show") }, { QStringLiteral("status"), QStringLiteral("done") },
                { QStringLiteral("target"), QJsonObject { { QStringLiteral("kind"), QStringLiteral("file") }, { QStringLiteral("value"), QString::fromUtf8(file) } } } };
            const auto entry = QJsonObject { { QStringLiteral("id"), QString::fromUtf8(id) }, { QStringLiteral("at"), 1000 },
                { QStringLiteral("turn"), QStringLiteral("turn") }, { QStringLiteral("computer"), QString::fromUtf8(computer) }, { QStringLiteral("body"), body } };
            f.workspace.apply({ { QStringLiteral("type"), QStringLiteral("dosi.item") }, { QStringLiteral("item"), entry } }, 0);
        };
        report("right", "/one/report.md");
        report("repeat", "/one/report.md");
        report("ambiguous", "Report");
        report("another", "/one/report.md", "Laptop");
        const auto receipts = [&] {
            QVariantList result;
            for (const auto& entry : f.workspace.dosi().rows()) {
                if (entry.toMap().value(QStringLiteral("kind")) == QStringLiteral("canvasFile"))
                    result.append(entry);
            }
            return result;
        };
        auto rows = receipts();
        QCOMPARE(rows.size(), 1);
        QCOMPARE(rows.at(0).toMap().value(QStringLiteral("name")).toString(), QStringLiteral("Report"));
        QCOMPARE(rows.at(0).toMap().value(QStringLiteral("key")).toString(), QStringLiteral("/one/report.md"));
        session.insert(QStringLiteral("workingDir"), QStringLiteral("/work/dosi"));
        session.insert(QStringLiteral("canvas"), QJsonDocument::fromJson(R"({"sequence":3,"items":[
            {"key":"/work/dosi/notes/overnight.html","name":"overnight.html","kind":"page","revision":1,"bytes":3,"changed":3}
        ]})").object());
        publish();
        report("rel", "notes/overnight.html");
        report("escape", "../overnight.html");
        rows = receipts();
        QCOMPARE(rows.size(), 1);
        QCOMPARE(rows.at(0).toMap().value(QStringLiteral("key")).toString(), QStringLiteral("/work/dosi/notes/overnight.html"));
        session.insert(QStringLiteral("isOwner"), false);
        publish();
        QVERIFY(receipts().isEmpty());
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
        QVERIFY(decision.reason.contains(QStringLiteral("studio")));
    }

    void dosiOnlyIncludesNotesInkWhenThePersonSubmitsTheDraft()
    {
        Fixture f;
        f.workspace.apply(accountEvent(test::id(50), 1), 1);
        f.workspace.apply({ { QStringLiteral("type"), QStringLiteral("dosi.snapshot") },
            { QStringLiteral("dosi"), QJsonObject { { QStringLiteral("state"), QStringLiteral("idle") } } } }, 1);
        auto& dosi = f.workspace.dosi();
        QImage line(64, 16, QImage::Format_RGB32);
        line.fill(Qt::blue);
        const auto ink = QString::fromLatin1(kodosi::pngBytes(line).toBase64());
        QVERIFY(dosi.addInk(ink));
        dosi.ask(QStringLiteral("Sketch"));
        QVERIFY(!dosi.sendingFiles());
        dosi.send(QStringLiteral("Only these words"));
        const auto separate = f.commands.values.last();
        QCOMPARE(separate.value(QStringLiteral("type")).toString(), QStringLiteral("dosi.send"));
        QVERIFY(!separate.contains(QStringLiteral("pictures")) && !separate.contains(QStringLiteral("files")));
        QCOMPARE(dosi.attachmentNames().size(), 1);
        dosi.send();
        QTRY_VERIFY(f.commands.values.last().contains(QStringLiteral("pictures")));
        const auto draft = f.commands.values.last();
        QCOMPARE(draft.value(QStringLiteral("text")).toString(), QStringLiteral("Sketch"));
        const auto pictures = draft.value(QStringLiteral("pictures")).toArray();
        QCOMPARE(pictures.size(), 1);
        QCOMPARE(QImage(pictures.first().toString()).size(), line.size());
        f.workspace.apply(accountEvent({}, 2), 2);
        QVERIFY(dosi.attachmentNames().isEmpty());
    }

    void dosiWorkingHereTracksLocalWorkAndIgnoresRemoteState()
    {
        Fixture f;
        f.workspace.apply(accountEvent(test::id(50), 1), 1);
        QVERIFY(!f.workspace.dosi().workingHere());

        QSignalSpy changed(&f.workspace.dosi(), &kodosi::DosiModel::changed);
        f.workspace.apply({ { QStringLiteral("type"), QStringLiteral("dosi.snapshot") },
            { QStringLiteral("dosi"), QJsonObject {
                { QStringLiteral("state"), QStringLiteral("working") },
                { QStringLiteral("workingHere"), false },
                { QStringLiteral("remote"), QJsonObject { { QStringLiteral("computer"), QStringLiteral("Mac") } } },
            } } }, 1);
        QVERIFY(f.workspace.dosi().busy());
        QVERIFY(!f.workspace.dosi().workingHere());
        QCOMPARE(changed.count(), 1);

        f.workspace.apply({ { QStringLiteral("type"), QStringLiteral("dosi.snapshot") },
            { QStringLiteral("dosi"), QJsonObject {
                { QStringLiteral("state"), QStringLiteral("working") },
                { QStringLiteral("workingHere"), true },
            } } }, 1);
        QVERIFY(f.workspace.dosi().workingHere());
        QCOMPARE(changed.count(), 2);

        f.workspace.apply(accountEvent({}, 2), 2);
        QVERIFY(!f.workspace.dosi().workingHere());
    }
};
QTEST_MAIN(WorkspaceTest)
#include "tst_workspace.moc"
