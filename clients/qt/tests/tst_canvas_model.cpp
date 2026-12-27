#include "SessionFixture.hpp"
#include "canvas/BrowserSurface.hpp"
#include "canvas/ScreenVideo.hpp"
#include "presentation/Link.hpp"
#include "presentation/Pipes.hpp"
#include "presentation/agents/AgentPictures.hpp"
#include "presentation/canvas/CanvasFiles.hpp"
#include "presentation/canvas/CanvasModel.hpp"
#include "presentation/settings/BrowserSettingsModel.hpp"

#include <kodosi_runtime.h>

#include <QFile>
#include <QImage>
#include <QJSEngine>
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

using namespace Qt::StringLiterals;

namespace {
const auto plan = u"/work/plan.html"_s;

class Commands final : public test::Commands {
public:
    /// Answers the newest open pipe, and gives its connection.
    QString answerOpen()
    {
        const auto open = last(u"pipe.open"_s);
        const auto connection = open["pipe"_L1].toString();
        answer(open);
        say(u"pipe.opened"_s, { { u"pipe"_s, connection } });
        return connection;
    }
    /// The last message of a type that the app wrote into a pipe.
    QJsonObject told(const QString& type) const
    {
        QJsonObject newest;
        for (const auto& frame : frames) {
            const auto message = QJsonDocument::fromJson(frame.second.mid(1)).object();
            if (message["type"_L1] == type)
                newest = message;
        }
        return newest;
    }
};

/// A script that keeps what it is given.
struct Script {
    QJSEngine engine;
    QJSValue calls = engine.newArray();
    QJSValue function = engine.evaluate(u"(calls) => (...given) => calls.push(given)"_s).call({ calls });

    QVariantList given(int call) const { return calls.property(static_cast<quint32>(call)).toVariant().toList(); }
    int count() const { return calls.property(u"length"_s).toInt(); }
};

struct Fixture {
    Commands commands;
    kodosi::SessionCatalogModel sessions { commands };
    kodosi::Links links;
    kodosi::CanvasModel canvas { commands, sessions, links };
    kodosi::CanvasFiles files { commands, sessions };
    kodosi::Pipes pipes { commands, commands, sessions };

    void show(int revision)
    {
        commands.list({ test::session(1, false,
            { { u"canvas"_s, QJsonObject { { u"items"_s, QJsonArray { QJsonObject { { u"key"_s, plan }, { u"name"_s, u"plan.html"_s },
                                               { u"kind"_s, u"page"_s }, { u"revision"_s, revision }, { u"changed"_s, 3 } } } } } } }) });
    }
    void answerPart(qsizetype total, const QByteArray& data)
    {
        commands.answer(commands.last(u"canvas.request"_s),
            { { u"answer"_s, QJsonObject { { u"answer"_s, u"part"_s }, { u"total"_s, total }, { u"data"_s, QString::fromLatin1(data.toBase64()) } } } });
    }
};

class Decoder final : public kodosi::VideoSink {
public:
    bool take(const Frame&) noexcept override { return true; }
    void detail(const Patch&) noexcept override { }
    void hand(QByteArrayView) noexcept override { }
    void stale(bool) noexcept override { }
    void sound(std::uint32_t, std::span<const std::int16_t>) noexcept override { }
};
}

class CanvasModelTest final : public QObject {
    Q_OBJECT
private slots:
#ifdef Q_OS_LINUX
    void aBrowserSurfaceOpensOnlyAtItsRevisionAndEveryMissedPaintReadsItWhole()
    {
        const int fd = memfd_create("browser-test", MFD_CLOEXEC | MFD_ALLOW_SEALING);
        QVERIFY(fd >= 0);
        const auto cleanup = qScopeGuard([fd] { close(fd); });
        quint32 data[] = { 0x3347424b, 0x00040001, 19, 2, 0x40000, 0x30002,
            0xff111111, 0xff222222, 0xff333333, 0xff444444, 0xff111111, 0xff222222, 0xff555555, 0xff444444 };
        const auto paint = [&] { return pwrite(fd, data, sizeof(data), 0) == static_cast<ssize_t>(sizeof(data)); };
        QVERIFY(paint());
        QCOMPARE(fcntl(fd, F_ADD_SEALS, F_SEAL_SHRINK | F_SEAL_GROW | F_SEAL_SEAL), 0);
        QVERIFY(!kodosi::BrowserSurface::open(getpid(), fd, 18));
        auto surface = kodosi::BrowserSurface::open(getpid(), fd, 19);
        QVERIFY(surface);
        QImage image;
        QCOMPARE(surface->read(image), QRect(0, 0, 1, 4));
        QVERIFY(surface->read(image).isEmpty());
        data[3] = 3;
        QVERIFY(paint());
        QCOMPARE(surface->read(image), QRect(0, 2, 1, 1));
        QCOMPARE(image.pixel(0, 2), QRgb(0xff555555));
        data[3] = 5;
        data[10] = 0xff667788;
        QVERIFY(paint());
        QCOMPARE(surface->read(image), QRect(0, 0, 1, 4));
        QCOMPARE(image.pixel(0, 0), QRgb(0xff667788));
    }
#endif

