#include "SessionFixture.hpp"
#include "app/ApplicationLifecycleModel.hpp"
#include "platform/SessionNotifications.hpp"
#include "presentation/AppWindows.hpp"
#include "presentation/Link.hpp"
#include "presentation/Pipes.hpp"
#include "presentation/WorkbenchModel.hpp"
#include "presentation/Workspace.hpp"
#include "presentation/canvas/CanvasModel.hpp"
#include "presentation/notes/Notes.hpp"
#include "presentation/sessions/StageModel.hpp"
#include "presentation/settings/DesktopSettings.hpp"

#include <QFile>
#include <QImage>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QtTest/QTest>

using namespace Qt::StringLiterals;

namespace {
const auto ana = test::id(50);

struct Fixture {
    QTemporaryDir dir;
    test::Commands commands;
    kodosi::SessionCatalogModel sessions { commands };
    kodosi::Links links;
    kodosi::CanvasModel canvas { commands, sessions, links };
    QSettings windowSettings { dir.filePath(u"ui.ini"_s), QSettings::IniFormat };
    kodosi::AppWindows windows { windowSettings };
    kodosi::StageModel stage { windowSettings, sessions, canvas, windows };
    kodosi::WorkbenchModel workbench { windowSettings, sessions };
    kodosi::DesktopSettings settings { std::make_unique<QSettings>(dir.filePath(u"terminal.ini"_s), QSettings::IniFormat) };
    kodosi::Workspace workspace { commands, sessions, canvas, stage, workbench, windows, settings };

    Fixture() { commands.signIn(ana); }

    void sayDosi(const QJsonObject& state) { commands.say(u"dosi.snapshot"_s, { { u"dosi"_s, state } }); }
    void dosiTakesMessages()
    {
        commands.say(u"dosi.status"_s, { { u"dosi"_s, QJsonObject { { u"state"_s, u"idle"_s }, { u"takesMessages"_s, true } } } });
    }
    void sayItem(const QString& id, const QString& computer, const QJsonObject& body)
    {
        commands.say(u"dosi.item"_s, { { u"item"_s, QJsonObject { { u"id"_s, id }, { u"turn"_s, u"turn"_s }, { u"at"_s, 1000 },
                                           { u"computer"_s, computer.isEmpty() ? QJsonValue() : QJsonValue(computer) }, { u"body"_s, body } } } });
    }
};

struct NoNotifications final : kodosi::DesktopNotificationDriver {
    void post(const kodosi::DesktopNotification&) override { }
    void withdraw(const QString&) override { }
};

QString value(const QVariant& map, const QString& key)
{
    return map.toMap().value(key).toString();
}
}

class WorkspaceTest final : public QObject {
    Q_OBJECT
private slots:
    void nothingOfAnAccountStaysForTheNextOne()
    {
        Fixture f;
        f.commands.list({ test::session(1) });
        auto& actions = f.workspace.sessionActions();
        QVERIFY(f.workspace.opener().activate(test::id(1)));
        QVERIFY(actions.rename(test::id(1), u"Plans"_s));
        const auto late = f.commands.values.last();
        QVERIFY(actions.create(u"/work"_s, {}) && actions.starting());
        actions.draft()->edit(false, u"fix the build"_s, u"studio"_s, u"/work/atlas"_s, {});
        f.workspace.dosi().setDraft(u"private"_s);
        f.workspace.projects().open(test::id(11));
        f.commands.signIn({});
        f.commands.refuse(late, u"Too late"_s);
        QVERIFY(!f.workspace.account().signedIn() && f.workspace.error().isEmpty() && !actions.starting());
        QVERIFY(f.stage.staged().isEmpty() && f.workspace.projects().selectedProjectId().isEmpty());
        QVERIFY(actions.draft()->words() == kodosi::LaunchDraft::Words {});
        QVERIFY(f.workspace.dosi().draft().isEmpty());
    }

