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