    void aCodeDraftSurvivesItsPageButCannotLeaveItsSessionOrComputer()
    {
        Fixture f;
        const auto id = test::id(1);
        const auto run = test::id(101);
        const QVariantMap draft { { u"root"_s, u"/repo"_s }, { u"path"_s, u"main.cpp"_s }, { u"version"_s, u"base"_s },
            { u"text"_s, u"int main() {}"_s } };
        const auto onComputer = [&](int computer, int instance = 101) {
            f.commands.list({ test::session(1, true,
                                  { { u"hostDeviceId"_s, test::id(computer) }, { u"ownerUserId"_s, test::id(99) },
                                      { u"incarnationId"_s, test::id(instance) } }),
                test::session(2) });
        };
        onComputer(7);
        f.canvas.setCodeEnabled(true);
        f.canvas.show(id, u"code"_s);
        QVERIFY(f.canvas.showsSomething(id));
        f.canvas.visitedCode(id, run,
            { { u"root"_s, u"/repo"_s }, { u"path"_s, u"later.cpp"_s }, { u"kind"_s, u"file"_s } }, 12);
        QVERIFY(f.canvas.keepCodeDraft(id, run, draft));
        QCOMPARE(f.commands.last(u"codeDraft.save"_s)["draft"_L1]["text"_L1].toString(), u"int main() {}"_s);
        f.canvas.closeCanvas(id);
        QCOMPARE(f.canvas.codeDrafts(), QStringList { id });
        QVERIFY(!f.canvas.keepCodeDraft(id, test::id(102), {}));
        const auto restored = f.canvas.codeState(id);
        QCOMPARE(restored.value(u"draft"_s).toMap(), draft);
        QCOMPARE(restored.value(u"acceptedAt"_s).toDouble(), 12.);
        QCOMPARE(restored.value(u"route"_s).toMap().value(u"path"_s).toString(), u"later.cpp"_s);
        QVERIFY(f.canvas.codeState(test::id(2)).isEmpty());
        QVERIFY(f.canvas.keepCodeDraft(id, run, {}));
        QVERIFY(f.canvas.codeDrafts().isEmpty());
        QVERIFY(f.canvas.keepCodeDraft(id, run, draft));
        onComputer(7, 103);
        QVERIFY(!f.canvas.keepCodeDraft(id, run, {}));
        QCOMPARE(f.canvas.codeState(id).value(u"draft"_s).toMap(), draft);
        onComputer(8, 103);
        QVERIFY(f.canvas.codeState(id).isEmpty());
        QVERIFY(f.canvas.codeDrafts().isEmpty());
        f.canvas.reset();
        onComputer(7);
        QVERIFY(f.canvas.codeState(id).isEmpty());
    }

    void turningCodeOffDiscardsEveryDraftAndTellsTheRuntime()
    {
        Fixture f;
        const auto id = test::id(1);
        const auto run = test::id(101);
        const QVariantMap draft { { u"root"_s, u"/repo"_s }, { u"path"_s, u"main.cpp"_s }, { u"version"_s, u"base"_s },
            { u"text"_s, u"int main() {}"_s } };
        f.commands.say(u"sessions.snapshot"_s,
            { { u"sessions"_s, QJsonArray { test::session(1, true, { { u"incarnationId"_s, run } }) } }, { u"complete"_s, true } });
        f.canvas.setCodeEnabled(true);
        QCOMPARE(f.commands.last(u"code.show"_s)["enabled"_L1].toBool(), true);
        f.canvas.show(id, u"code"_s);
        QVERIFY(f.canvas.keepCodeDraft(id, run, draft));
        QVERIFY(f.canvas.hasLoadedDrafts());
        f.canvas.setCodeEnabled(false);
        QCOMPARE(f.commands.last(u"code.show"_s)["enabled"_L1].toBool(), false);
        QVERIFY(f.canvas.codeDrafts().isEmpty());
        QVERIFY(!f.canvas.hasLoadedDrafts());
        QVERIFY(!f.canvas.keepCodeDraft(id, run, draft));
        f.canvas.setCodeEnabled(true);
        QVERIFY(f.canvas.codeState(id).value(u"draft"_s).toMap().isEmpty());
    }

