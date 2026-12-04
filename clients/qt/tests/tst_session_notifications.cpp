#include "platform/SessionNotifications.hpp"

#include <QByteArray>
#include <QJsonArray>
#include <QJsonDocument>
#include "SessionFixture.hpp"
#include <QtTest/QTest>

class FakeNotificationDriver final
    : public kodosi::DesktopNotificationDriver {
public:
    using DesktopNotificationDriver::DesktopNotificationDriver;

    QVector<kodosi::DesktopNotification> posted;
    QVector<QString> withdrawn;

    void post(const kodosi::DesktopNotification& notification) override
    {
        posted.push_back(notification);
    }

    void withdraw(const QString& key) override
    {
        withdrawn.push_back(key);
    }
};

class SessionNotificationsTest final : public QObject {
    Q_OBJECT

private slots:
    void ignoresRemoteOrStaleProgramNotifications();
};

namespace {

QJsonObject marked(QJsonObject entry)
{
    entry.insert(QStringLiteral("attention"), true);
    return entry;
}

QJsonObject programNotification(const QString& incarnation, const QString& body)
{
    return { { QStringLiteral("type"), QStringLiteral("term.notification") },
        { QStringLiteral("sessionId"), test::id(1) }, { QStringLiteral("runtimeIncarnationId"), incarnation },
        { QStringLiteral("title"), QStringLiteral("Build") }, { QStringLiteral("body"), body },
        { QStringLiteral("cue"), QStringLiteral("list") } };
}

struct Fixture {
    kodosi::SessionCatalogModel sessions;
    FakeNotificationDriver driver;
    kodosi::SessionNotifications notifications { sessions, driver };
};

}

void SessionNotificationsTest::ignoresRemoteOrStaleProgramNotifications()
{
    Fixture fixture;
    fixture.sessions.apply(test::snapshot({ marked(test::session(1, true)) }));
    fixture.notifications.apply(programNotification(test::id(101), QStringLiteral("Remote")));
    QVERIFY(fixture.driver.posted.isEmpty());

    fixture.sessions.apply(test::snapshot({ marked(test::session(1)) }));
    fixture.notifications.apply(programNotification(QStringLiteral("stale"), QStringLiteral("Old")));
    QVERIFY(fixture.driver.posted.isEmpty());
    fixture.notifications.apply(programNotification(test::id(101), QStringLiteral("Current")));
    QCOMPARE(fixture.driver.posted.size(), 1);

    auto restarted = marked(test::session(1));
    restarted.insert(QStringLiteral("incarnationId"), test::id(102));
    fixture.sessions.apply(test::snapshot({ restarted }));
    QCOMPARE(fixture.driver.withdrawn, QVector<QString> { fixture.driver.posted.constFirst().key });
}

QTEST_GUILESS_MAIN(SessionNotificationsTest)

#include "tst_session_notifications.moc"
