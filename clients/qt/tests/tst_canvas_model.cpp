#include <kodosi_runtime.h>

#include "SessionFixture.hpp"
#include "canvas/BrowserSound.hpp"
#include "canvas/BrowserSurface.hpp"
#include "canvas/BrowserVideo.hpp"
#include "canvas/ScreenVideo.hpp"
#include "presentation/CanvasDocuments.hpp"
#include "presentation/CanvasModel.hpp"
#include "runtime/RuntimeBridge.hpp"

#include <QBuffer>
#include <QCursor>
#include <QJsonArray>
#include <QJsonDocument>
#include <QSet>
#include <QSignalSpy>
#include <QtTest/QTest>

#include <algorithm>
#include <memory>
#include <utility>

#ifdef Q_OS_LINUX
#include <QScopeGuard>
#include <fcntl.h>
#include <sys/mman.h>
#include <unistd.h>
#endif

namespace {
#ifdef Q_OS_LINUX
void writeBrowserSurface(int fd)
{
    // KBG3, one pixel in each slot. The second generation uses the first slot.
    const quint32 data[] = { 0x3347424b, 0x00010001, 19, 2, 0x10000, 0x10000, 0xff457890, 0xffabcdef };
    QCOMPARE(write(fd, data, sizeof(data)), static_cast<ssize_t>(sizeof(data)));
    QCOMPARE(fcntl(fd, F_ADD_SEALS, F_SEAL_SHRINK | F_SEAL_GROW | F_SEAL_SEAL), 0);
}
#endif

class Commands final : public kodosi::CommandDispatcher, public kodosi::VideoWatcher {
public:
    QList<QJsonObject> values;
    bool busy = false;
    QHash<QString, std::shared_ptr<kodosi::VideoSink>> watched;
    Result send(QByteArrayView bytes) override
    {
        values.append(QJsonDocument::fromJson(bytes.toByteArray()).object());
        if (busy)
            return std::unexpected(kodosi::RuntimeFailure { KODOSI_FFI_BUSY, {}, {} });
        return {};
    }
    void watch(const QString& pipe, std::shared_ptr<kodosi::VideoSink> sink) override { watched.insert(pipe, std::move(sink)); }
    void unwatch(const QString& pipe) override { watched.remove(pipe); }
    QJsonObject request() const { return values.last().value(QStringLiteral("request")).toObject(); }
    QJsonObject last(const QString& type) const
    {
        for (auto value = values.crbegin(); value != values.crend(); ++value) {
            if (value->value(QStringLiteral("type")).toString() == type)
                return *value;
        }
        return {};
    }
    qsizetype count(const QString& type) const
    {
        return std::ranges::count_if(
            values, [&type](const QJsonObject& value) { return value.value(QStringLiteral("type")).toString() == type; });
    }
    QString answerOpen(kodosi::CanvasDocuments& documents) const
    {
        const auto open = last(QStringLiteral("document.open"));
        const auto pipe = open.value(QStringLiteral("pipe")).toString();
        documents.apply({ { QStringLiteral("type"), QStringLiteral("document.result") },
            { QStringLiteral("requestId"), open.value(QStringLiteral("requestId")) },
            { QStringLiteral("operation"), QStringLiteral("document.open") } });
        documents.apply({ { QStringLiteral("type"), QStringLiteral("document.opened") }, { QStringLiteral("pipe"), pipe } });
        return pipe;
    }
    void say(const QString& pipe, const QJsonObject& message) const
    {
        watched.value(pipe)->hand(QJsonDocument(message).toJson(QJsonDocument::Compact));
    }
    QJsonObject told(const QString& type) const
    {
        QJsonObject newest;
        QString letters;
        for (const auto& value : values) {
            if (value.value(QStringLiteral("type")).toString() != QStringLiteral("document.send"))
                continue;
            letters += value.value(QStringLiteral("data")).toString();
            if (value.value(QStringLiteral("more")).toBool())
                continue;
            const auto message = QJsonDocument::fromJson(QByteArray::fromBase64(std::exchange(letters, {}).toLatin1()).mid(1)).object();
            if (message.value(QStringLiteral("type")).toString() == type)
                newest = message;
        }
        return newest;
    }
};

QJsonObject item(const QString& name, int changed)
{
    return { { QStringLiteral("key"), QStringLiteral("/work/") + name }, { QStringLiteral("name"), name },
        { QStringLiteral("kind"), QStringLiteral("page") }, { QStringLiteral("revision"), 1 }, { QStringLiteral("bytes"), 120 },
        { QStringLiteral("changed"), changed } };
}

QJsonObject terminal(QJsonObject canvas)
{
    auto entry = test::session(1);
    entry.insert(QStringLiteral("canvas"), canvas);
    return entry;
}

QJsonObject canvas(int sequence, QJsonArray items)
{
    return { { QStringLiteral("sequence"), sequence }, { QStringLiteral("items"), items } };
}

QJsonObject answer(const Commands& commands, QJsonObject answer)
{
    return { { QStringLiteral("type"), QStringLiteral("canvas.result") },
        { QStringLiteral("requestId"), commands.values.last().value(QStringLiteral("requestId")) },
        { QStringLiteral("operation"), QStringLiteral("canvas.request") }, { QStringLiteral("sessionId"), test::id(1) },
        { QStringLiteral("answer"), answer } };
}

QJsonObject screen(QJsonObject state)
{
    state.insert(QStringLiteral("source"), QJsonObject { { QStringLiteral("kind"), QStringLiteral("display") }, { QStringLiteral("id"), 1 } });
    state.insert(QStringLiteral("width"), 1600);
    state.insert(QStringLiteral("height"), 1000);
    if (!state.contains(QStringLiteral("access")))
        state.insert(QStringLiteral("access"), QJsonObject { { QStringLiteral("screen"), true }, { QStringLiteral("input"), true } });
    return state;
}

class Decoder final : public kodosi::VideoSink {
public:
    bool take(const Frame&) noexcept override { return true; }
    void detail(QByteArrayView) noexcept override { }
    void hand(QByteArrayView) noexcept override { }
    void stale(bool) noexcept override { }
    void sound(std::uint32_t, std::span<const std::int16_t>) noexcept override { }
};

QJsonObject part(const QString& key, int revision, qsizetype offset, qsizetype total, const QByteArray& data)
{
    return { { QStringLiteral("answer"), QStringLiteral("part") }, { QStringLiteral("key"), key },
        { QStringLiteral("name"), key.section(QLatin1Char('/'), -1) }, { QStringLiteral("kind"), QStringLiteral("page") },
        { QStringLiteral("revision"), revision }, { QStringLiteral("offset"), offset }, { QStringLiteral("total"), total },
        { QStringLiteral("data"), QString::fromLatin1(data.toBase64()) } };
}
}

