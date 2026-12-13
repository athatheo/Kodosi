#include "SessionFixture.hpp"
#include "presentation/CanvasDocuments.hpp"
#include "presentation/ChatImages.hpp"
#include "presentation/ChatProse.hpp"
#include "presentation/SessionChat.hpp"
#include "runtime/RuntimeBridge.hpp"

#include <QBuffer>
#include <QClipboard>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QGuiApplication>
#include <QImage>
#include <QImageReader>
#include <QJSEngine>
#include <QJsonArray>
#include <QJsonDocument>
#include <QLocale>
#include <QMimeData>
#include <QQuickImageResponse>
#include <QQuickTextureFactory>
#include <QRandomGenerator>
#include <QTemporaryDir>
#include <QtTest/QTest>

#include <kodosi_runtime.h>

#include <memory>
#include <utility>

namespace {
class Commands final : public kodosi::CommandDispatcher, public kodosi::VideoWatcher {
public:
    QList<QJsonObject> values;
    bool reject = false;
    Result send(QByteArrayView bytes) override
    {
        if (reject)
            return std::unexpected(kodosi::RuntimeFailure {});
        values.append(QJsonDocument::fromJson(bytes.toByteArray()).object());
        return {};
    }
    void watch(const QString&, std::shared_ptr<kodosi::VideoSink>) override { }
    void unwatch(const QString&) override { }
    [[nodiscard]] QList<QJsonObject> of(const QString& type) const
    {
        QList<QJsonObject> found;
        for (const auto& value : values) {
            if (value.value(QStringLiteral("type")).toString() == type)
                found.append(value);
        }
        return found;
    }
};

QJsonObject item(const QString& id, QJsonObject body, qint64 at = 1795226745000)
{
    return { { QStringLiteral("id"), id }, { QStringLiteral("at"), at }, { QStringLiteral("body"), body } };
}

QJsonObject person(const QString& id, const QString& text)
{
    return item(id, { { QStringLiteral("kind"), QStringLiteral("person") }, { QStringLiteral("text"), text } });
}

QJsonObject words(const QString& id, const QString& text, bool live = false)
{
    return item(id, { { QStringLiteral("kind"), QStringLiteral("text") }, { QStringLiteral("text"), text }, { QStringLiteral("live"), live } });
}

QByteArray snapshot(int revision, const QString& state, QJsonArray items, QJsonArray asks = {})
{
    return QJsonDocument(QJsonObject { { QStringLiteral("snapshot"),
                                QJsonObject { { QStringLiteral("destination"), test::id(7) }, { QStringLiteral("revision"), revision }, { QStringLiteral("state"), state },
                                    { QStringLiteral("facts"), QJsonObject {} }, { QStringLiteral("items"), items },
                                    { QStringLiteral("asks"), asks } } } })
        .toJson(QJsonDocument::Compact);
}

QByteArray update(int revision, QJsonArray changes)
{
    return QJsonDocument(QJsonObject { { QStringLiteral("update"),
                                QJsonObject { { QStringLiteral("revision"), revision }, { QStringLiteral("changes"), changes } } } })
        .toJson(QJsonDocument::Compact);
}

QVariantMap line(const QVariantList& lines, const QString& kind)
{
    for (const auto& line : lines) {
        if (line.toMap().value(QStringLiteral("kind")).toString() == kind)
            return line.toMap();
    }
    return {};
}

QImage shot()
{
    QImage picture(300, 200, QImage::Format_RGB32);
    picture.fill(Qt::darkCyan);
    return picture;
}

QUrl shotFile(const QTemporaryDir& folder, const QString& name, const char* format)
{
    const auto path = folder.filePath(name);
    shot().save(path, format);
    return QUrl::fromLocalFile(path);
}

struct OpenChat {
    Commands commands;
    kodosi::SessionCatalogModel sessions;
    kodosi::CanvasDocuments documents { commands, commands, sessions };
    kodosi::SessionChats chats { documents, sessions };
    kodosi::SessionChat* chat = chats.chat(test::id(1));
    QString pipe;
    int sequence = 0;

    OpenChat()
    {
        chat->watch();
        pipe = commands.of(QStringLiteral("document.open")).first().value(QStringLiteral("pipe")).toString();
        documents.apply({ { QStringLiteral("type"), QStringLiteral("document.opened") }, { QStringLiteral("pipe"), pipe } });
    }
    void frame(const QJsonObject& value)
    {
        documents.apply({ { QStringLiteral("type"), QStringLiteral("document.frame") }, { QStringLiteral("pipe"), pipe },
            { QStringLiteral("sequence"), sequence++ }, { QStringLiteral("more"), false },
            { QStringLiteral("data"), QString::fromLatin1(QJsonDocument(value).toJson(QJsonDocument::Compact).toBase64()) } });
    }
    void plan(const QString& words)
    {
        const QJsonObject body { { QStringLiteral("kind"), QStringLiteral("plan") }, { QStringLiteral("text"), words },
            { QStringLiteral("choices"), QJsonArray { QStringLiteral("go") } } };
        const QJsonObject ask { { QStringLiteral("id"), QStringLiteral("a") }, { QStringLiteral("body"), body } };
        frame(QJsonDocument::fromJson(snapshot(1, QStringLiteral("asking"), {}, { ask })).object());
    }
    [[nodiscard]] QJsonObject sent() const
    {
        return QJsonDocument::fromJson(QByteArray::fromBase64(
            commands.of(QStringLiteral("document.send")).last().value(QStringLiteral("data")).toString().toLatin1())).object();
    }
};
}

class TerminalChatTest final : public QObject {
    Q_OBJECT

private slots:
    void aPersonsHandleAndDisplayNameKeepOneTargetInProjectChat()
    {
        QJSEngine engine;
        kodosi::ChatProse prose(&engine);
        engine.globalObject().setProperty(QStringLiteral("prose"), engine.newQObject(&prose));
        const auto named = engine.evaluate(QStringLiteral("prose.said('@lee', [['Lee','lee']])[0].mention"));
        const auto tied = engine.evaluate(QStringLiteral("prose.said('@lee', [['Lee'],['lee']])[0].mention"));
        QVERIFY(named.isNumber());
        QCOMPARE(named.toInt(), 0);
        QCOMPARE(tied.toInt(), -1);
    }

    void aPersonsWordsBecomeRichTextButNeverMarkup()
    {
        kodosi::ChatProse prose;
        const auto shown = [&prose](const char* words) {
            QString html;
            for (const auto& part : prose.said(QString::fromUtf8(words), {}))
                html += part.toMap().value(QStringLiteral("html")).toString();
            return html;
        };
        QCOMPARE(shown("<b>hi</b> & \"you\""), QStringLiteral("&lt;b&gt;hi&lt;/b&gt; &amp; &quot;you&quot;"));
        QCOMPARE(shown("**bold** and *soft* and `a<b>` ~~old~~"),
            QStringLiteral("<b>bold</b> and <i>soft</i> and <code>a&lt;b&gt;</code> <s>old</s>"));
        QCOMPARE(shown("[docs](https://kodosi.com/a?b=1&c=2) and ~/notes.md"),
            QStringLiteral("<a href=\"https://kodosi.com/a?b=1&amp;c=2\">docs</a> and ~/notes.md"));
    }