    void aPageGetsTheFilesOfItsOwnQuestionInTheirOrderOrNone()
    {
        Fixture f;
        QSignalSpy given(&f.canvas, &kodosi::CanvasModel::filesGiven);
        const auto a = QUrl::fromLocalFile(u"/tmp/a.txt"_s);
        const auto b = QUrl::fromLocalFile(u"/tmp/b.txt"_s);
        const auto finish = [&](qsizetype i, const QString& key) {
            f.commands.answer(f.commands.values.at(i), { { u"answer"_s, QJsonObject { { u"key"_s, key } } } });
        };
        f.canvas.giveFiles(test::id(1), u"first"_s, { a, b });
        f.canvas.giveFiles(test::id(1), u"next"_s, { b });
        finish(1, u"two"_s);
        finish(2, u"other"_s);
        finish(0, u"one"_s);
        f.canvas.giveFiles(test::id(1), u"last"_s, { a, b });
        finish(3, u"ok"_s);
        f.commands.refuse(f.commands.values.at(4), u"Too large"_s);
        QCOMPARE(given.size(), 3);
        QCOMPARE(given.at(0).at(1).toString(), u"next"_s);
        QCOMPARE(given.at(0).at(2).toStringList(), QStringList { u"other"_s });
        QCOMPARE(given.at(1).at(1).toString(), u"first"_s);
        QCOMPARE(given.at(1).at(2).toStringList(), (QStringList { u"one"_s, u"two"_s }));
        QVERIFY(given.at(2).at(2).toStringList().isEmpty());
    }

    void signInsAreCopiedForASiteOrAfterAnExplicitChoiceOfAllSites()
    {
        Commands commands;
        kodosi::BrowserSettingsModel model(commands);
        const auto copy = u"browser.copy"_s;
        model.copySignIns(u"Firefox"_s, u"  "_s, false);
        QCOMPARE(commands.count(copy), 0);
        model.copySignIns(u"Firefox"_s, u"example.com"_s, false);
        QCOMPARE(commands.last(copy)["scope"_L1]["site"_L1].toString(), u"example.com"_s);
        commands.answer(commands.last(copy));
        model.copySignIns(u"Firefox"_s, {}, true);
        QCOMPARE(commands.last(copy)["scope"_L1].toString(), u"all"_s);
    }

    void aFileIsReadInPartsOfOneRevision()
    {
        Fixture f;
        QSignalSpy loaded(&f.files, &kodosi::CanvasFiles::loaded);
        f.show(1);
        QVERIFY(!f.files.load(test::id(1), plan));
        f.commands.answer(f.commands.values.last(),
            { { u"answer"_s, QJsonObject { { u"answer"_s, u"stale"_s }, { u"revision"_s, 2 } } } });
        QCOMPARE(f.commands.values.last()["request"_L1]["revision"_L1].toInt(), 2);
        f.answerPart(9, "<p>Pl");
        QCOMPARE(f.commands.values.last()["request"_L1]["offset"_L1].toInt(), 5);
        f.answerPart(9, "an</");
        QCOMPARE(loaded.size(), 1);
        const auto page = f.files.published(QUrl(f.files.pageAddress(test::id(1), plan)));
        QCOMPARE(page.value_or(std::pair<QByteArray, QByteArray> {}).second, "<p>Plan</"_ba);
    }