    void onlyASessionThatThePersonPickedTakesTheKeyboard()
    {
        Fixture f;
        f.commands.list({ test::session(1), test::session(2) });
        auto& opener = f.workspace.opener();
        QSignalSpy picked(&opener, &kodosi::SessionOpener::activated);
        f.commands.say(u"session.show"_s, { { u"sessionId"_s, test::id(1) } });
        QVERIFY(picked.isEmpty() && f.stage.selected() == test::id(1));
        QVERIFY(opener.activate(test::id(2)) && picked.size() == 1);
    }

    void anAnswerAboutAFileOfDosiNeverTakesWhatThePersonTyped()
    {
        Fixture f;
        auto* file = f.workspace.dosi().memory();
        const auto reply = [&](const QJsonObject& command, const QString& text) {
            f.commands.answer(command,
                { { u"file"_s, QJsonObject { { u"text"_s, text }, { u"edited"_s, true }, { u"revision"_s, u"revision-"_s + text } } } });
        };
        file->load();
        reply(f.commands.values.last(), u"first"_s);
        file->load();
        file->setText(u"second"_s);
        reply(f.commands.values.last(), u"concurrent edit"_s);
        file->load(true);
        const auto reload = f.commands.values.last();
        file->save();
        const auto write = f.commands.values.last();
        QCOMPARE(write["text"_L1].toString(), u"second"_s);
        QCOMPARE(write["expectedRevision"_L1].toString(), u"revision-first"_s);
        file->setText(u"third"_s);
        reply(reload, u"earlier"_s);
        QVERIFY(file->saving());
        reply(write, u"second"_s);
        QVERIFY(file->dirty() && !file->saving());
        file->save();
        f.commands.refuse(f.commands.values.last(), u"Unknown"_s);
        QVERIFY(file->dirty() && !file->saving());
        QCOMPARE(file->text(), u"third"_s);

        file->load(true);
        reply(f.commands.values.last(), u"mine"_s);
        f.sayDosi({ { u"memoryProblem"_s, u"Changed elsewhere"_s } });
        QVERIFY(file->dirty());
        QCOMPARE(file->message(), u"Changed elsewhere"_s);
        file->save();
        QCOMPARE(f.commands.values.last()["text"_L1].toString(), u"mine"_s);
    }

    void aMessageForDosiStaysInTheBoxUntilItIsReceived()
    {
        Fixture f;
        auto& dosi = f.workspace.dosi();
        QFile file(f.dir.filePath(u"plan.txt"_s));
        QVERIFY(file.open(QIODevice::WriteOnly) && file.write("plan") == 4);
        file.close();
        f.dosiTakesMessages();
        f.sayDosi({ { u"conversation"_s, QJsonObject { { u"id"_s, u"one"_s } } } });
        dosi.attachments()->addFiles({ QUrl::fromLocalFile(file.fileName()) });
        dosi.setDraft(u"Compare this"_s);
        f.sayDosi({ { u"conversation"_s, QJsonObject { { u"id"_s, u"two"_s } } } });
        dosi.send();
        dosi.send();
        QCOMPARE(f.commands.count(u"dosi.send"_s), 1);
        f.commands.refuse(f.commands.last(u"dosi.send"_s), u"Dosi is full"_s, u"notSent"_s);
        QCOMPARE(dosi.draft(), u"Compare this"_s);
        QCOMPARE(dosi.attachments()->files().size(), 1);
        QCOMPARE(f.workspace.error(), u"Dosi is full"_s);
        dosi.send();
        dosi.setDraft(u"Compare this and one more thing"_s);
        f.commands.answer(f.commands.last(u"dosi.send"_s));
        QCOMPARE(dosi.draft(), u"and one more thing"_s);
        QVERIFY(dosi.attachments()->empty() && !dosi.sending());
    }

    void aPictureOfADraftGoesOnlyWithThatDraft()
    {
        Fixture f;
        f.dosiTakesMessages();
        auto& dosi = f.workspace.dosi();
        QImage line(64, 16, QImage::Format_RGB32);
        line.fill(Qt::blue);
        const auto file = f.dir.filePath(u"line.png"_s);
        QVERIFY(line.save(file));
        dosi.attachments()->addFiles({ QUrl::fromLocalFile(file) });
        QTRY_COMPARE(dosi.attachments()->pictures().size(), 1);
        dosi.ask(u"Sketch"_s);
        dosi.send(u"Only these words"_s);
        QVERIFY(!f.commands.last(u"dosi.send"_s).contains("pictures"_L1));
        dosi.send();
        const auto draft = f.commands.last(u"dosi.send"_s);
        QCOMPARE(draft["text"_L1].toString(), u"Sketch"_s);
        QCOMPARE(QImage(draft["pictures"_L1][0].toString()).size(), line.size());
        f.commands.signIn({});
        QVERIFY(dosi.attachments()->empty());
    }