    void anAgentsWordsBecomeEscapedRichTextWhoseLinksLeadToTheAddressesAndFilesTheyName()
    {
        kodosi::ProseReading reading;
        reading.read(QStringLiteral("**<b>** & [docs](https://kodosi.com/a?b=1&c=2)\n`src/main.rs` and ~/notes/plan.md"),
            QStringLiteral("/home/ana/kodosi"));
        const auto blocks = reading.blocks();
        QCOMPARE(blocks.size(), 1);
        QCOMPARE(blocks.first().toMap().value(QStringLiteral("html")).toString(),
            QStringLiteral("<span style=\"white-space:pre-wrap\"><b>&lt;b&gt;</b> &amp; <a href=\"https://kodosi.com/a?b=1&amp;c=2\">docs</a>\n"
                           "<a href=\"file:///home/ana/kodosi/src/main.rs\"><code>src/main.rs</code></a> and "
                           "<a href=\"~/notes/plan.md\">~/notes/plan.md</a></span>"));
    }

    void aRevertSeparatesTheConversationWithoutAnAgentHeading()
    {
        OpenChat open;
        const auto note = item(QStringLiteral("r"), { { QStringLiteral("kind"), QStringLiteral("note") },
            { QStringLiteral("note"), QJsonObject { { QStringLiteral("kind"), QStringLiteral("reverted") } } } });
        const auto frame = snapshot(1, QStringLiteral("working"), { words(QStringLiteral("one"), QStringLiteral("Earlier.")), note });
        open.frame(QJsonDocument::fromJson(frame).object());
        const auto lines = open.chat->lines();
        const auto marker = line(lines, QStringLiteral("note"));
        QCOMPARE(marker.value(QStringLiteral("note")).toString(), QStringLiteral("reverted"));
        QVERIFY(!marker.value(QStringLiteral("agents")).toBool());
        QVERIFY(line(lines, QStringLiteral("answer")).value(QStringLiteral("agents")).toBool());
        QVERIFY(line(lines, QStringLiteral("now")).value(QStringLiteral("lead")).toBool());
    }

    void theChatOpensItsPipeWhileAViewWatchesAndCountsChangesFromTheSnapshot()
    {
        Commands commands;
        kodosi::SessionCatalogModel sessions;
        kodosi::CanvasDocuments documents(commands, commands, sessions);
        kodosi::SessionChats chats(documents, sessions);
        auto* chat = chats.chat(test::id(1));
        QCOMPARE(chats.chat(test::id(1)), chat);
        chat->watch();
        chat->watch();
        QCOMPARE(commands.of(QStringLiteral("document.open")).size(), 1);
        const auto pipe = commands.of(QStringLiteral("document.open")).first().value(QStringLiteral("pipe")).toString();
        const auto frame = [&](const QByteArray& bytes) {
            static int sequence = 0;
            documents.apply({ { QStringLiteral("type"), QStringLiteral("document.frame") }, { QStringLiteral("pipe"), pipe },
                { QStringLiteral("sequence"), sequence++ }, { QStringLiteral("more"), false },
                { QStringLiteral("data"), QString::fromLatin1(bytes.toBase64()) } });
        };
        documents.apply({ { QStringLiteral("type"), QStringLiteral("document.opened") }, { QStringLiteral("pipe"), pipe } });
        frame(update(1, { QJsonObject { { QStringLiteral("change"), QStringLiteral("reset") } } }));
        QVERIFY(!chat->loaded());

        frame(snapshot(4, QStringLiteral("working"), { person(QStringLiteral("p1"), QStringLiteral("Hi")), words(QStringLiteral("t1"), QStringLiteral("Hel"), true) }));
        QVERIFY(chat->loaded());
        QVERIFY(chat->canWrite());
        frame(update(5, { QJsonObject { { QStringLiteral("change"), QStringLiteral("text") }, { QStringLiteral("id"), QStringLiteral("t1") }, { QStringLiteral("text"), QStringLiteral("lo") } } }));
        QCOMPARE(line(chat->lines(), QStringLiteral("answer")).value(QStringLiteral("text")).toString(), QStringLiteral("Hello"));
        QVERIFY(line(chat->lines(), QStringLiteral("answer")).value(QStringLiteral("live")).toBool());

        const auto opened = commands.of(QStringLiteral("document.open")).size();
        frame(update(7, { QJsonObject { { QStringLiteral("change"), QStringLiteral("reset") } } }));
        QCOMPARE(commands.of(QStringLiteral("document.close")).size(), 1);
        QCOMPARE(commands.of(QStringLiteral("document.open")).size(), opened + 1);
        QVERIFY(!chat->canWrite());
        QCOMPARE(line(chat->lines(), QStringLiteral("answer")).value(QStringLiteral("text")).toString(), QStringLiteral("Hello"));

        chat->unwatch();
        QCOMPARE(commands.of(QStringLiteral("document.close")).size(), 1);
        chat->unwatch();
        QCOMPARE(commands.of(QStringLiteral("document.close")).size(), 2);
    }

    void aWaitAndARetryUseOnlyTheCurrentActivityLine()
    {
        OpenChat open;
        const auto frame = [&open](const QByteArray& json) { open.frame(QJsonDocument::fromJson(json).object()); };
        frame(snapshot(1, QStringLiteral("working"), {}));
        const auto status = [&open] { return line(open.chat->lines(), QStringLiteral("now")).value(QStringLiteral("words")).toString(); };
        frame(R"({"update":{"revision":2,"changes":[{"change":"state","state":"working","now":{"kind":"waiting"}}]}})");
        QCOMPARE(status(), QStringLiteral("waiting"));
        frame(R"({"update":{"revision":3,"changes":[{"change":"state","state":"working","now":{"kind":"retrying"}}]}})");
        QCOMPARE(status(), QStringLiteral("retrying"));
        frame(R"({"update":{"revision":4,"changes":[{"change":"state","state":"idle"}]}})");
        QVERIFY(open.chat->lines().isEmpty());
    }