class CanvasModelTest final : public QObject {
    Q_OBJECT
private slots:
#ifdef Q_OS_LINUX
    void aLocalBrowserCanShowItsFirstPictureBeforeTheFadeIn()
    {
        const int fd = memfd_create("browser-test", MFD_CLOEXEC | MFD_ALLOW_SEALING);
        QVERIFY(fd >= 0);
        const auto cleanup = qScopeGuard([fd] { close(fd); });
        writeBrowserSurface(fd);

        Commands commands;
        kodosi::SessionCatalogModel sessions;
        sessions.apply(test::snapshot({ test::session(1) }));
        kodosi::CanvasModel canvas(commands, sessions);
        kodosi::CanvasDocuments documents(commands, commands, sessions);
        kodosi::BrowserVideo video;
        video.setDocuments(&documents);
        video.setCanvas(&canvas);
        video.setSessionId(test::id(1));
        // CanvasBrowser fades the picture in only when the first frame arrives.
        video.setVisible(false);
        video.setActive(true);
        const auto pipe = commands.answerOpen(documents);
        QVERIFY(commands.told(QStringLiteral("watch")).value(QStringLiteral("layer")).toBool());
        commands.say(pipe,
            { { QStringLiteral("layerProcess"), getpid() }, { QStringLiteral("layer"), fd }, { QStringLiteral("layerRevision"), 19 } });
        QTRY_COMPARE(video.showing(), QStringLiteral("live"));
        // No video comes beside the local picture, and a still page must
        // not look disconnected for that.
        commands.watched.value(pipe)->stale(true);
        QCoreApplication::sendPostedEvents();
        QCOMPARE(video.showing(), QStringLiteral("live"));
        // A busy page must not fill the queue for tab changes or clear the
        // selected tab while Qt is waiting for its next turn.
        const auto selection = QStringLiteral("selection");
        commands.say(pipe, { { selection, 11 } });
        QTRY_COMPARE(video.window().value(selection).toInt(), 11);
        QSignalSpy changes(&video, &kodosi::BrowserVideo::windowChanged);
        for (int paint = 0; paint < 100; ++paint)
            commands.say(pipe, { { QStringLiteral("paint"), true } });
        commands.say(pipe, { { selection, 12 } });
        QTRY_COMPARE(video.window().value(selection).toInt(), 12);
        QCOMPARE(changes.size(), 1);
        video.setActive(false);
        QVERIFY(commands.watched.isEmpty());
        QCOMPARE(video.showing(), QStringLiteral("resting"));
    }

    void aReusedBrowserDescriptorRequiresTheNewMappingRevision()
    {
        const int fd = memfd_create("browser-test", MFD_CLOEXEC | MFD_ALLOW_SEALING);
        QVERIFY(fd >= 0);
        const auto cleanup = qScopeGuard([fd] { close(fd); });
        writeBrowserSurface(fd);

        const auto process = static_cast<quint32>(getpid());
        const auto descriptor = static_cast<quint32>(fd);
        QVERIFY(!kodosi::BrowserSurface::open(process, descriptor, 18));
        auto current = kodosi::BrowserSurface::open(process, descriptor, 19);
        QVERIFY(current);
        QImage image;
        QCOMPARE(current->read(image), QRect(0, 0, 1, 1));
        QCOMPARE(image.size(), QSize(1, 1));
        QCOMPARE(image.pixel(0, 0), QRgb(0xff457890));
        QVERIFY(current->read(image).isEmpty());
    }