    void aFileThatWasNotSentIsNamedAtItsSession()
    {
        Fixture f;
        f.commands.list({ test::session(1) });
        QSignalSpy failed(&f.sessions, &kodosi::SessionCatalogModel::sendFailed);
        QVERIFY(f.workspace.sessionActions().pasteFiles(test::id(1), { u"/work/plan.txt"_s }));
        f.commands.refuse(f.commands.values.last(), u"Mini is away"_s, u"notSent"_s);
        QCOMPARE(failed.takeFirst(), (QVariantList { test::id(1), u"Mini is away"_s }));
    }

    void aLaunchGoesWhereThePersonWroteItAndKeepsTheirWordsUntilItStarts()
    {
        Fixture f;
        auto& actions = f.workspace.sessionActions();
        auto& draft = *actions.draft();
        const auto host = test::id(4);
        const auto command = u"make publish"_s;
        const auto online = [&](const QString& id) {
            const QJsonObject computer { { u"deviceId"_s, id }, { u"online"_s, true }, { u"canStart"_s, true } };
            f.commands.say(u"power.state"_s, { { u"computers"_s, QJsonArray { computer } } });
        };
        f.commands.say(u"devices.list"_s,
            { { u"devices"_s, QJsonArray { QJsonObject { { u"deviceId"_s, host } } } } });
        f.workspace.projects().open(test::id(10));
        draft.edit(true, command, host, u"/remote/work"_s, test::id(11));
        QVERIFY(draft.keptFolder(host, test::id(10)).isEmpty());
        QVERIFY(actions.launch({}, {}, {}, {}, {}).isEmpty());
        QVERIFY(actions.launch(host, {}, {}, {}, {}).isEmpty());
        online(host);
        const auto start = [&] { return actions.launch(host, u"/other"_s, test::id(11), {}, {}); };
        QVERIFY(!start().isEmpty());
        const auto first = f.commands.values.last();
        QCOMPARE(first["computer"_L1].toString(), host);
        QCOMPARE(first["workingDir"_L1].toString(), u"/remote/work"_s);
        QCOMPARE(first["command"_L1].toString(), command);
        QCOMPARE(first["projectId"_L1].toString(), test::id(11));
        QVERIFY(start().isEmpty());
        f.commands.refuse(first, u"No"_s);
        QCOMPARE(draft.command(), command);
        QVERIFY(!start().isEmpty());
        draft.edit(true, u"make test"_s, host, u"/remote/work"_s, test::id(11));
        f.commands.answer(f.commands.values.last());
        QCOMPARE(draft.command(), u"make test"_s);
        QVERIFY(!start().isEmpty());
        f.commands.answer(f.commands.values.last());
        QVERIFY(draft.command().isEmpty() && !draft.computer().isValid());
    }