    void helpersCanOutliveTheTurnAndLeaveWhenTheConversationChanges()
    {
        OpenChat open;
        const auto frame = [&open](const QByteArray& json) { open.frame(QJsonDocument::fromJson(json).object()); };
        frame(R"({"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"idle","facts":{},"items":[],
            "helpers":[{"id":"child:a","name":"check","task":"small","steps":0,"said":""}]}})");
        QCOMPARE(open.chat->helpers().size(), 1);
        QCOMPARE(open.chat->helpers().first().toMap().value(QStringLiteral("name")).toString(), QStringLiteral("check"));
        frame(R"({"update":{"revision":2,"changes":[{"change":"helpers","helpers":[
            {"id":"child:b","name":"review","task":"large","steps":1,"said":"Ready"}
        ]}]}})");
        QCOMPARE(open.chat->helpers().size(), 1);
        QCOMPARE(open.chat->helpers().first().toMap().value(QStringLiteral("saidWords")).toString(), QStringLiteral("Ready"));
        frame(R"({"update":{"revision":3,"changes":[{"change":"reset","destination":"01927cb7-97ae-727d-a720-751ee686bbc4"}]}})");
        QVERIFY(open.chat->helpers().isEmpty());
    }

    void hidingOneOrAllViewsKeepsTheOrderedReplyAndTheUnsentDraft()
    {
        OpenChat open;
        auto* chat = open.chat;
        const auto frame = [&open](const QByteArray& json) { open.frame(QJsonDocument::fromJson(json).object()); };
        chat->setDraft(QStringLiteral("Unsent"));
        frame(snapshot(1, QStringLiteral("working"), { words(QStringLiteral("a"), QStringLiteral("One"), true) }));
        chat->watch(false);
        frame(R"({"update":{"revision":2,"changes":[{"change":"text","id":"a","text":" two"}]}})");
        const auto reply = [chat] { return line(chat->lines(), QStringLiteral("answer")).value(QStringLiteral("text")).toString(); };
        QCOMPARE(reply(), QStringLiteral("One two"));
        chat->unwatch();
        chat->releaseIdleHistory();
        frame(R"({"update":{"revision":3,"changes":[{"change":"text","id":"a","text":" three"}]}})");
        chat->watch();
        chat->unwatch(false);
        QCOMPARE(reply(), QStringLiteral("One two three"));
        QCOMPARE(open.commands.of(QStringLiteral("document.open")).size(), 1);
        QVERIFY(chat->submit());
        chat->unwatch();
        QVERIFY(open.commands.of(QStringLiteral("document.close")).isEmpty());
        const auto send = open.commands.of(QStringLiteral("chat.send")).last();
        QCOMPARE(send.value(QStringLiteral("destination")).toString(), test::id(7));
        open.chats.apply({ { QStringLiteral("type"), QStringLiteral("chat.error") },
            { QStringLiteral("requestId"), send.value(QStringLiteral("requestId")) } });
        QCOMPARE(open.commands.of(QStringLiteral("document.close")).size(), 1);
        chat->releaseIdleHistory();
        QVERIFY(!chat->loaded());
        QCOMPARE(chat->draft(), QStringLiteral("Unsent"));
    }

    void switchingConversationsDropsTheOldReadingPositionButKeepsTheDraft()
    {
        OpenChat open;
        auto* chat = open.chat;
        const auto start = QJsonDocument::fromJson(snapshot(1, QStringLiteral("working"),
            { words(QStringLiteral("a"), QStringLiteral("One"), true) })).object();
        open.frame(start);
        chat->setDraft(QStringLiteral("Unsent"));
        const QVariantMap position { { QStringLiteral("id"), QStringLiteral("a") }, { QStringLiteral("offset"), 20 } };
        chat->setProperty("reading", position);
        open.frame(start);
        QCOMPARE(chat->property("reading").toMap(), position);
        chat->ensureOpen(QStringLiteral("work.a"));
        open.frame(QJsonDocument::fromJson(R"({"update":{"revision":2,"changes":[{"change":"reset","destination":"other"}]}})").object());
        QVERIFY(chat->property("reading").toMap().isEmpty());
        QVERIFY(chat->opened().isEmpty());
        QCOMPARE(chat->draft(), QStringLiteral("Unsent"));
    }

    void typedAnswersAndButtonsUseTheSameQuestionBeforeConfirmation()
    {
        OpenChat open;
        open.frame(QJsonDocument::fromJson(R"({"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,
            "state":"asking","facts":{},"items":[],"asks":[
                {"id":"first","body":{"kind":"plan","text":"Read","choices":["go"]}},
                {"id":"second","body":{"kind":"plan","text":"Write","choices":["go"]}}
            ]}})").object());
        const auto version = open.chat->ask().value(QStringLiteral("version")).toUInt();
        const QVariantMap decline { { QStringLiteral("kind"), QStringLiteral("deny") } };
        open.chat->answer(version, decline);
        QCOMPARE(open.sent().value(QStringLiteral("ask")).toString(), QStringLiteral("first"));
        QCOMPARE(open.chat->ask().value(QStringLiteral("id")).toString(), QStringLiteral("second"));
        open.chat->answer(version, decline);
        QCOMPARE(open.commands.of(QStringLiteral("document.send")).size(), 1);
        open.chat->setDraft(QStringLiteral("Only read"));
        QVERIFY(open.chat->submit());
        QCOMPARE(open.sent().value(QStringLiteral("ask")).toString(), QStringLiteral("second"));
        QVERIFY(!open.chat->asking());
        QCOMPARE(open.chat->ask().value(QStringLiteral("id")).toString(), QStringLiteral("second"));
    }

    void unfinishedAnswersStayWithTheirOriginalForm()
    {
        OpenChat open;
        const auto show = [&open](const char* destination = "one", const char* title = "Where?") {
            open.frame(QJsonDocument::fromJson(QByteArray(R"({"snapshot":{"destination":"DEST","revision":1,
                "state":"asking","facts":{},"items":[],"asks":[
                    {"id":"form","body":{"kind":"question","questions":[
                        {"question":"TITLE","options":[]},{"question":"Route","options":[{"label":"Rail"}]}
                    ]}}
                ]}})").replace("DEST", destination).replace("TITLE", title)).object());
            return open.chat->ask().value(QStringLiteral("version")).toUInt();
        };
        const auto first = show();
        open.chat->pick(first, 0, { QStringLiteral("Zürich 🚃") });
        open.chat->pick(first, 1, { QStringLiteral("Rail") });
        show();
        QCOMPARE(open.chat->picks().value(QStringLiteral("0")).toStringList(), QStringList { QStringLiteral("Zürich 🚃") });
        QCOMPARE(open.chat->picks().value(QStringLiteral("1")).toStringList(), QStringList { QStringLiteral("Rail") });
        const auto next = show("one", "When?");
        open.chat->pick(first, 0, { QStringLiteral("stale") });
        QVERIFY(open.chat->picks().isEmpty());
        open.chat->pick(next, 0, { QStringLiteral("Tomorrow") });
        show("two", "When?");
        QVERIFY(open.chat->picks().isEmpty());
    }

    void reconnectRestoresOnlyUnconfirmedRepliesInQuestionOrder()
    {
        OpenChat open;
        const auto show = [&open](const char* destination = "one", const char* first = "Read") {
            open.frame(QJsonDocument::fromJson(QByteArray(R"({"snapshot":{"destination":"DEST","revision":1,
                "state":"asking","facts":{},"items":[],"asks":[
                    {"id":"first","body":{"kind":"plan","text":"PLAN","choices":["go"]}},
                    {"id":"second","body":{"kind":"plan","text":"Write","choices":["go"]}}
                ]}})").replace("DEST", destination).replace("PLAN", first)).object());
        };
        const auto reply = [&open](const QString& text) {
            open.chat->setDraft(text);
            QVERIFY(open.chat->submit());
        };
        show();
        reply(QStringLiteral("Wait"));
        reply(QStringLiteral("Do not write"));
        show();
        QCOMPARE(open.chat->draft(), QStringLiteral("Wait"));
        QCOMPARE(open.commands.of(QStringLiteral("document.send")).size(), 2);
        QVERIFY(open.chat->submit());
        QCOMPARE(open.chat->draft(), QStringLiteral("Do not write"));
        QVERIFY(open.chat->submit());
        open.chat->setDraft(QStringLiteral("My newer draft"));
        show();
        QCOMPARE(open.chat->draft(), QStringLiteral("My newer draft"));
        reply(QStringLiteral("For the old plan"));
        show("one", "Publish");
        QVERIFY(open.chat->draft().isEmpty());
        reply(QStringLiteral("For this conversation"));
        show("two", "Publish");
        QVERIFY(open.chat->draft().isEmpty());
        QCOMPARE(open.commands.of(QStringLiteral("document.send")).size(), 6);

        for (const bool edited : { false, true }) {
            show();
            reply(QStringLiteral("For review"));
            show();
            QVERIFY(open.chat->unconfirmed());
            QCOMPARE(open.chat->draft(), QStringLiteral("For review"));
            if (edited)
                open.chat->setDraft(QStringLiteral("My changes"));
            open.frame(QJsonDocument::fromJson(R"({"update":{"revision":2,"changes":[{"change":"asks","asks":[]}]}})").object());
            QVERIFY(!open.chat->unconfirmed());
            QCOMPARE(open.chat->draft(), edited ? QStringLiteral("My changes") : QString {});
        }
        QCOMPARE(open.commands.of(QStringLiteral("document.send")).size(), 8);

        show();
        reply(QStringLiteral("Check"));
        reply(QStringLiteral("Keep"));
        const QJsonObject rejected { { QStringLiteral("answerRejected"), QStringLiteral("first") } };
        open.frame(rejected);
        QVERIFY(open.chat->unconfirmed());
        QCOMPARE(open.chat->draft(), QStringLiteral("Check"));
        QCOMPARE(open.chat->ask().value(QStringLiteral("id")).toString(), QStringLiteral("first"));
        QVERIFY(open.chat->answers().contains(QStringLiteral("second")));
        open.chat->setDraft(QStringLiteral("Edit"));
        open.frame(rejected);
        QCOMPARE(open.chat->draft(), QStringLiteral("Edit"));
        QCOMPARE(open.commands.of(QStringLiteral("document.send")).size(), 10);
    }

    void droppingIdleHistoryKeepsTheQuestionNeededToCheckAReply()
    {
        OpenChat open;
        const auto plan = QStringLiteral("Publish");
        open.plan(plan);
        open.chat->setDraft(QStringLiteral("Wait"));
        QVERIFY(open.chat->submit());
        open.chat->unwatch();
        open.chat->releaseIdleHistory();
        QVERIFY(!open.chat->loaded());
        open.chat->watch();
        open.pipe = open.commands.of(QStringLiteral("document.open")).last().value(QStringLiteral("pipe")).toString();
        open.documents.apply({ { QStringLiteral("type"), QStringLiteral("document.opened") }, { QStringLiteral("pipe"), open.pipe } });
        open.sequence = 0;
        open.plan(plan);
        QCOMPARE(open.chat->draft(), QStringLiteral("Wait"));
        QVERIFY(open.chat->unconfirmed());
        QCOMPARE(open.commands.of(QStringLiteral("document.send")).size(), 1);
    }

    void aTerminalOnlyQuestionCannotConsumeTheDraft()
    {
        OpenChat open;
        open.frame(QJsonDocument::fromJson(R"({"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,
            "state":"asking","facts":{},"items":[],"asks":[{"id":"native","body":{"kind":"terminal"}}]}})").object());
        QCOMPARE(open.chat->ask().value(QStringLiteral("kind")).toString(), QStringLiteral("terminal"));
        open.chat->setDraft(QStringLiteral("Private"));
        QVERIFY(!open.chat->submit());
        QVERIFY(open.commands.of(QStringLiteral("document.send")).isEmpty());
        open.frame(QJsonDocument::fromJson(R"({"update":{"revision":2,"changes":[{"change":"asks","asks":[]}]}})").object());
        QVERIFY(!open.chat->asking());
        QCOMPARE(open.chat->draft(), QStringLiteral("Private"));
    }

    void aSessionApprovalNamesItsScope()
    {
        OpenChat open;
        open.frame(QJsonDocument::fromJson(R"({"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,
            "state":"asking","facts":{},"items":[],"asks":[{"id":"a","body":{"kind":"permission",
            "tool":{"kind":"command","name":"shell","state":"asking"},"always":{"kind":"rule","text":"python3","session":true}}}]}})").object());
        const auto ask = open.chat->ask();
        QCOMPARE(ask.value(QStringLiteral("always")).toString(), QStringLiteral("python3"));
        QVERIFY(ask.value(QStringLiteral("sessionOnly")).toBool());
    }

    void anApprovalCannotAnswerAReplacementWithTheSameId()
    {
        OpenChat open;
        const QVariantMap approve { { QStringLiteral("kind"), QStringLiteral("plan") }, { QStringLiteral("choice"), QStringLiteral("go") } };
        open.plan(QStringLiteral("Read the report"));
        const auto first = open.chat->ask().value(QStringLiteral("version")).toUInt();
        open.chat->pipeOpened();
        open.chat->answer(first, approve);
        open.plan(QStringLiteral("Publish the report"));
        open.chat->answer(first, approve);
        QVERIFY(open.commands.of(QStringLiteral("document.send")).isEmpty());
        open.chat->answer(open.chat->ask().value(QStringLiteral("version")).toUInt(), approve);
        QCOMPARE(open.sent().value(QStringLiteral("ask")).toString(), QStringLiteral("a"));
    }

    void controlsUseTheVisibleConversationAndARefusedSettingKeepsItsValue()
    {
        OpenChat open;
        const auto destination = QStringLiteral("01927cb7-97ae-727d-a720-751ee686bbc3");
        open.frame(QJsonDocument::fromJson(R"({"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3",
            "revision":7,"state":"working","facts":{},"items":[{"id":"a","at":1,"body":{"kind":"text","live":true,"text":"Hi"}}],
            "peers":[{"terminal":"other","name":"Review","agent":"codex"}],
            "settings":[{"key":"mode","kind":"choice","label":"Mode","value":"ask","options":["ask","auto"]}]}})").object());
        open.frame(QJsonDocument::fromJson(R"({"update":{"revision":8,"changes":[{"change":"text","id":"a","text":"!"}]}})").object());
        open.chat->stop();
        QCOMPARE(open.sent().value(QStringLiteral("destination")).toString(), destination);
        QCOMPARE(open.sent().value(QStringLiteral("revision")).toInt(), 8);
        QVERIFY(!open.chat->handOff(QStringLiteral("removed")));
        QVERIFY(open.chat->handOff(QStringLiteral("other")));
        QCOMPARE(open.sent().value(QStringLiteral("destination")).toString(), destination);
        open.chat->askSettings();
        QCOMPARE(open.sent().value(QStringLiteral("destination")).toString(), destination);
        open.commands.reject = true;
        open.chat->set(QStringLiteral("mode"), QStringLiteral("auto"));
        QVERIFY(!open.chat->canWrite());
        QCOMPARE(open.chat->settings().first().toMap().value(QStringLiteral("value")).toString(), QStringLiteral("ask"));
        QVERIFY(!open.chat->handOff(QStringLiteral("other")));
    }

    void aRefusedAnswerKeepsTheWordsAndQuestion()
    {
        OpenChat open;
        open.plan(QStringLiteral("Publish the report"));
        open.chat->setDraft(QStringLiteral("Wait for review"));
        open.commands.reject = true;
        QVERIFY(!open.chat->submit());
        QVERIFY(open.chat->asking());
        QCOMPARE(open.chat->draft(), QStringLiteral("Wait for review"));
        QVERIFY(!open.chat->canWrite());
    }

    void publicRepliesRemainVisibleBetweenCommands()
    {
        OpenChat open;
        const auto frame = [&open](const QByteArray& json) { open.frame(QJsonDocument::fromJson(json).object()); };
        frame(R"({"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"working","facts":{},"items":[
            {"id":"middle","at":4,"body":{"kind":"text","text":"The first sample","live":true}}
        ]}})");
        frame(R"({"update":{"revision":2,"changes":[
            {"change":"prepend","items":[
                {"id":"intro","at":1,"body":{"kind":"text","text":"I can help with that.","live":false}},
                {"id":"first","at":2,"body":{"kind":"tool","tool":{"name":"shell","kind":"command","state":"done"}}},
                {"id":"second","at":3,"body":{"kind":"tool","tool":{"name":"shell","kind":"command","state":"done"}}}
            ]},
            {"change":"text","id":"middle","text":" is ready."},
            {"change":"item","item":
            {"id":"third","at":5,"body":{"kind":"tool","tool":{"name":"shell","kind":"command","state":"done"}}}}
        ]}})");
        const auto check = [&open] {
            const auto lines = open.chat->lines();
            QVERIFY(lines.size() >= 4);
            QCOMPARE(lines.at(0).toMap().value(QStringLiteral("text")).toString(), QStringLiteral("I can help with that."));
            QCOMPARE(lines.at(1).toMap().value(QStringLiteral("kind")).toString(), QStringLiteral("work"));
            QCOMPARE(lines.at(2).toMap().value(QStringLiteral("text")).toString(), QStringLiteral("The first sample is ready."));
            QCOMPARE(lines.at(3).toMap().value(QStringLiteral("kind")).toString(), QStringLiteral("work"));
            QCOMPARE(lines.at(1).toMap().value(QStringLiteral("stepsCount")).toInt(), 2);
            QCOMPARE(lines.at(3).toMap().value(QStringLiteral("stepsCount")).toInt(), 1);
            QVERIFY(!lines.at(0).toMap().value(QStringLiteral("ends")).toBool());
            QVERIFY(!lines.at(2).toMap().value(QStringLiteral("ends")).toBool());
        };
        check();
        frame(R"({"update":{"revision":3,"changes":[
            {"change":"item","item":{"id":"final","at":6,"body":{"kind":"text","text":"Both checks are complete.","live":false}}},
            {"change":"item","item":{"id":"end","at":7,"body":{"kind":"turn","end":"done","ms":42000}}},
            {"change":"state","state":"idle"}
        ]}})");
        check();
        const auto lines = open.chat->lines();
        QCOMPARE(lines.size(), 5);
        QCOMPARE(lines.at(4).toMap().value(QStringLiteral("text")).toString(), QStringLiteral("Both checks are complete."));
        QVERIFY(lines.at(4).toMap().value(QStringLiteral("ends")).toBool());
        QVERIFY(!lines.at(4).toMap().value(QStringLiteral("worked")).toString().isEmpty());
    }

    void reasoningDeltasAndResultsKeepTheirPlaceAcrossAReplacement()
    {
        OpenChat open;
        const auto frame = [&open](const QByteArray& json) { open.frame(QJsonDocument::fromJson(json).object()); };
        frame(R"({"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"working","facts":{},"items":[
            {"id":"r","at":1,"body":{"kind":"reasoning","text":"One","live":true}},
            {"id":"f","at":2,"body":{"kind":"canvasFile","key":"/shown/report.md","name":"report.md"}},
            {"id":"a","at":3,"body":{"kind":"text","text":"An","live":true}},
            {"id":"s","at":4,"body":{"kind":"sources","sources":[{"label":"Docs","url":"https:\/\/example.org/"}]}}
        ]}})");
        frame(R"({"update":{"revision":2,"changes":[
            {"change":"text","id":"r","text":" thought"},
            {"change":"text","id":"a","text":" answer"}
        ]}})");
        auto lines = open.chat->lines();
        QVERIFY(lines.size() >= 4);
        QCOMPARE(lines.at(0).toMap().value(QStringLiteral("text")).toString(), QStringLiteral("One thought"));
        QCOMPARE(lines.at(1).toMap().value(QStringLiteral("key")).toString(), QStringLiteral("/shown/report.md"));
        QCOMPARE(lines.at(2).toMap().value(QStringLiteral("text")).toString(), QStringLiteral("An answer"));
        QCOMPARE(lines.at(3).toMap().value(QStringLiteral("sources")).toList().size(), 1);
        frame(R"({"update":{"revision":3,"changes":[
            {"change":"item","item":{"id":"r","at":1,"body":{"kind":"reasoning","text":"One thought"}}},
            {"change":"state","state":"idle"}
        ]}})");
        lines = open.chat->lines();
        QCOMPARE(lines.size(), 5);
        QCOMPARE(lines.at(0).toMap().value(QStringLiteral("kind")).toString(), QStringLiteral("work"));
        QCOMPARE(lines.at(0).toMap().value(QStringLiteral("reasoning")).toStringList(), QStringList { QStringLiteral("One thought") });
        QCOMPARE(lines.at(1).toMap().value(QStringLiteral("kind")).toString(), QStringLiteral("answer"));
        QCOMPARE(lines.at(2).toMap().value(QStringLiteral("kind")).toString(), QStringLiteral("canvasFile"));
        QCOMPARE(lines.at(3).toMap().value(QStringLiteral("kind")).toString(), QStringLiteral("sources"));
        QCOMPARE(lines.at(4).toMap().value(QStringLiteral("kind")).toString(), QStringLiteral("end"));
        QCOMPARE(lines.at(4).toMap().value(QStringLiteral("text")).toString(), QStringLiteral("An answer"));
    }

    void commandPreviewAndPlanGrowIndependentlyWithoutSplittingEmoji()
    {
        OpenChat open;
        const auto frame = [&open](const QByteArray& json) { open.frame(QJsonDocument::fromJson(json).object()); };
        frame(R"({"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"working","facts":{},"items":[
            {"id":"c","at":1,"body":{"kind":"tool","tool":{"name":"shell","kind":"command","state":"running",
             "detail":{"kind":"command","command":"list","output":"🙂a middle","background":true}}}},
            {"id":"p","at":2,"body":{"kind":"tool","tool":{"name":"plan","kind":"plan","state":"running","detail":{"kind":"plan","text":"α"}}}}
        ]}})");
        frame(R"({"update":{"revision":2,"changes":[
            {"change":"toolText","id":"c","text":"🧑β","clip":{"head":3,"tail":3,"separator":"\n…\n"}},
            {"change":"toolText","id":"p","text":"β"}
        ]}})");
        const auto rows = open.chat->lines();
        const auto steps = line(rows, QStringLiteral("work")).value(QStringLiteral("railEntries")).toList();
        QCOMPARE(steps.size(), 1);
        const auto detail = steps.first().toMap().value(QStringLiteral("detail")).toMap();
        QCOMPARE(detail.value(QStringLiteral("output")).toString(), QStringLiteral("🙂a\n…\n🧑β"));
        QCOMPARE(detail.value(QStringLiteral("command")).toString(), QStringLiteral("list"));
        QVERIFY(detail.value(QStringLiteral("background")).toBool());
        QCOMPARE(line(rows, QStringLiteral("plan")).value(QStringLiteral("text")).toString(), QStringLiteral("αβ"));
    }

    void hiddenStreamsReopenLikeAFreshSnapshotAndKeepTheChosenStepOpen()
    {
        OpenChat open;
        const auto show = [&open](const QByteArray& json) { open.frame(QJsonDocument::fromJson(json).object()); };
        const auto tools = [](const QString& first, const QString& second, const QString& plan) {
            const auto command = [](const QString& id, const QString& output) {
                const QJsonObject detail { { QStringLiteral("kind"), QStringLiteral("command") },
                    { QStringLiteral("command"), id }, { QStringLiteral("output"), output } };
                const QJsonObject tool { { QStringLiteral("name"), id }, { QStringLiteral("kind"), QStringLiteral("command") },
                    { QStringLiteral("state"), QStringLiteral("running") }, { QStringLiteral("detail"), detail } };
                return item(id, { { QStringLiteral("kind"), QStringLiteral("tool") }, { QStringLiteral("tool"), tool } });
            };
            const QJsonObject detail { { QStringLiteral("kind"), QStringLiteral("plan") }, { QStringLiteral("text"), plan } };
            const QJsonObject tool { { QStringLiteral("name"), QStringLiteral("plan") }, { QStringLiteral("kind"), QStringLiteral("plan") },
                { QStringLiteral("state"), QStringLiteral("running") }, { QStringLiteral("detail"), detail } };
            return QJsonArray { command(QStringLiteral("a"), first), command(QStringLiteral("b"), second),
                item(QStringLiteral("p"), { { QStringLiteral("kind"), QStringLiteral("tool") }, { QStringLiteral("tool"), tool } }) };
        };
        const auto working = QStringLiteral("working");
        show(snapshot(1, working, tools({}, QStringLiteral("two"), {})));
        show(R"({"update":{"revision":2,"changes":[{"change":"toolText","id":"p","text":"Start"}]}})");
        auto* prose = open.chat->prose(QStringLiteral("p"));
        QVERIFY(prose);
        open.chat->ensureOpen(QStringLiteral("b"));
        open.chat->watch(false);
        open.chat->unwatch();
        const auto before = open.chat->lines();
        show(R"({"update":{"revision":3,"changes":[{"change":"toolText","id":"b","text":"!"},
            {"change":"toolText","id":"p","text":" here"},{"change":"toolText","id":"a","text":"one"}]}})");
        show(R"({"update":{"revision":4,"changes":[{"change":"toolText","id":"b","text":"!"}]}})");
        QCOMPARE(open.chat->lines(), before);
        open.chat->watch();
        open.chat->unwatch(false);
        QCOMPARE(open.chat->prose(QStringLiteral("p")), prose);
        QVERIFY(open.chat->opened().contains(QStringLiteral("b")));
        const auto streamed = open.chat->lines();
        QVERIFY(streamed != before);
        show(snapshot(4, working, tools(QStringLiteral("one"), QStringLiteral("two!!"), QStringLiteral("Start here"))));
        QCOMPARE(open.chat->lines(), streamed);
    }

    void childStateUpdatesDoNotChangeTheOutcomeOfTheCallThatStartedIt()
    {
        OpenChat open;
        const auto call = [](const QString& id, const QString& state) {
            const QJsonObject child { { QStringLiteral("id"), id }, { QStringLiteral("name"), id }, { QStringLiteral("model"), QString {} },
                { QStringLiteral("state"), state }, { QStringLiteral("text"), QString {} } };
            const QJsonObject detail { { QStringLiteral("kind"), QStringLiteral("agent") }, { QStringLiteral("steps"), 0 },
                { QStringLiteral("children"), QJsonArray { child } } };
            const QJsonObject tool { { QStringLiteral("name"), QStringLiteral("spawnAgent") }, { QStringLiteral("kind"), QStringLiteral("agent") },
                { QStringLiteral("state"), QStringLiteral("done") }, { QStringLiteral("detail"), detail } };
            return item(id, { { QStringLiteral("kind"), QStringLiteral("tool") }, { QStringLiteral("tool"), tool } });
        };
        const auto frame = [&open](const QByteArray& json) { open.frame(QJsonDocument::fromJson(json).object()); };
        const auto work = [&open] { return line(open.chat->lines(), QStringLiteral("work")); };
        const auto replace = [&](int revision, const QString& id, const QString& child) {
            frame(update(revision, { QJsonObject { { QStringLiteral("change"), QStringLiteral("item") }, { QStringLiteral("item"), call(id, child) } } }));
        };
        const auto first = QStringLiteral("first");
        const auto second = QStringLiteral("second");
        frame(snapshot(1, QStringLiteral("idle"), { call(first, QStringLiteral("done")), call(second, QStringLiteral("running")) }));
        QVERIFY(!work().contains(QStringLiteral("indicator")));
        replace(2, second, QStringLiteral("failed"));
        QCOMPARE(work().value(QStringLiteral("indicator")).toString(), QStringLiteral("failed"));
        QCOMPARE(work().value(QStringLiteral("firstFailed")).toString(), second);
        QCOMPARE(work().value(QStringLiteral("railEntries")).toList().last().toMap().value(QStringLiteral("state")).toString(), QStringLiteral("done"));
        replace(3, first, QStringLiteral("asking"));
        QCOMPARE(work().value(QStringLiteral("indicator")).toString(), QStringLiteral("question"));
        replace(4, first, QStringLiteral("done"));
        replace(5, second, QStringLiteral("done"));
        QVERIFY(!work().contains(QStringLiteral("indicator")));
        QVERIFY(work().value(QStringLiteral("firstFailed")).toString().isEmpty());
    }

    void aPictureComesFromTheRuntimeUprightAtTheSizeOfItsFrameUnlessNoViewWaitsForIt()
    {
        OpenChat open;
        open.frame(QJsonDocument::fromJson(snapshot(1, QStringLiteral("idle"), {})).object());
        kodosi::ChatImages images(open.chats);
        const auto name = QStringLiteral("picture-0a1b2c3d4e5f6a7b.jpg");
        int given = 0;
        const auto ask = [&](const QString& copy, const QString& shape, QSize size) {
            std::unique_ptr<QQuickImageResponse> response(images.requestImageResponse(test::id(1) + u'/' + copy + u'/' + name + shape, size));
            QObject::connect(response.get(), &QQuickImageResponse::finished, this, [&given] { ++given; }, Qt::QueuedConnection);
            return response;
        };
        const auto image = [](const QQuickImageResponse& response) {
            const std::unique_ptr<QQuickTextureFactory> texture(response.textureFactory());
            return texture ? texture->image() : QImage {};
        };
        const auto answer = [&](const QJsonObject& request) {
            open.chats.apply({ { QStringLiteral("type"), QStringLiteral("chat.result") }, { QStringLiteral("operation"), QStringLiteral("chat.picture") },
                { QStringLiteral("requestId"), request.value(QStringLiteral("requestId")) },
                { QStringLiteral("file"), QStringLiteral(KODOSI_PICTURE_FIXTURES "/photo.jpg") } });
        };
        const auto whole = ask(QStringLiteral("small"), {}, QSize(8, 16));
        const auto circle = ask(QStringLiteral("small"), QStringLiteral("?corner=0.5"), QSize(8, 8));
        QTRY_COMPARE(open.commands.of(QStringLiteral("chat.picture")).size(), 2);
        for (const auto& copy : open.commands.of(QStringLiteral("chat.picture"))) {
            QCOMPARE(copy.value(QStringLiteral("pipe")).toString(), open.pipe);
            QCOMPARE(copy.value(QStringLiteral("name")).toString(), name);
            QVERIFY(copy.value(QStringLiteral("small")).toBool());
            answer(copy);
        }
        QTRY_COMPARE(given, 2);

        const auto upright = image(*whole);
        QCOMPARE(upright.size(), QSize(8, 16));
        const auto top = upright.pixelColor(4, 1);
        const auto bottom = upright.pixelColor(4, 14);
        QVERIFY(top.red() > top.blue() && bottom.blue() > bottom.red());
        const auto rounded = image(*circle);
        QCOMPARE(rounded.size(), QSize(8, 8));
        QCOMPARE(qAlpha(rounded.pixel(0, 0)), 0);
        QCOMPARE(qAlpha(rounded.pixel(4, 4)), 255);

        const auto gone = ask(QStringLiteral("full"), {}, {});
        QTRY_COMPARE(open.commands.of(QStringLiteral("chat.picture")).size(), 3);
        const auto full = open.commands.of(QStringLiteral("chat.picture")).last();
        QVERIFY(!full.value(QStringLiteral("small")).toBool());
        open.chats.apply({ { QStringLiteral("type"), QStringLiteral("chat.error") }, { QStringLiteral("operation"), QStringLiteral("chat.picture") },
            { QStringLiteral("requestId"), full.value(QStringLiteral("requestId")) },
            { QStringLiteral("message"), QStringLiteral("This picture is no longer available.") } });
        QTRY_COMPARE(given, 3);
        QVERIFY(gone->textureFactory() == nullptr);
        QVERIFY(!gone->errorString().isEmpty());

        const auto passed = ask(QStringLiteral("small"), {}, QSize(8, 8));
        passed->cancel();
        const auto left = ask(QStringLiteral("small"), {}, QSize(8, 8));
        QTRY_COMPARE(open.commands.of(QStringLiteral("chat.picture")).size(), 4);
        left->cancel();
        answer(open.commands.of(QStringLiteral("chat.picture")).last());
        QTRY_COMPARE(given, 5);
        QVERIFY(passed->textureFactory() == nullptr);
        QVERIFY(left->textureFactory() == nullptr);
    }

    void aMessageTakesTheFilesOfTheDraftOnceTheRuntimeHasItAndAnAnswerToTheAgentLeavesThemThere()
    {
        OpenChat open;
        auto* chat = open.chat;
        open.frame(QJsonDocument::fromJson(snapshot(1, QStringLiteral("idle"), {})).object());
        QTemporaryDir folder;
        const auto png = shotFile(folder, QStringLiteral("shot.png"), "PNG");
        const auto bmp = shotFile(folder, QStringLiteral("shot.bmp"), "BMP");
        QImage photo(2400, 1600, QImage::Format_RGB32);
        photo.fill(Qt::darkCyan);
        QVERIFY(photo.save(folder.filePath(QStringLiteral("photo.jpg")), "JPEG"));
        const auto written = [&folder](const QString& name, const QByteArray& bytes) {
            QFile file(folder.filePath(name));
            return file.open(QIODevice::WriteOnly) && file.write(bytes) == bytes.size() ? file.fileName() : QString {};
        };
        const auto notes = written(QStringLiteral("notes.txt"), "No picture here");
        const auto broken = written(QStringLiteral("broken.png"), "No picture here either");
        QVERIFY(!notes.isEmpty() && !broken.isEmpty());

        chat->addFiles({ png, bmp, QUrl::fromLocalFile(folder.filePath(QStringLiteral("photo.jpg"))), QUrl::fromLocalFile(notes),
            QUrl::fromLocalFile(broken), QUrl(QStringLiteral("https://kodosi.com/shot.png")) });
        QCOMPARE(chat->preparing(), 4);
        QCOMPARE(chat->files().size(), 1);
        QCOMPARE(chat->refusal(), QStringLiteral("Kodosi cannot read this file."));
        chat->setDraft(QStringLiteral("Look"));
        QVERIFY(!chat->submit());
        QTRY_COMPARE(chat->preparing(), 0);
        QCOMPARE(chat->pictures().size(), 3);
        QCOMPARE(chat->files().size(), 2);
        QCOMPARE(chat->files().first().toMap().value(QStringLiteral("name")).toString(), QStringLiteral("notes.txt"));
        QVERIFY(chat->pictures().first().toMap().value(QStringLiteral("thumbnail")).toString().startsWith(QStringLiteral("data:image/png;base64,")));

        QVERIFY(chat->submit());
        const auto message = open.commands.of(QStringLiteral("chat.send")).last();
        QCOMPARE(message.value(QStringLiteral("pipe")).toString(), open.pipe);
        QCOMPARE(message.value(QStringLiteral("text")).toString(), QStringLiteral("Look"));
        QCOMPARE(message.value(QStringLiteral("files")).toArray(),
            (QJsonArray { QDir::toNativeSeparators(notes), QDir::toNativeSeparators(broken) }));
        const auto pictures = message.value(QStringLiteral("pictures")).toArray();
        QCOMPARE(pictures.size(), 3);
        QFile kept(png.toLocalFile());
        QVERIFY(kept.open(QIODevice::ReadOnly));
        QFile sent(pictures.at(0).toString());
        QVERIFY(sent.open(QIODevice::ReadOnly));
        QCOMPARE(sent.readAll(), kept.readAll());
        for (const auto& [index, size] : { std::pair { 1, shot().size() }, std::pair { 2, QSize(2048, 1365) } }) {
            QImageReader encoded(pictures.at(index).toString());
            QCOMPARE(encoded.format(), QByteArray("jpeg"));
            QCOMPARE(encoded.size(), size);
        }
        QCOMPARE(chat->draft(), QStringLiteral("Look"));
        QCOMPARE(chat->pictures().size(), 3);
        QCOMPARE(chat->files().size(), 2);
        chat->setDraft(QStringLiteral("Look and"));
        open.chats.apply({ { QStringLiteral("type"), QStringLiteral("chat.result") },
            { QStringLiteral("requestId"), message.value(QStringLiteral("requestId")) }, { QStringLiteral("operation"), QStringLiteral("chat.send") } });
        QCOMPARE(chat->draft(), QStringLiteral("and"));
        QVERIFY(chat->pictures().isEmpty());
        QVERIFY(chat->files().isEmpty());
        QVERIFY(chat->refusal().isEmpty());
        QVERIFY(QFile::exists(notes));

        chat->addFiles(QList<QUrl>(9, png));
        QCOMPARE(chat->refusal(), QStringLiteral("A message takes up to 8 files, 32 MB in all."));
        QTRY_COMPARE(chat->pictures().size(), 8);
        chat->addFiles({ QUrl::fromLocalFile(notes) });
        QVERIFY(chat->files().isEmpty());

        const QJsonObject ask { { QStringLiteral("id"), QStringLiteral("a1") },
            { QStringLiteral("body"), QJsonObject { { QStringLiteral("kind"), QStringLiteral("question") }, { QStringLiteral("questions"), QJsonArray {} } } } };
        open.frame({ { QStringLiteral("update"), QJsonObject { { QStringLiteral("revision"), 2 },
                                                     { QStringLiteral("changes"), QJsonArray { QJsonObject { { QStringLiteral("change"), QStringLiteral("asks") },
                                                                                      { QStringLiteral("asks"), QJsonArray { ask } } } } } } } });
        chat->setDraft({});
        QVERIFY(!chat->submit());
        chat->setDraft(QStringLiteral("Not this way"));
        QVERIFY(chat->submit());
        QCOMPARE(open.sent().value(QStringLiteral("do")).toString(), QStringLiteral("answer"));
        QCOMPARE(chat->pictures().size(), 8);
    }

    void aPhotoOnItsSideGoesUprightWithoutWhereItWasTaken()
    {
        OpenChat open;
        auto* chat = open.chat;
        open.frame(QJsonDocument::fromJson(snapshot(1, QStringLiteral("idle"), {})).object());
        chat->addFiles({ QUrl::fromLocalFile(QStringLiteral(KODOSI_PICTURE_FIXTURES "/photo.jpg")) });
        QTRY_COMPARE(chat->pictures().size(), 1);

        QVERIFY(chat->submit());
        QFile sent(open.commands.of(QStringLiteral("chat.send")).last().value(QStringLiteral("pictures")).toArray().first().toString());
        QVERIFY(sent.open(QIODevice::ReadOnly));
        const auto bytes = sent.readAll();
        QVERIFY(!bytes.contains("Exif"));
        const auto photo = QImage::fromData(bytes);
        QCOMPARE(photo.size(), QSize(16, 32));
        const auto top = photo.pixelColor(8, 2);
        const auto bottom = photo.pixelColor(8, 29);
        QVERIFY(top.red() > top.blue() && bottom.blue() > bottom.red());
    }

    void aLargePictureGoesAsAJpegWhenNothingShowsThroughItAndSmallerWhenSomethingDoes()
    {
        OpenChat open;
        auto* chat = open.chat;
        open.frame(QJsonDocument::fromJson(snapshot(1, QStringLiteral("idle"), {})).object());
        QTemporaryDir folder;
        QRandomGenerator random(7);
        for (const int cover : { 0xFF, 0x7F }) {
            QImage noise(1200, 1200, QImage::Format_ARGB32);
            for (int y = 0; y < noise.height(); ++y) {
                auto* row = reinterpret_cast<QRgb*>(noise.scanLine(y));
                for (int x = 0; x < noise.width(); ++x)
                    row[x] = qRgba(random.bounded(256), random.bounded(256), random.bounded(256), cover);
            }
            const auto path = folder.filePath(QStringLiteral("noise-%1.png").arg(cover));
            QVERIFY(noise.save(path, "PNG"));
            QVERIFY(QFileInfo(path).size() > KODOSI_PICTURE_MAX_BYTES);
            chat->addFiles({ QUrl::fromLocalFile(path) });
        }
        QTRY_COMPARE_WITH_TIMEOUT(chat->pictures().size(), 2, 30000);

        QVERIFY(chat->submit());
        const auto files = open.commands.of(QStringLiteral("chat.send")).last().value(QStringLiteral("pictures")).toArray();
        QCOMPARE(files.size(), 2);
        for (const auto& [index, format] : { std::pair { 0, QByteArray("jpeg") }, std::pair { 1, QByteArray("png") } }) {
            const auto file = files.at(index).toString();
            QVERIFY(QFileInfo(file).size() <= KODOSI_PICTURE_MAX_BYTES);
            QImageReader sent(file);
            QCOMPARE(sent.format(), format);
            if (format == "png")
                QVERIFY(sent.size().width() < 1200);
        }
    }

    void aLateReceiptKeepsTheNextDraftAndItsIndentation()
    {
        OpenChat open;
        open.frame(QJsonDocument::fromJson(snapshot(1, QStringLiteral("idle"), {})).object());
        const auto send = [&open](const QString& next, const QString& expected) {
            open.chat->setDraft(QStringLiteral("Look"));
            QVERIFY(open.chat->submit());
            const auto message = open.commands.of(QStringLiteral("chat.send")).last();
            open.chat->setDraft(next);
            open.chats.apply({ { QStringLiteral("type"), QStringLiteral("chat.result") },
                { QStringLiteral("requestId"), message.value(QStringLiteral("requestId")) }, { QStringLiteral("operation"), QStringLiteral("chat.send") } });
            QCOMPARE(open.chat->draft(), expected);
        };
        send(QStringLiteral("Look and"), QStringLiteral("and"));
        send(QStringLiteral("Look  indented"), QStringLiteral("  indented"));
        send(QStringLiteral("Look\n\tcode"), QStringLiteral("\n\tcode"));
        send(QStringLiteral("A new draft"), QStringLiteral("A new draft"));
    }

    void aMessageThatDidNotGoKeepsItsWordsPicturesAndIdAndSaysWhy()
    {
        OpenChat open;
        auto* chat = open.chat;
        open.frame(QJsonDocument::fromJson(snapshot(1, QStringLiteral("idle"), {})).object());
        QTemporaryDir folder;
        chat->addFiles({ shotFile(folder, QStringLiteral("shot.png"), "PNG") });
        QTRY_COMPARE(chat->pictures().size(), 1);
        chat->setDraft(QStringLiteral("What is on it?"));
        const auto failed = [&open] {
            const auto message = open.commands.of(QStringLiteral("chat.send")).last();
            open.chats.apply({ { QStringLiteral("type"), QStringLiteral("chat.error") },
                { QStringLiteral("requestId"), message.value(QStringLiteral("requestId")) }, { QStringLiteral("operation"), QStringLiteral("chat.send") },
                { QStringLiteral("message"), QStringLiteral("The message did not go out. Send it again.") } });
            return message.value(QStringLiteral("messageId")).toString();
        };

        QVERIFY(chat->submit());
        QVERIFY(chat->sending());
        QVERIFY(!chat->submit());
        QCOMPARE(open.commands.of(QStringLiteral("chat.send")).last().value(QStringLiteral("destination")).toString(), test::id(7));
        open.frame(QJsonDocument::fromJson(update(2, { QJsonObject { { QStringLiteral("change"), QStringLiteral("reset") },
            { QStringLiteral("destination"), test::id(8) } } })).object());
        const auto lost = failed();

        QVERIFY(!chat->sending());
        QCOMPARE(chat->draft(), QStringLiteral("What is on it?"));
        QCOMPARE(chat->pictures().size(), 1);
        QCOMPARE(chat->refusal(), QStringLiteral("The message did not go out. Send it again."));
        QVERIFY(chat->submit());
        QCOMPARE(open.commands.of(QStringLiteral("chat.send")).last().value(QStringLiteral("destination")).toString(), test::id(8));
        QCOMPARE(failed(), lost);
        chat->setDraft(QStringLiteral("What is on it now?"));
        QVERIFY(chat->submit());
        QVERIFY(failed() != lost);
    }

    void aPasteTakesCopiedFilesOrAPictureBeforeTheWordsThatCameWithThem()
    {
        OpenChat open;
        QByteArray png;
        QBuffer buffer(&png);
        buffer.open(QIODevice::WriteOnly);
        shot().save(&buffer, "PNG");
        auto* copied = new QMimeData;
        copied->setData(QStringLiteral("image/png"), png);
        copied->setText(QStringLiteral("https://kodosi.com/shot.png"));
        QGuiApplication::clipboard()->setMimeData(copied);
        QVERIFY(open.chat->pasteFiles());
        QTRY_COMPARE(open.chat->pictures().size(), 1);

        QTemporaryDir folder;
        QFile notes(folder.filePath(QStringLiteral("notes.txt")));
        QVERIFY(notes.open(QIODevice::WriteOnly) && notes.write("Words in a file") > 0);
        notes.close();
        auto* files = new QMimeData;
        files->setUrls({ QUrl::fromLocalFile(notes.fileName()) });
        files->setText(notes.fileName());
        QGuiApplication::clipboard()->setMimeData(files);
        QVERIFY(open.chat->pasteFiles());
        QCOMPARE(open.chat->files().size(), 1);

        QGuiApplication::clipboard()->setText(QStringLiteral("Only words"));
        QVERIFY(!open.chat->pasteFiles());
        QCOMPARE(open.chat->preparing(), 0);
        QCOMPARE(open.chat->pictures().size(), 1);
        QCOMPARE(open.chat->files().size(), 1);
    }

};

QTEST_MAIN(TerminalChatTest)
#include "tst_terminal_chat.moc"