    void localBrowserPatchesOnePaintAndCatchesUpAfterMissingAnother()
    {
        const int fd = memfd_create("browser-test", MFD_CLOEXEC | MFD_ALLOW_SEALING);
        QVERIFY(fd >= 0);
        const auto cleanup = qScopeGuard([fd] { close(fd); });
        quint32 data[] = { 0x3347424b, 0x00040001, 19, 2, 0x40000, 0x30002,
            0xff111111, 0xff222222, 0xff333333, 0xff444444, 0xff111111, 0xff222222, 0xff555555, 0xff444444 };
        QCOMPARE(write(fd, data, sizeof(data)), static_cast<ssize_t>(sizeof(data)));
        QCOMPARE(fcntl(fd, F_ADD_SEALS, F_SEAL_SHRINK | F_SEAL_GROW | F_SEAL_SEAL), 0);
        auto surface = kodosi::BrowserSurface::open(getpid(), fd, 19);
        QVERIFY(surface);
        QImage image;
        const auto page = QRect(0, 0, 1, 4);
        QCOMPARE(surface->read(image), page);
        const auto* first = image.constBits();
        data[3] = 3;
        QCOMPARE(pwrite(fd, data, sizeof(data), 0), static_cast<ssize_t>(sizeof(data)));
        QCOMPARE(surface->read(image), QRect(0, 2, 1, 1));
        QVERIFY(image.constBits() == first);
        QCOMPARE(image.pixel(0, 2), QRgb(0xff555555));

        // Paint four also changed the first row. Paint five only reports row two.
        data[3] = 5;
        data[10] = 0xff667788;
        data[12] = 0xff990011;
        QCOMPARE(pwrite(fd, data, sizeof(data), 0), static_cast<ssize_t>(sizeof(data)));
        QCOMPARE(surface->read(image), page);
        QCOMPARE(image.pixel(0, 0), QRgb(0xff667788));
        QCOMPARE(image.pixel(0, 2), QRgb(0xff990011));

        data[3] = 6;
        data[4] = 0xffff0002;
        QCOMPARE(pwrite(fd, data, sizeof(data), 0), static_cast<ssize_t>(sizeof(data)));
        QCOMPARE(surface->read(image), page);
        QCOMPARE(image.pixel(0, 0), QRgb(0xff111111));
    }
#endif

    void browserFileResultsKeepTheirRequestAndSelectionOrder()
    {
        Commands commands;
        kodosi::SessionCatalogModel sessions;
        kodosi::CanvasModel model(commands, sessions);
        QSignalSpy sent(&model, &kodosi::CanvasModel::filesGiven);
        const auto session = test::id(1);
        const auto a = QUrl::fromLocalFile(QStringLiteral("/tmp/a.txt"));
        const auto b = QUrl::fromLocalFile(QStringLiteral("/tmp/b.txt"));
        const auto first = QStringLiteral("first");
        const auto next = QStringLiteral("next");
        const auto finish = [&](qsizetype i, const QString& key) {
            const auto id = commands.values.at(i).value(QStringLiteral("requestId"));
            model.apply({ { QStringLiteral("type"), QStringLiteral("canvas.result") }, { QStringLiteral("requestId"), id },
                { QStringLiteral("answer"), QJsonObject { { QStringLiteral("key"), key } } } });
        };

        model.giveFiles(session, first, { a, b });
        model.giveFiles(session, next, { b });
        QCOMPARE(commands.values.size(), 3);
        finish(1, QStringLiteral("two"));
        QCOMPARE(sent.size(), 0);
        finish(2, QStringLiteral("other"));
        QCOMPARE(sent.size(), 1);
        QCOMPARE(sent.at(0).at(1).toString(), next);
        QCOMPARE(sent.at(0).at(2).toStringList(), QStringList { QStringLiteral("other") });
        finish(0, QStringLiteral("one"));
        QCOMPARE(sent.size(), 2);
        QCOMPARE(sent.at(1).at(1).toString(), first);
        QCOMPARE(sent.at(1).at(2).toStringList(), (QStringList { QStringLiteral("one"), QStringLiteral("two") }));

        model.giveFiles(session, next, { a, b });
        finish(3, QStringLiteral("ok"));
        finish(4, {});
        QCOMPARE(sent.size(), 3);
        QVERIFY(sent.at(2).at(2).toStringList().isEmpty());
        model.giveFiles(session, first, {});
        QCOMPARE(sent.size(), 4);
        QVERIFY(sent.at(3).at(2).toStringList().isEmpty());
    }

    void copyingSignInsRequiresASiteOrAnExplicitChoiceOfAllSites()
    {
        Commands commands;
        kodosi::SessionCatalogModel sessions;
        kodosi::CanvasModel model(commands, sessions);
        const auto operation = QStringLiteral("browser.copy");
        const auto source = QStringLiteral("Firefox");
        model.copySignIns(source, QStringLiteral("  "), false);
        QCOMPARE(commands.count(operation), 0);
        model.copySignIns(source, QStringLiteral("example.com"), false);
        const auto copy = commands.last(operation);
        QCOMPARE(copy.value(QStringLiteral("scope")).toObject().value(QStringLiteral("site")).toString(), QStringLiteral("example.com"));
        model.applyBrowser({ { QStringLiteral("type"), QStringLiteral("browser.result") }, { QStringLiteral("operation"), operation },
            { QStringLiteral("requestId"), copy.value(QStringLiteral("requestId")) }, { QStringLiteral("sites"), 1 } });
        model.copySignIns(source, {}, true);
        QCOMPARE(commands.last(operation).value(QStringLiteral("scope")).toString(), QStringLiteral("all"));
    }

