#include "SessionFixture.hpp"
#include "presentation/CanvasDocuments.hpp"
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
#include <QJsonArray>
#include <QJsonDocument>
#include <QLocale>
#include <QMimeData>
#include <QRandomGenerator>
#include <QTemporaryDir>
#include <QtTest/QTest>

#include <kodosi_runtime.h>

#include <utility>

namespace {
class Commands final : public kodosi::CommandDispatcher, public kodosi::VideoWatcher {
public:
    QList<QJsonObject> values;
    Result send(QByteArrayView bytes) override
    {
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

QByteArray snapshot(int revision, const QString& state, QJsonArray items)
{
    return QJsonDocument(QJsonObject { { QStringLiteral("snapshot"),
                                QJsonObject { { QStringLiteral("revision"), revision }, { QStringLiteral("state"), state },
                                    { QStringLiteral("facts"), QJsonObject {} }, { QStringLiteral("items"), items } } } })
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

// A chat whose pipe is open, with the frames that the host sends it and the requests that it sends.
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

    void aPersonsMentionsComeApartFromTheWordsAroundThem()
    {
        kodosi::ChatProse prose;
        const auto parts = prose.said(QStringLiteral("Ask **@leo** & @Amber Wren"),
            { QStringLiteral("Leo Park"), QStringLiteral("leo"), QStringLiteral("Amber Wren") });
        QStringList shown;
        for (const auto& part : parts) {
            const auto values = part.toMap();
            shown.append(values.value(QStringLiteral("text")).toString() + QLatin1Char('|')
                + values.value(QStringLiteral("html")).toString() + QLatin1Char('|')
                + QString::number(values.value(QStringLiteral("mention")).toInt()));
        }
        QCOMPARE(shown, QStringList({ QStringLiteral("Ask |Ask |-1"), QStringLiteral("@leo|@leo|1"),
                            QStringLiteral(" & | &amp; |-1"), QStringLiteral("@Amber Wren|@Amber Wren|2") }));
    }

    void anAgentsWordsBecomeEscapedRichTextWhoseLinksLeadToTheAddressesAndFilesTheyName()
    {
        const auto blocks = kodosi::ChatProse::blocks(
            QStringLiteral("**<b>** & [docs](https://kodosi.com/a?b=1&c=2)\n`src/main.rs` and ~/notes/plan.md"),
            QStringLiteral("/home/ana/kodosi"));
        QCOMPARE(blocks.size(), 1);
        QCOMPARE(blocks.first().toMap().value(QStringLiteral("html")).toString(),
            QStringLiteral("<span style=\"white-space:pre-wrap\"><b>&lt;b&gt;</b> &amp; <a href=\"https://kodosi.com/a?b=1&amp;c=2\">docs</a>\n"
                           "<a href=\"file:///home/ana/kodosi/src/main.rs\"><code>src/main.rs</code></a> and "
                           "<a href=\"~/notes/plan.md\">~/notes/plan.md</a></span>"));
    }

    void aHelpersWordsReachAScreenReaderAsPlainWords()
    {
        const auto lines = kodosi::ChatProse::lines(QStringLiteral("- **<b>** & done\n\n`a < b`"));
        QCOMPARE(lines.plain, QStringLiteral("\u2022 <b> & done\na < b"));
        QVERIFY(lines.rich.contains(QStringLiteral("<b>&lt;b&gt;</b> &amp; done")));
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

    void theChatKnowsThePeersOfItsAgentAndTheAgentsThatAMessageNamesOrHandsOver()
    {
        Commands commands;
        kodosi::SessionCatalogModel sessions;
        kodosi::CanvasDocuments documents(commands, commands, sessions);
        kodosi::SessionChats chats(documents, sessions);
        auto* chat = chats.chat(test::id(1));
        chat->watch();
        const auto pipe = commands.of(QStringLiteral("document.open")).first().value(QStringLiteral("pipe")).toString();
        int sequence = 0;
        const auto frame = [&](const QJsonObject& value) {
            documents.apply({ { QStringLiteral("type"), QStringLiteral("document.frame") }, { QStringLiteral("pipe"), pipe },
                { QStringLiteral("sequence"), sequence++ }, { QStringLiteral("more"), false },
                { QStringLiteral("data"), QString::fromLatin1(QJsonDocument(value).toJson(QJsonDocument::Compact).toBase64()) } });
        };
        documents.apply({ { QStringLiteral("type"), QStringLiteral("document.opened") }, { QStringLiteral("pipe"), pipe } });
        const QJsonObject elk { { QStringLiteral("name"), QStringLiteral("Timber Elk") }, { QStringLiteral("agent"), QStringLiteral("copilot") } };
        const QJsonArray peers { QJsonObject { { QStringLiteral("terminal"), test::id(2) }, { QStringLiteral("name"), QStringLiteral("Timber Elk") },
            { QStringLiteral("agent"), QStringLiteral("copilot") }, { QStringLiteral("place"), QStringLiteral("KodosiWebsite") } } };
        const auto named = item(QStringLiteral("p1"), { { QStringLiteral("kind"), QStringLiteral("person") },
                                                         { QStringLiteral("text"), QStringLiteral("Ask @Timber Elk") }, { QStringLiteral("mentions"), QJsonArray { elk } } });
        const auto handed = item(QStringLiteral("p2"), { { QStringLiteral("kind"), QStringLiteral("person") }, { QStringLiteral("text"), QString {} },
                                                          { QStringLiteral("handoff"), elk } });
        frame({ { QStringLiteral("snapshot"), QJsonObject { { QStringLiteral("revision"), 4 }, { QStringLiteral("state"), QStringLiteral("working") },
                                                    { QStringLiteral("facts"), QJsonObject {} }, { QStringLiteral("items"), QJsonArray { named, handed } },
                                                    { QStringLiteral("peers"), peers },
                                                    { QStringLiteral("queued"), QJsonArray { QJsonObject { { QStringLiteral("id"), QStringLiteral("q1") },
                                                                                    { QStringLiteral("text"), QString {} }, { QStringLiteral("handoff"), elk } } } } } } });
        QCOMPARE(chat->peers(), (QVariantList { QVariantMap { { QStringLiteral("terminal"), test::id(2) }, { QStringLiteral("name"), QStringLiteral("Timber Elk") },
                                    { QStringLiteral("agent"), QStringLiteral("copilot") }, { QStringLiteral("place"), QStringLiteral("KodosiWebsite") } } }));
        const QVariantMap shownElk { { QStringLiteral("name"), QStringLiteral("Timber Elk") }, { QStringLiteral("agent"), QStringLiteral("copilot") } };
        const auto people = chat->lines();
        QCOMPARE(people.at(0).toMap().value(QStringLiteral("mentions")), QVariant(QVariantList { shownElk }));
        QVERIFY(!people.at(0).toMap().contains(QStringLiteral("handoff")));
        QCOMPARE(people.at(1).toMap().value(QStringLiteral("handoff")), QVariant(shownElk));
        QCOMPARE(chat->queued().first().toMap().value(QStringLiteral("handoff")), QVariant(shownElk));

        frame({ { QStringLiteral("update"), QJsonObject { { QStringLiteral("revision"), 5 },
                                                  { QStringLiteral("changes"), QJsonArray { QJsonObject { { QStringLiteral("change"), QStringLiteral("reset") } } } } } } });
        QCOMPARE(chat->peers().size(), 1);
        frame({ { QStringLiteral("update"), QJsonObject { { QStringLiteral("revision"), 6 },
                                                  { QStringLiteral("changes"), QJsonArray { QJsonObject { { QStringLiteral("change"), QStringLiteral("peers") },
                                                                                   { QStringLiteral("peers"), QJsonArray {} } } } } } } });
        QVERIFY(chat->peers().isEmpty());

        chat->handOff(test::id(2));
        const auto sent = QJsonDocument::fromJson(QByteArray::fromBase64(
            commands.of(QStringLiteral("document.send")).last().value(QStringLiteral("data")).toString().toLatin1())).object();
        QCOMPARE(sent, (QJsonObject { { QStringLiteral("do"), QStringLiteral("handOff") }, { QStringLiteral("terminal"), test::id(2) } }));
    }

    void aWaitingMessageSaysWhenTheAgentReadsItAndEachMessageCountsItsPicturesAndNamesItsFiles()
    {
        OpenChat open;
        const auto waiting = [](const QString& id, const QString& given) {
            QJsonObject queued { { QStringLiteral("id"), id }, { QStringLiteral("text"), id } };
            if (!given.isEmpty())
                queued.insert(QStringLiteral("given"), given);
            return queued;
        };
        const auto named = [](const QString& name) { return QJsonObject { { QStringLiteral("name"), name } }; };
        auto pictured = waiting(QStringLiteral("q1"), QStringLiteral("turn"));
        pictured.insert(QStringLiteral("pictures"), QJsonArray { named(QStringLiteral("picture-1.png")), QJsonObject {} });
        pictured.insert(QStringLiteral("files"), QJsonArray { named(QStringLiteral("notes.txt")), named(QStringLiteral("plan 2.pdf")) });
        const auto said = item(QStringLiteral("p1"), { { QStringLiteral("kind"), QStringLiteral("person") }, { QStringLiteral("text"), QString {} },
                                                        { QStringLiteral("pictures"), QJsonArray { QJsonObject {} } },
                                                        { QStringLiteral("files"), QJsonArray { named(QStringLiteral("trace.log")) } } });
        open.frame({ { QStringLiteral("snapshot"), QJsonObject { { QStringLiteral("revision"), 1 }, { QStringLiteral("state"), QStringLiteral("working") },
                                                       { QStringLiteral("facts"), QJsonObject {} }, { QStringLiteral("items"), QJsonArray { said } },
                                                       { QStringLiteral("queued"), QJsonArray { pictured, waiting(QStringLiteral("q2"), QStringLiteral("step")),
                                                                                       waiting(QStringLiteral("q3"), {}) } } } } });
        const auto queued = open.chat->queued();
        QCOMPARE(queued.size(), 3);
        QCOMPARE(queued.at(0).toMap().value(QStringLiteral("given")).toString(), QStringLiteral("turn"));
        QCOMPARE(queued.at(0).toMap().value(QStringLiteral("pictures")).toInt(), 2);
        QCOMPARE(queued.at(0).toMap().value(QStringLiteral("files")).toStringList(), (QStringList { QStringLiteral("notes.txt"), QStringLiteral("plan 2.pdf") }));
        QCOMPARE(queued.at(1).toMap().value(QStringLiteral("given")).toString(), QStringLiteral("step"));
        QCOMPARE(queued.at(2).toMap().value(QStringLiteral("given")).toString(), QString {});
        QCOMPARE(queued.at(2).toMap().value(QStringLiteral("pictures")).toInt(), 0);
        QVERIFY(queued.at(2).toMap().value(QStringLiteral("files")).toStringList().isEmpty());
        const auto person = line(open.chat->lines(), QStringLiteral("person"));
        QCOMPARE(person.value(QStringLiteral("pictures")).toInt(), 1);
        QCOMPARE(person.value(QStringLiteral("files")).toStringList(), QStringList { QStringLiteral("trace.log") });
    }

    void aMessageTakesTheFilesOfTheDraftOnceTheRuntimeHasItAndAnAnswerToTheAgentLeavesThemThere()
    {
        OpenChat open;
        auto* chat = open.chat;
        open.frame({ { QStringLiteral("snapshot"), QJsonObject { { QStringLiteral("revision"), 1 }, { QStringLiteral("state"), QStringLiteral("idle") },
                                                       { QStringLiteral("facts"), QJsonObject {} }, { QStringLiteral("items"), QJsonArray {} } } } });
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
        open.frame({ { QStringLiteral("snapshot"), QJsonObject { { QStringLiteral("revision"), 1 }, { QStringLiteral("state"), QStringLiteral("idle") },
                                                       { QStringLiteral("facts"), QJsonObject {} }, { QStringLiteral("items"), QJsonArray {} } } } });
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
        open.frame({ { QStringLiteral("snapshot"), QJsonObject { { QStringLiteral("revision"), 1 }, { QStringLiteral("state"), QStringLiteral("idle") },
                                                       { QStringLiteral("facts"), QJsonObject {} }, { QStringLiteral("items"), QJsonArray {} } } } });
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

    void aMessageThatDidNotGoKeepsItsWordsPicturesAndIdAndSaysWhy()
    {
        OpenChat open;
        auto* chat = open.chat;
        open.frame({ { QStringLiteral("snapshot"), QJsonObject { { QStringLiteral("revision"), 1 }, { QStringLiteral("state"), QStringLiteral("idle") },
                                                       { QStringLiteral("facts"), QJsonObject {} }, { QStringLiteral("items"), QJsonArray {} } } } });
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
        const auto lost = failed();

        QVERIFY(!chat->sending());
        QCOMPARE(chat->draft(), QStringLiteral("What is on it?"));
        QCOMPARE(chat->pictures().size(), 1);
        QCOMPARE(chat->refusal(), QStringLiteral("The message did not go out. Send it again."));
        QVERIFY(chat->submit());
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

    void theChatShowsTheAiCreditsOfItsConversationAgainstThePersonsLimit()
    {
        OpenChat open;
        open.frame({ { QStringLiteral("snapshot"), QJsonObject { { QStringLiteral("revision"), 1 }, { QStringLiteral("state"), QStringLiteral("idle") },
                                                       { QStringLiteral("facts"), QJsonObject {} }, { QStringLiteral("items"), QJsonArray {} } } } });
        QVERIFY(!open.chat->facts().contains(QStringLiteral("credits")));
        int revision = 1;
        const auto credits = [&](const QJsonObject& reported) {
            const QJsonObject change { { QStringLiteral("change"), QStringLiteral("facts") },
                { QStringLiteral("facts"), QJsonObject { { QStringLiteral("credits"), reported } } } };
            open.frame({ { QStringLiteral("update"),
                QJsonObject { { QStringLiteral("revision"), ++revision }, { QStringLiteral("changes"), QJsonArray { change } } } } });
            return open.chat->facts().value(QStringLiteral("credits")).toMap();
        };
        const QLocale locale;
        QCOMPARE(credits({ { QStringLiteral("used"), 12.3456 }, { QStringLiteral("limit"), 50 }, { QStringLiteral("share"), 25 },
                     { QStringLiteral("level"), QStringLiteral("normal") } }),
            (QVariantMap { { QStringLiteral("spent"), locale.toString(12.35) }, { QStringLiteral("limit"), locale.toString(50) },
                { QStringLiteral("used"), 25 }, { QStringLiteral("level"), QStringLiteral("normal") } }));
        QCOMPARE(credits({ { QStringLiteral("used"), 0.5 }, { QStringLiteral("level"), QStringLiteral("normal") } }),
            (QVariantMap { { QStringLiteral("spent"), locale.toString(0.5) } }));
    }
};

QTEST_MAIN(TerminalChatTest)
#include "tst_terminal_chat.moc"