    void aPictureOfTheBrowserComesWholeWhileTheSessionsChange()
    {
        Fixture f;
        Script done;
        const auto picture = kodosi::pngBytes(QImage(64, 40, QImage::Format_RGB32));
        const auto list = [&f] {
            f.commands.list({ test::session(1, false, { { u"canvas"_s, QJsonObject { { u"browser"_s, QJsonObject { { u"state"_s, u"awake"_s } } } } } }) });
        };
        list();
        f.files.takeStill(test::id(1), u"browser"_s, done.function);
        const auto asked = f.commands.last(u"canvas.request"_s)["request"_L1].toObject();
        QCOMPARE(asked["key"_L1].toString(), u"browser"_s);
        list();
        f.answerPart(picture.size(), picture.first(8));
        const auto next = f.commands.last(u"canvas.request"_s)["request"_L1].toObject();
        QCOMPARE(next["offset"_L1].toInt(), 8);
        QCOMPARE(next["revision"_L1], asked["revision"_L1]);
        list();
        f.answerPart(picture.size(), picture.sliced(8));
        list();
        QTRY_COMPARE(done.count(), 1);
        QCOMPARE(done.given(0), (QVariantList { u"image/png"_s, QString::fromLatin1(picture.toBase64()), 64, 40 }));
        f.files.takeStill(test::id(1), u"browser"_s, done.function);
        f.commands.refuse(f.commands.last(u"canvas.request"_s), u"The browser is busy"_s);
        QVERIFY(done.given(1).isEmpty());
    }

    void marksGoToTheRunThatTheyWereDrawnInAndLeaveNoFile()
    {
        Fixture f;
        Script done;
        f.commands.list({ test::session(1, false, { { u"incarnationId"_s, u"later"_s } }) });
        const auto picture = QString::fromLatin1(kodosi::pngBytes(QImage(64, 40, QImage::Format_RGB32)).toBase64());
        const QVariantMap question { { u"text"_s, u"Make this red"_s }, { u"pictures"_s, QStringList { picture } },
            { u"strokes"_s, QVariantList { 9007199254740991. } }, { u"sheet"_s, u"first"_s } };
        f.canvas.mark(test::id(1), u"then"_s, plan, question, done.function);
        QTRY_COMPARE(f.commands.count(u"canvas.mark"_s), 1);
        const auto given = f.commands.last(u"canvas.mark"_s);
        const auto file = given["pictures"_L1][0].toString();
        QCOMPARE(QImage(file).size(), QSize(64, 40));
        QCOMPARE(given["strokes"_L1][0].toInteger(), 9007199254740991);
        QCOMPARE(given["sheet"_L1].toString(), u"first"_s);
        QCOMPARE(given["sessionId"_L1].toString(), test::id(1));
        QCOMPARE(given["expectedRuntimeIncarnationId"_L1].toString(), u"then"_s);
        QCOMPARE(given["key"_L1].toString(), plan);
        QCOMPARE(given["text"_L1].toString(), u"Make this red"_s);
        f.commands.refuse(given, u"It runs no more"_s);
        QCOMPARE(done.given(0), QVariantList { false });
        QTRY_VERIFY(!QFile::exists(file));
    }

    void aLinkOnTheCanvasOfAnotherComputerOpensNoAddressOfThatComputerHere()
    {
        Fixture f;
        f.commands.list({ test::session(1, true, { { u"hostLabel"_s, u"studio"_s } }) });
        QSignalSpy refused(&f.links, &kodosi::Links::refused);
        QSignalSpy asked(&f.links, &kodosi::Links::asked);
        f.canvas.followPage(test::id(1), QUrl(u"http://localhost:3000/"_s));
        QVERIFY(refused.takeFirst().at(1).toString().contains(u"studio"_s));
        f.canvas.followPage(test::id(1), QUrl(u"vscode://file/home/ana/main.rs"_s));
        QCOMPARE(asked.size(), 1);
        QVERIFY(f.commands.values.isEmpty());

        QSignalSpy shown(&f.canvas, &kodosi::CanvasModel::fileShown);
        f.canvas.followPage(test::id(1), QUrl(u"file:///home/ana/plan.md"_s));
        const auto asks = f.commands.last(u"canvas.request"_s);
        QCOMPARE(asks["request"_L1]["link"_L1].toString(), u"file:///home/ana/plan.md"_s);
        f.commands.answer(asks, { { u"answer"_s, QJsonObject { { u"answer"_s, u"shown"_s }, { u"key"_s, u"/home/ana/plan.md"_s } } } });
        QCOMPARE(shown.size(), 1);
        QVERIFY(refused.isEmpty());
    }