    void windowUpdatesCannotRestoreAnOldWriterOrResetTheSessionTile()
    {
        Commands commands;
        kodosi::SessionCatalogModel sessions;
        kodosi::CanvasModel model(commands, sessions);
        const auto announce = [&](int revision, int incarnation) {
            auto entry = terminal({ { QStringLiteral("sequence"), 1 }, { QStringLiteral("desktopRevision"), revision } });
            entry.insert(QStringLiteral("incarnationId"), test::id(incarnation));
            sessions.apply(test::snapshot({ entry }));
        };
        const auto receipt = [&](int revision) {
            const QJsonObject state { { QStringLiteral("phase"), QStringLiteral("human") },
                { QStringLiteral("run"), test::id(3) }, { QStringLiteral("revision"), revision },
                { QStringLiteral("inputGeneration"), revision } };
            return answer(commands, { { QStringLiteral("answer"), QStringLiteral("desktop") }, { QStringLiteral("state"), state } });
        };
        announce(1, 100);
        QSignalSpy resets(&sessions, &QAbstractItemModel::modelReset);
        announce(2, 100);
        announce(3, 100);
        QCOMPARE(resets.size(), 0);
        QCOMPARE(commands.count(QStringLiteral("canvas.request")), 1);
        model.apply(receipt(1));
        QVERIFY(model.desktopWindows().isEmpty());
        QCOMPARE(commands.count(QStringLiteral("canvas.request")), 2);
        model.apply(receipt(3));
        QCOMPARE(model.controlledSession(), test::id(1));

        announce(4, 100);
        const auto delayed = receipt(4);
        announce(4, 101);
        model.apply(delayed);
        QVERIFY(model.desktopWindows().isEmpty());
        model.apply(receipt(4));
        QCOMPARE(model.controlledSession(), test::id(1));
    }

    void anItemIsReadInPartsAndAgainWhenItChanges()
    {
        Commands commands;
        kodosi::SessionCatalogModel sessions;
        kodosi::CanvasModel model(commands, sessions);
        const auto id = test::id(1);
        const auto key = QStringLiteral("/work/plan.html");
        sessions.apply(test::snapshot({ terminal(canvas(3, { item(QStringLiteral("plan.html"), 3) })) }));
        QSignalSpy loaded(&model, &kodosi::CanvasModel::loaded);
        QVERIFY(!model.load(id, key));
        QCOMPARE(commands.request().value(QStringLiteral("type")).toString(), QStringLiteral("read"));
        QCOMPARE(commands.request().value(QStringLiteral("offset")).toInt(), 0);
        model.apply(answer(commands, { { QStringLiteral("answer"), QStringLiteral("stale") },
                                         { QStringLiteral("key"), key }, { QStringLiteral("revision"), 2 } }));
        QCOMPARE(commands.request().value(QStringLiteral("revision")).toInt(), 2);
        model.apply(answer(commands, part(key, 2, 0, 9, QByteArrayLiteral("<p>Pl"))));
        QCOMPARE(commands.request().value(QStringLiteral("offset")).toInt(), 5);
        model.apply(answer(commands, part(key, 2, 5, 9, QByteArrayLiteral("an</"))));
        QCOMPARE(loaded.size(), 1);
        QCOMPARE(model.stored(id, key).value_or(QByteArray {}), QByteArrayLiteral("<p>Plan</"));
        QVERIFY(model.load(id, key));
        const auto address = QUrl(model.pageAddress(id, key));
        QCOMPARE(model.published(address).value_or(std::pair<QByteArray, QByteArray> {}).second, QByteArrayLiteral("<p>Plan</"));
        QCOMPARE(QUrl(model.pageAddress(id, key)), address);
        QVERIFY(!model.published(QUrl(QStringLiteral("kodosi-canvas://page/99"))));
        const auto before = commands.values.size();
        model.apply(answer(commands, part(key, 2, 0, 9, QByteArrayLiteral("x"))));
        QCOMPARE(commands.values.size(), before);
    }

    void aPartFromADifferentFileOrRevisionCannotFinishARead()
    {
        const auto id = test::id(1);
        const auto key = QStringLiteral("/work/plan.html");
        for (const auto& last : {
                 part(QStringLiteral("/work/other.html"), 1, 2, 4, QByteArrayLiteral("cd")),
                 part(key, 2, 2, 4, QByteArrayLiteral("cd")),
                 part(key, 1, 2, 5, QByteArrayLiteral("cde")),
             }) {
            Commands commands;
            kodosi::SessionCatalogModel sessions;
            kodosi::CanvasModel model(commands, sessions);
            sessions.apply(test::snapshot({ terminal(canvas(1, { item(QStringLiteral("plan.html"), 1) })) }));
            QSignalSpy failed(&model, &kodosi::CanvasModel::failed);
            QVERIFY(!model.load(id, key));
            model.apply(answer(commands, part(key, 1, 0, 4, QByteArrayLiteral("ab"))));
            model.apply(answer(commands, last));
            QCOMPARE(failed.size(), 1);
            QVERIFY(!model.stored(id, key));
        }
    }