    void aPostThatFailsComesBackBesideWhatThePersonTypedNext()
    {
        Fixture f;
        auto& projects = f.workspace.projects();
        const auto project = test::id(11);
        projects.open(project);
        auto& message = *projects.page()->message();
        const auto kept = [&] { return f.commands.last(u"draft.save"_s)["draft"_L1]["text"_L1].toString(); };
        const auto post = [&](const QString& text) {
            message.setText(text);
            projects.post();
            return f.commands.last(u"project.act"_s);
        };
        f.commands.answer(f.commands.last(u"draft.read"_s), { { u"draft"_s, QJsonObject { { u"text"_s, u"Kept"_s } } } });
        QCOMPARE(message.text(), u"Kept"_s);
        const auto first = post(u"First"_s);
        QVERIFY(message.text().isEmpty());
        QCOMPARE(projects.messages().size(), 1);
        message.setText(u"Second"_s);
        QCOMPARE(kept(), u"Second"_s);
        const QJsonObject posted { { u"id"_s, first["requestId"_L1] }, { u"position"_s, 1 }, { u"authorId"_s, ana }, { u"text"_s, u"First"_s } };
        f.commands.say(
            u"project.snapshot"_s, { { u"content"_s, QJsonObject { { u"projectId"_s, project }, { u"messages"_s, QJsonArray { posted } } } } });
        f.commands.refuse(first, u"Late"_s);
        QCOMPARE(projects.messages(), QVariantList { posted.toVariantMap() });
        QCOMPARE(message.text(), u"Second"_s);

        const auto third = post(u"  Third\nline"_s);
        message.setText(u"Next"_s);
        QCOMPARE(kept(), u"Next"_s);
        f.commands.refuse(third, u"Unknown"_s);
        QCOMPARE(projects.messages().size(), 1);
        QCOMPARE(message.text(), u"  Third\nline\nNext"_s);
        QCOMPARE(kept(), message.text());
    }

    void whatAProjectHeldGoesWithTheMembershipButNotTheUnsentWords()
    {
        Fixture f;
        auto& projects = f.workspace.projects();
        const auto id = test::id(11);
        const QJsonObject content { { u"projectId"_s, id }, { u"clearedPosition"_s, 8 } };
        const auto join = [&] {
            f.commands.say(u"projects.snapshot"_s, { { u"projects"_s, QJsonArray { QJsonObject { { u"id"_s, id } } } } });
            projects.open(id);
        };
        join();
        projects.page()->message()->setText(u"Keep me"_s);
        f.commands.say(u"project.snapshot"_s, { { u"content"_s, content } });
        projects.act({ { u"type"_s, u"read"_s }, { u"before"_s, 9 } });
        const auto read = f.commands.values.last();
        projects.listRepositories();
        const auto repositories = f.commands.values.last();
        f.commands.say(u"projects.snapshot"_s);
        QVERIFY(projects.selectedProjectId().isEmpty());
        f.commands.say(u"project.snapshot"_s, { { u"content"_s, content } });
        join();
        f.commands.say(u"project.earlier"_s, { { u"content"_s, content } });
        f.commands.answer(read, {});
        f.commands.answer(repositories, { { u"repositories"_s, QJsonObject { { u"id"_s, id } } } });
        QVERIFY(projects.content().isEmpty() && projects.repositoryChoices().isEmpty());
        QCOMPARE(projects.page()->message()->text(), u"Keep me"_s);
    }

    void aPageReadBeforeAHistoryResetCannotSkipSurvivingMessages()
    {
        Fixture f;
        auto& projects = f.workspace.projects();
        const auto id = test::id(11);
        projects.open(id);
        const auto page = [&](const QString& event, int position, int purge, bool more) {
            const QJsonObject message { { u"id"_s, test::id(position) }, { u"position"_s, position } };
            const QJsonObject content { { u"projectId"_s, id }, { u"lastMessagePurgeSequence"_s, purge },
                { u"messages"_s, QJsonArray { message } }, { u"hasOlder"_s, more } };
            f.commands.say(event, { { u"content"_s, content } });
        };
        page(u"project.snapshot"_s, 101, 0, true);
        projects.act({ { u"type"_s, u"read"_s }, { u"before"_s, 101 } });
        const auto first = f.commands.last(u"project.act"_s);
        page(u"project.snapshot"_s, 201, 301, true);
        page(u"project.earlier"_s, 1, 301, false);
        f.commands.answer(first, {});
        QVERIFY(projects.content().value(u"hasOlder"_s).toBool());
        QCOMPARE(projects.messages().size(), 1);
        projects.act({ { u"type"_s, u"read"_s }, { u"before"_s, 201 } });
        page(u"project.earlier"_s, 101, 301, true);
        QCOMPARE(projects.messages().size(), 2);
    }