    void aDocumentHearsAndSpeaksThroughItsNewestConnectionOnly()
    {
        Fixture f;
        QSignalSpy received(&f.pipes, &kodosi::Pipes::received);
        QSignalSpy closed(&f.pipes, &kodosi::Pipes::closed);
        const auto pipe = f.pipes.open(test::id(1), u"/work/plan.docx"_s);
        const auto opening = f.commands.last(u"pipe.open"_s);
        const auto first = f.commands.answerOpen();
        emit f.commands.frameCame(first, "Hello");
        QCOMPARE(received.takeFirst().at(1).toString(), QString::fromLatin1("Hello"_ba.toBase64()));

        f.pipes.renewPipes();
        QCOMPARE(f.commands.values.at(f.commands.values.size() - 2)["type"_L1].toString(), u"pipe.close"_s);
        f.pipes.send(pipe, QString::fromLatin1("too early"_ba.toBase64()));
        QVERIFY(f.commands.frames.isEmpty());
        const auto second = f.commands.answerOpen();
        emit f.commands.frameCame(first, "late");
        f.commands.say(u"pipe.closed"_s, { { u"pipe"_s, first } });
        f.commands.refuse(opening, u"Gone"_s);
        QVERIFY(received.isEmpty() && closed.isEmpty());
        emit f.commands.frameCame(second, "again");
        QCOMPARE(received.takeFirst().at(1).toString(), QString::fromLatin1("again"_ba.toBase64()));
        f.pipes.send(pipe, QString::fromLatin1("typed"_ba.toBase64()));
        QCOMPARE(f.commands.frames.takeLast(), std::pair(second, "typed"_ba));
    }

    void aDecoderIsWatchedOnTheConnectionThatTheRuntimeOpened()
    {
        Fixture f;
        const auto decoder = std::make_shared<Decoder>();
        const auto pipe = f.pipes.openVideo(test::id(1), u"screen"_s, decoder);
        const auto opening = f.commands.last(u"pipe.open"_s);
        f.pipes.renew(pipe);
        f.commands.answer(opening);
        QVERIFY(f.commands.watched.isEmpty());
        const auto connection = f.commands.answerOpen();
        QVERIFY(f.commands.watched.value(connection) == decoder);
        f.commands.code = KODOSI_FFI_BUSY;
        f.pipes.sendFrame(pipe, "move", true);
        f.commands.code = KODOSI_FFI_OK;
        f.pipes.sendFrame(pipe, "release");
        QCOMPARE(f.commands.frames.takeLast().first, connection);
        f.pipes.close(pipe);
        QVERIFY(f.commands.watched.isEmpty());
    }

    void aScreenIsWatchedWhileItIsSharedAndControlledOnlyWithControl()
    {
        Fixture f;
        kodosi::ScreenVideo video;
        video.setSize(QSizeF(800, 500));
        video.setPipes(&f.pipes);
        video.setSessionId(test::id(1));
        video.setActive(true);
        const auto pipe = f.commands.answerOpen();
        f.commands.watched.value(pipe)->hand(
            QJsonDocument(QJsonObject { { u"source"_s, QJsonObject { { u"kind"_s, u"display"_s }, { u"id"_s, 1 } } }, { u"width"_s, 1600 },
                              { u"height"_s, 1000 }, { u"control"_s, false },
                              { u"access"_s, QJsonObject { { u"screen"_s, true }, { u"input"_s, true } } } })
                .toJson());
        QTRY_VERIFY(!video.property("source").toMap().isEmpty());
        video.pointer(u"press"_s, 600, 120, Qt::LeftButton, 0);
        video.key(Qt::Key_A, u"a"_s, 0, true);
        QVERIFY(f.commands.told(u"input"_s).isEmpty());

        video.setShared(false);
        QVERIFY(f.commands.watched.isEmpty());
        QCOMPARE(f.commands.values.last()["type"_L1].toString(), u"pipe.close"_s);
        const auto opens = f.commands.count(u"pipe.open"_s);
        video.setActive(false);
        video.setActive(true);
        video.retry();
        QCOMPARE(f.commands.count(u"pipe.open"_s), opens);
        video.setShared(true);
        QCOMPARE(f.commands.count(u"pipe.open"_s), opens + 1);
    }

    void aPointerOfAnotherComputerNeverMakesAPictureWithoutBounds()
    {
        for (const qreal said : { qQNaN(), qInf(), -qInf(), -1.0, 0.0, 0.25, 1e300 }) {
            const auto cursor = kodosi::cursorPicture(QSizeF(said, said), QPointF(said, said), said);
            QVERIFY2(cursor.scale >= 1 && cursor.scale <= 4, qPrintable(QString::number(said)));
            const auto shown = cursor.pixels / cursor.scale;
            QVERIFY(shown.width() >= 1 && shown.width() <= 256 && shown.height() >= 1 && shown.height() <= 256);
            QVERIFY(QRect(QPoint(), shown).contains(cursor.hotspot));
        }
    }
};

QTEST_MAIN(CanvasModelTest)
#include "tst_canvas_model.moc"