    void canvasPromptsExcludeTerminalControls()
    {
        const auto path = QStringLiteral("/work/plan.md");
        const auto prompt = kodosi::CanvasModel::about(path, QStringLiteral("round\neach\u001b[2J line\r"));
        QVERIFY(prompt.contains(path));
        QVERIFY(prompt.contains(QStringLiteral("round")) && prompt.contains(QStringLiteral("line")));
        QVERIFY(!prompt.contains(u'\n') && !prompt.contains(u'\r') && !prompt.contains(u'\x1b'));
    }

    void aLinkOnTheCanvasOfAnotherComputerOpensNoAddressOfThatComputerHere()
    {
        Commands commands;
        kodosi::SessionCatalogModel sessions;
        kodosi::CanvasModel model(commands, sessions);
        auto remote = test::session(1, true);
        remote.insert(QStringLiteral("hostName"), QStringLiteral("studio"));
        sessions.apply(test::snapshot({ remote }));
        QSignalSpy refused(&model, &kodosi::CanvasModel::linkRefused);
        QSignalSpy asked(&model, &kodosi::CanvasModel::linkQuestionRequested);

        model.follow(test::id(1), QUrl(QStringLiteral("http://localhost:3000/")));
        QCOMPARE(refused.size(), 1);
        QCOMPARE(refused.first().at(0).toString(), test::id(1));
        QVERIFY(refused.first().at(2).toString().contains(QStringLiteral("studio")));

        model.follow(test::id(1), QUrl(QStringLiteral("file:///home/ana/plan.md")));
        QCOMPARE(refused.size(), 2);
        QVERIFY(refused.last().at(2).toString().contains(QStringLiteral("studio")));

        model.follow(test::id(1), QUrl(QStringLiteral("vscode://file/home/ana/main.rs")));
        QCOMPARE(asked.size(), 1);
        QVERIFY(commands.values.isEmpty());
    }

    void aDocumentFrameComesBackWholeAndAGapOpensThePipeAgain()
    {
        Commands commands;
        kodosi::SessionCatalogModel sessions;
        kodosi::CanvasDocuments documents(commands, commands, sessions);
        QSignalSpy opened(&documents, &kodosi::CanvasDocuments::opened);
        QSignalSpy received(&documents, &kodosi::CanvasDocuments::received);
        const auto pipe = documents.open(test::id(1), QStringLiteral("/work/plan.docx"));
        const auto part = [&pipe](int sequence, bool more, const QByteArray& data) {
            return QJsonObject { { QStringLiteral("type"), QStringLiteral("document.frame") }, { QStringLiteral("pipe"), pipe },
                { QStringLiteral("sequence"), sequence }, { QStringLiteral("more"), more },
                { QStringLiteral("data"), QString::fromLatin1(data.toBase64()) } };
        };
        const QJsonObject open { { QStringLiteral("type"), QStringLiteral("document.opened") }, { QStringLiteral("pipe"), pipe } };
        documents.apply(open);
        QCOMPARE(opened.size(), 1);
        documents.apply(part(0, true, "Hel"));
        QCOMPARE(received.size(), 0);
        documents.apply(part(1, false, "lo"));
        QCOMPARE(received.size(), 1);
        QCOMPARE(received.first().at(1).toString(), QString::fromLatin1(QByteArray("Hello").toBase64()));
        documents.apply(part(3, false, "x"));
        const auto sent = commands.values.size();
        QCOMPARE(commands.values.at(sent - 2).value(QStringLiteral("type")).toString(), QStringLiteral("document.close"));
        QCOMPARE(commands.values.last().value(QStringLiteral("type")).toString(), QStringLiteral("document.open"));
        documents.apply(part(4, false, "on its way"));
        const auto fresh = commands.answerOpen(documents);
        documents.apply(open);
        documents.apply(part(0, false, "stale"));
        documents.apply({ { QStringLiteral("type"), QStringLiteral("document.closed") }, { QStringLiteral("pipe"), pipe } });
        auto next = part(0, false, "again");
        next.insert(QStringLiteral("pipe"), fresh);
        documents.apply(next);
        QCOMPARE(received.size(), 2);
        QCOMPARE(received.last().at(1).toString(), QString::fromLatin1(QByteArray("again").toBase64()));
    }