    void eachSharingQuestionWaitsForItsOwnAnswer()
    {
        Fixture f;
        auto& sharing = f.workspace.sharing();
        const auto ask = [&](int number, const QString& consent = u"I trust Ana with my computer."_s) {
            f.commands.say(u"sharing.approval"_s,
                { { u"approvalId"_s, test::id(number) }, { u"title"_s, u"Share “Terminal” with Ana?"_s },
                    { u"message"_s, u"Ana gets full control: they can type anything as you on Mini."_s }, { u"consent"_s, consent },
                    { u"confirm"_s, u"Share"_s }, { u"asker"_s, QJsonValue::Null }, { u"readSeconds"_s, 5 } });
        };
        const auto end = [&](int number) { f.commands.say(u"sharing.approvalEnded"_s, { { u"approvalId"_s, test::id(number) } }); };
        const auto shown = [&] { return value(sharing.question(), u"approvalId"_s); };
        ask(9, {});
        QVERIFY(sharing.question().isEmpty());
        for (const int number : { 1, 2, 3, 1 })
            ask(number);
        QCOMPARE(shown(), test::id(1));
        end(2);
        sharing.answer(test::id(1), false);
        QCOMPARE(f.commands.count(u"sharing.answer"_s), 1);
        const auto answer = f.commands.last(u"sharing.answer"_s);
        QCOMPARE(answer["approvalId"_L1].toString(), test::id(1));
        QCOMPARE(answer["allow"_L1], QJsonValue(false));
        end(1);
        QCOMPARE(shown(), test::id(3));
        end(3);
        QVERIFY(sharing.question().isEmpty());
        ask(4);
        f.commands.say(u"system.ready"_s);
        QVERIFY(sharing.question().isEmpty());
        QCOMPARE(f.commands.count(u"sharing.answer"_s), 1);
    }

    void aPathInTheAnswerOfDosiOnAnotherComputerIsNotOpenedHere()
    {
        Fixture f;
        f.sayItem(u"elsewhere"_s, u"studio"_s, { { u"kind"_s, u"text"_s }, { u"text"_s, u"See /home/ana/plan.md"_s } });
        f.commands.say(u"dosi.rows"_s,
            { { u"from"_s, 0 }, { u"rows"_s, QJsonArray { QJsonObject { { u"kind"_s, u"item"_s }, { u"items"_s, QJsonArray { u"elsewhere"_s } } } } } });
        const auto computer = value(f.workspace.dosi().thread()->values().last(), u"computer"_s);
        const auto decision = kodosi::decideLink(u"/home/ana/plan.md"_s, computer);
        QCOMPARE(decision.action, kodosi::LinkDecision::Action::Show);
        QVERIFY(decision.reason.contains(u"studio"_s));
    }

    void everyEventOfTheContractIsHeardOrLeftAloneOnPurpose()
    {
        Fixture f;
        const kodosi::Pipes pipes { f.commands, f.commands, f.sessions };
        const kodosi::Notes notes { f.commands, true };
        NoNotifications driver;
        const kodosi::SessionNotifications notifications { f.commands, f.sessions, driver };
        kodosi::RuntimeBridge runtime;
        const kodosi::ApplicationLifecycleModel lifecycle { runtime };
        QFile contract(QStringLiteral(KODOSI_CONTRACT));
        QVERIFY(contract.open(QIODevice::ReadOnly));
        auto unheard = QJsonDocument::fromJson(contract.readAll())["events"_L1]["by type"_L1].toObject().keys();
        unheard.removeIf([&](const QString& type) { return f.commands.hears(type) || runtime.hears(type); });
        const QStringList leftAlone {
            // An answer goes to who asked.
            u"command.done"_s, u"command.error"_s, u"command.result"_s,
            // This app records no meetings.
            u"meeting.notice"_s, u"meeting.request"_s, u"meeting.state"_s,
            // For the kodosi command. The app itself shows the owner's question.
            u"sharing.waiting"_s,
            // This app has no speech.
            u"speech.frame"_s, u"speech.state"_s, u"talk.finish"_s, u"talk.state"_s,
            // No terminal rings here.
            u"term.bell"_s,
        };
        QCOMPARE(unheard, leftAlone);
    }
};
QTEST_MAIN(WorkspaceTest)
#include "tst_workspace.moc"