    void aTerminalsBrowserHasOnePipeAndTheNewestViewTakesIt()
    {
        Commands commands;
        kodosi::SessionCatalogModel sessions;
        kodosi::CanvasDocuments documents(commands, commands, sessions);
        QSignalSpy closed(&documents, &kodosi::CanvasDocuments::closed);
        const auto first = documents.openVideo(test::id(1), QStringLiteral("browser"), std::make_shared<Decoder>());
        QCOMPARE(commands.answerOpen(documents), first);
        const auto elsewhere = documents.openVideo(test::id(2), QStringLiteral("browser"), std::make_shared<Decoder>());
        QCOMPARE(commands.answerOpen(documents), elsewhere);
        const auto sent = commands.values.size();
        const auto second = documents.openVideo(test::id(1), QStringLiteral("browser"), std::make_shared<Decoder>());
        QCOMPARE(commands.values.size(), sent + 2);
        QCOMPARE(commands.values.at(sent).value(QStringLiteral("type")).toString(), QStringLiteral("document.close"));
        QCOMPARE(commands.values.at(sent).value(QStringLiteral("pipe")).toString(), first);
        QCOMPARE(commands.values.last().value(QStringLiteral("type")).toString(), QStringLiteral("document.open"));
        QCOMPARE(commands.values.last().value(QStringLiteral("pipe")).toString(), second);
        QCOMPARE(closed.size(), 1);
        QCOMPARE(closed.first().at(0).toString(), first);
        QCOMPARE(commands.watched.keys(), QStringList { elsewhere });
        commands.answerOpen(documents);
        QCOMPARE(QSet<QString>(commands.watched.keyBegin(), commands.watched.keyEnd()), (QSet<QString> { elsewhere, second }));
    }

    void aVideoPipeThatOpensAnewGoesToItsDecoderOnlyOnceTheNewOpenIsAnswered()
    {
        Commands commands;
        kodosi::SessionCatalogModel sessions;
        kodosi::CanvasDocuments documents(commands, commands, sessions);
        const auto decoder = std::make_shared<Decoder>();
        const auto pipe = documents.openVideo(test::id(1), QStringLiteral("screen"), decoder);
        const auto earlier = commands.last(QStringLiteral("document.open"));
        QVERIFY(commands.watched.isEmpty());
        documents.renew(pipe);
        QCOMPARE(commands.values.at(commands.values.size() - 2).value(QStringLiteral("type")).toString(), QStringLiteral("document.close"));
        documents.apply({ { QStringLiteral("type"), QStringLiteral("document.result") },
            { QStringLiteral("requestId"), earlier.value(QStringLiteral("requestId")) },
            { QStringLiteral("operation"), QStringLiteral("document.open") } });
        QVERIFY(commands.watched.isEmpty());
        const auto fresh = commands.answerOpen(documents);
        QVERIFY(commands.watched.value(fresh) == decoder);

        documents.renewPipes();
        QVERIFY(commands.watched.isEmpty());
        const auto current = commands.answerOpen(documents);
        QVERIFY(commands.watched.value(current) == decoder);
        commands.busy = true;
        documents.sendVideo(pipe, "move", true);
        commands.busy = false;
        documents.sendVideo(pipe, "release", false);
        QCOMPARE(commands.watched.keys(), QStringList { current });
        QCOMPARE(commands.last(QStringLiteral("document.send")).value(QStringLiteral("pipe")).toString(), current);
        documents.close(pipe);
        QVERIFY(commands.watched.isEmpty());
    }

    void eachPipeOpensAgainAfterTheAppFellBehindAndAnEarlierAnswerClosesNothing()
    {
        Commands commands;
        kodosi::SessionCatalogModel sessions;
        kodosi::CanvasDocuments documents(commands, commands, sessions);
        QSignalSpy received(&documents, &kodosi::CanvasDocuments::received);
        QSignalSpy closed(&documents, &kodosi::CanvasDocuments::closed);
        const auto pipe = documents.open(test::id(1), QStringLiteral("/work/plan.docx"));
        const auto registration = commands.values.last().value(QStringLiteral("requestId"));
        const QJsonObject open { { QStringLiteral("type"), QStringLiteral("document.opened") }, { QStringLiteral("pipe"), pipe } };
        const auto frame = [&pipe](const QByteArray& data) {
            return QJsonObject { { QStringLiteral("type"), QStringLiteral("document.frame") }, { QStringLiteral("pipe"), pipe },
                { QStringLiteral("sequence"), 0 }, { QStringLiteral("more"), false },
                { QStringLiteral("data"), QString::fromLatin1(data.toBase64()) } };
        };
        documents.apply(open);
        documents.renewPipes();
        const auto sent = commands.values.size();
        QCOMPARE(commands.values.at(sent - 2).value(QStringLiteral("type")).toString(), QStringLiteral("document.close"));
        QCOMPARE(commands.values.last().value(QStringLiteral("type")).toString(), QStringLiteral("document.open"));
        documents.apply({ { QStringLiteral("type"), QStringLiteral("document.error") }, { QStringLiteral("requestId"), registration },
            { QStringLiteral("operation"), QStringLiteral("document.open") } });
        QVERIFY(closed.isEmpty());
        documents.apply(frame("before"));
        QVERIFY(received.isEmpty());
        const auto fresh = commands.answerOpen(documents);
        documents.apply(open);
        documents.apply(frame("late"));
        auto next = frame("after");
        next.insert(QStringLiteral("pipe"), fresh);
        documents.apply(next);
        QCOMPARE(received.size(), 1);
        QCOMPARE(received.first().at(1).toString(), QString::fromLatin1(QByteArray("after").toBase64()));
    }

    void aZoomKeepsThePointUnderThePointerAndAsksTheScreenForThatPartOfItsSource()
    {
        class View final : public kodosi::ScreenVideo {
        public:
            using ScreenVideo::streamPoint;
        };
        Commands commands;
        kodosi::SessionCatalogModel sessions;
        kodosi::CanvasDocuments documents(commands, commands, sessions);
        View video;
        video.setSize(QSizeF(800, 500));
        video.setDocuments(&documents);
        video.setSessionId(test::id(1));
        video.setActive(true);
        const auto pipe = commands.answerOpen(documents);
        const auto state = screen({ { QStringLiteral("control"), false } });
        commands.say(pipe, state);
        QTRY_VERIFY(!video.source().isEmpty());
        video.pointer(QStringLiteral("press"), 600, 120, Qt::LeftButton, 1, 0);
        video.key(Qt::Key_A, QStringLiteral("a"), 0, true);
        QVERIFY(commands.told(QStringLiteral("input")).isEmpty());
        const auto pointed = [&] { return video.streamPoint(QPointF(600, 120), false); };

        const auto before = pointed();
        QVERIFY(before.has_value());
        video.zoom(2, 600, 120);

        QCOMPARE(pointed(), before);
        const auto look = commands.told(QStringLiteral("look"));
        QVERIFY(look.value(QStringLiteral("claim")).toBool());
        const auto region = look.value(QStringLiteral("region")).toObject();
        QCOMPARE(look.value(QStringLiteral("source")).toObject(), state.value(QStringLiteral("source")).toObject());
        QCOMPARE(QRectF(region.value(QStringLiteral("x")).toDouble(), region.value(QStringLiteral("y")).toDouble(),
                     region.value(QStringLiteral("width")).toDouble(), region.value(QStringLiteral("height")).toDouble()),
            QRectF(600, 120, 800, 500));
    }

    void aScreenThatIsNotSharedHasNoPipeUntilItIs()
    {
        Commands commands;
        kodosi::SessionCatalogModel sessions;
        kodosi::CanvasDocuments documents(commands, commands, sessions);
        kodosi::ScreenVideo video;
        video.setDocuments(&documents);
        video.setSessionId(test::id(1));
        video.setActive(true);
        const auto pipe = commands.answerOpen(documents);
        QCOMPARE(commands.watched.keys(), QStringList { pipe });

        video.setShared(false);
        QVERIFY(commands.watched.isEmpty());
        QCOMPARE(commands.values.last().value(QStringLiteral("type")).toString(), QStringLiteral("document.close"));
        QCOMPARE(commands.values.last().value(QStringLiteral("pipe")).toString(), pipe);
        const auto opens = commands.count(QStringLiteral("document.open"));
        video.setActive(false);
        video.setActive(true);
        video.retry();
        QCOMPARE(commands.count(QStringLiteral("document.open")), opens);

        video.setShared(true);
        QCOMPARE(commands.count(QStringLiteral("document.open")), opens + 1);
        QCOMPARE(commands.values.last().value(QStringLiteral("type")).toString(), QStringLiteral("document.open"));
    }

    void aLargeFrameGoesInPartsOfWholeLetterGroups()
    {
        Commands commands;
        kodosi::SessionCatalogModel sessions;
        kodosi::CanvasDocuments documents(commands, commands, sessions);
        const auto pipe = documents.open(test::id(1), QStringLiteral("/work/plan.docx"));
        documents.send(pipe, QString(600 * 1024, u'A'));
        QCOMPARE(commands.values.size(), 3);
        const auto first = commands.values.at(1);
        QVERIFY(first.value(QStringLiteral("more")).toBool());
        QCOMPARE(first.value(QStringLiteral("data")).toString().size() % 4, 0);
        QVERIFY(!commands.values.at(2).value(QStringLiteral("more")).toBool());
    }

    void browserSoundSurvivesPartialReadsAndStaysSilentAfterMute()
    {
        using namespace std::chrono_literals;
        kodosi::BrowserSound sound(6);
        const auto now = kodosi::BrowserSound::Clock::now();
        std::array<std::int16_t, 960> packet;
        packet.fill(8);
        QVERIFY(sound.push(packet, now));
        std::array<std::int16_t, 512> out;
        sound.pull(out, now);
        QCOMPARE(out.front(), 0);
        packet.fill(-11);
        QVERIFY(!sound.push(packet, now));
        sound.pull(out, now);
        QCOMPARE(out.back(), 8);
        sound.pull(out, now);
        QCOMPARE(out[447], 8);
        QCOMPARE(out[448], -11);
        sound.pull(out, now);
        QCOMPARE(out.front(), -11);
        sound.pull(out, now);
        QCOMPARE(out[383], -11);
        QCOMPARE(out[384], 0);
        QVERIFY(!sound.idle());
        QVERIFY(sound.idle());
        QVERIFY(sound.push(packet, now));
        sound.pull(out, now + 100ms);
        QVERIFY(std::ranges::all_of(out, [](auto value) { return value == 0; }));
        QVERIFY(!sound.push(packet, now + 110ms));
        sound.mute();
        sound.pull(out, now + 110ms);
        QVERIFY(std::ranges::all_of(out, [](auto value) { return value == 0; }));
        QVERIFY(!sound.push(packet, now + 110ms));
    }

    void movingBrowserPointersLeaveTheWindowAndChooserAlone()
    {
        class View final : public kodosi::BrowserVideo {
        public:
            using BrowserVideo::forget;
            using BrowserVideo::take;
        };
        View video;
        const auto pointer = [](const QString& viewer, int x) {
            return QJsonObject { { QStringLiteral("viewer"), viewer }, { QStringLiteral("x"), x } };
        };
        const auto left = QStringLiteral("left");
        const auto right = QStringLiteral("right");
        const QJsonObject window { { QStringLiteral("width"), 800 },
            { QStringLiteral("chooser"), QJsonObject { { QStringLiteral("id"), QStringLiteral("first") } } } };
        video.take(window);
        QSignalSpy windows(&video, &View::windowChanged);
        QSignalSpy moves(&video, &View::pointersChanged);
        const QJsonObject motion { { QStringLiteral("motion"), QJsonArray { pointer(left, 5), pointer(right, 80) } } };
        video.take(motion);
        video.take(motion);
        video.take({ { QStringLiteral("motion"), QJsonArray { pointer(left, 12) } } });
        QCOMPARE(windows.count(), 0);
        QCOMPARE(moves.count(), 2);
        QCOMPARE(video.window(), window.toVariantMap());
        QCOMPARE(video.pointers(), (QJsonArray { pointer(left, 12), pointer(right, 80) }).toVariantList());
        video.take(window);
        QVERIFY(video.pointers().isEmpty());
        video.take(motion);
        video.forget();
        QVERIFY(video.pointers().isEmpty());
    }

    void aNewControllerImmediatelyEndsLocalZoomControl()
    {
        class View final : public kodosi::ScreenVideo {
        public:
            using ScreenVideo::take;
        };
        View video;
        video.setSize(QSizeF(1600, 1000));
        const auto spectator = screen({ { QStringLiteral("control"), false } });
        video.take(spectator);
        QVERIFY(video.follows());
        video.zoom(2, 600, 120);
        QVERIFY(!video.follows());
        video.take(spectator);
        QVERIFY(video.follows());
        video.take(screen({ { QStringLiteral("control"), true } }));
        QVERIFY(!video.follows());
    }

    void aLongScreenShareCanStillShowNewAndReturningCursors()
    {
        class View final : public kodosi::ScreenVideo {
        public:
            using ScreenVideo::take;
        };
        View video;
        video.setSize(QSizeF(1600, 1000));
        QImage image(16, 16, QImage::Format_ARGB32);
        image.fill(Qt::black);
        QBuffer png;
        QVERIFY(png.open(QIODevice::WriteOnly));
        QVERIFY(image.save(&png, "PNG"));
        const auto bytes = QString::fromLatin1(png.data().toBase64());
        const auto point = [&](int id) {
            const QJsonObject shape { { QStringLiteral("id"), id }, { QStringLiteral("png"), bytes },
                { QStringLiteral("width"), 16 }, { QStringLiteral("height"), 16 } };
            video.take(screen({ { QStringLiteral("shapes"), QJsonArray { shape } },
                { QStringLiteral("pointer"), QJsonObject { { QStringLiteral("shape"), id } } } }));
        };
        for (int id = 1; id <= 300; ++id)
            point(id);
        QVERIFY(!video.computerPointer().isEmpty());
        point(1);
        QVERIFY(!video.computerPointer().isEmpty());
        video.take({ { QStringLiteral("move"), QJsonValue::Null } });
        QVERIFY(video.computerPointer().isEmpty());
        QCOMPARE(video.cursor().shape(), Qt::ArrowCursor);
    }

    void aComputersPointerBecomesACursorAtAWholeScaleWhateverTheComputerSays()
    {
        const auto half = kodosi::cursorPicture(QSizeF(64, 64), QPointF(10.4, 20.6), 1);
        QCOMPARE(half.pixels, QSize(64, 64));
        QCOMPARE(half.scale, 1);
        QCOMPARE(half.hotspot, QPoint(10, 21));
        const auto fractional = kodosi::cursorPicture(QSizeF(24.5, 24.5), QPointF(3, 3), 1.5);
        QCOMPARE(fractional.pixels, QSize(50, 50));
        QCOMPARE(fractional.scale, 2);

        for (const qreal said : { qQNaN(), qInf(), -qInf(), -1.0, 0.0, 0.25, 1e300 }) {
            const auto cursor = kodosi::cursorPicture(QSizeF(said, said), QPointF(said, said), said);
            QVERIFY2(cursor.scale >= 1 && cursor.scale <= 4, qPrintable(QString::number(said)));
            QVERIFY(cursor.pixels.width() >= cursor.scale && cursor.pixels.width() % cursor.scale == 0);
            QVERIFY(cursor.pixels.height() >= cursor.scale && cursor.pixels.height() % cursor.scale == 0);
            QVERIFY(cursor.pixels.width() <= 256 * cursor.scale && cursor.pixels.height() <= 256 * cursor.scale);
            QVERIFY(cursor.hotspot.x() >= 0 && cursor.hotspot.x() < cursor.pixels.width() / cursor.scale);
            QVERIFY(cursor.hotspot.y() >= 0 && cursor.hotspot.y() < cursor.pixels.height() / cursor.scale);
        }
    }

};

QTEST_MAIN(CanvasModelTest)
#include "tst_canvas_model.moc"
