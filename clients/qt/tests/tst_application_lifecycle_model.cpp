#include "app/ApplicationLifecycleModel.hpp"

#include <QSignalSpy>
#include <QTest>

#include <functional>
#include <optional>
#include <utility>

class ApplicationLifecycleModelTest final : public QObject {
    Q_OBJECT

private slots:
    void anOutdatedHostRestartsOnlyWhenItRunsInTheBackground();
    void anOutdatedHostThatComesBackIsRestartedOnlyOnce();
    void aLaunchOfANewerVersionOffersTheRestart();
    void anInstalledUpdateRestartsKodosiByItselfOnlyWhileItUpdatesAutomatically();
};

void ApplicationLifecycleModelTest::anOutdatedHostRestartsOnlyWhenItRunsInTheBackground()
{
    using State = kodosi::ApplicationLifecycleModel::State;
    kodosi::RuntimeBridge runtime;
    auto starts = 0;
    std::optional<kodosi::OutdatedHost> outdated = kodosi::OutdatedHost { .foreground = true, .pid = 7, .terminals = 2 };
    std::function<void(kodosi::HostStop)> stopping;
    kodosi::ApplicationLifecycleModel model(
        runtime,
        [&](kodosi::ApplicationLifecycleModel::Completion completion) {
            ++starts;
            if (outdated) {
                completion(std::unexpected(
                    kodosi::RuntimeFailure { .ffiResult = -1, .message = QStringLiteral("old"), .outdatedHost = outdated }));
            } else {
                completion(kodosi::RuntimeBridge::Result {});
            }
        },
        [](bool) {},
        [&](std::function<void(kodosi::HostStop)> completion) { stopping = std::move(completion); });

    model.beginInitialStart();
    QTRY_COMPARE(model.state(), State::Failed);
    QVERIFY(model.hostOutdated());
    QVERIFY(model.hostForeground());
    QVERIFY(model.errorText().contains(QStringLiteral("process 7")));
    model.restartHost();
    QVERIFY(!stopping);

    outdated->foreground = false;
    model.retry();
    QTRY_COMPARE(starts, 2);
    QCOMPARE(model.state(), State::Failed);
    QCOMPARE(model.hostSessions(), 2);
    model.restartHost();
    QCOMPARE(model.state(), State::Starting);
    QVERIFY(stopping);
    std::exchange(stopping, {})(kodosi::HostStop::Refused);
    QCOMPARE(model.state(), State::Failed);
    QCOMPARE(model.errorText(), QStringLiteral("The earlier Kodosi did not stop."));

    outdated.reset();
    model.restartHost();
    QVERIFY(stopping);
    stopping(kodosi::HostStop::Stopped);
    QCOMPARE(model.state(), State::Ready);
    QVERIFY(!model.hostOutdated());
    QCOMPARE(starts, 3);
}

void ApplicationLifecycleModelTest::anOutdatedHostThatComesBackIsRestartedOnlyOnce()
{
    using State = kodosi::ApplicationLifecycleModel::State;
    kodosi::RuntimeBridge runtime;
    const kodosi::OutdatedHost outdated { .foreground = false, .pid = 7, .terminals = 0 };
    auto starts = 0;
    auto stops = 0;
    kodosi::ApplicationLifecycleModel model(
        runtime,
        [&](kodosi::ApplicationLifecycleModel::Completion completion) {
            ++starts;
            completion(std::unexpected(
                kodosi::RuntimeFailure { .ffiResult = -1, .message = QStringLiteral("old"), .outdatedHost = outdated }));
        },
        [](bool) {},
        [&](std::function<void(kodosi::HostStop)> completion) {
            ++stops;
            completion(kodosi::HostStop::Stopped);
        });

    model.beginInitialStart();
    QTRY_COMPARE(starts, 2);
    QCOMPARE(model.state(), State::Failed);
    QVERIFY(model.hostOutdated());
    QCOMPARE(stops, 1);
}


void ApplicationLifecycleModelTest::aLaunchOfANewerVersionOffersTheRestart()
{
    kodosi::RuntimeBridge runtime;
    kodosi::ApplicationLifecycleModel model(runtime, [](kodosi::ApplicationLifecycleModel::Completion) {}, [](bool) {});
    QSignalSpy offered(&model, &kodosi::ApplicationLifecycleModel::restartOffered);

    model.offerRestart(QStringLiteral("0.2.1"), QStringLiteral("0.2.2"));
    model.offerRestart(QString {}, QStringLiteral("0.2.2"));
    QVERIFY(!model.updateInstalled());
    QCOMPARE(offered.count(), 0);
    model.offerRestart(QStringLiteral("0.2.10"), QStringLiteral("0.2.2"));
    QVERIFY(model.updateInstalled());
    QCOMPARE(offered.count(), 1);
    model.offerRestart(QString {}, QStringLiteral("0.2.2"));
    QCOMPARE(offered.count(), 2);
}

void ApplicationLifecycleModelTest::anInstalledUpdateRestartsKodosiByItselfOnlyWhileItUpdatesAutomatically()
{
    kodosi::RuntimeBridge runtime;
    kodosi::ApplicationLifecycleModel model(runtime, [](kodosi::ApplicationLifecycleModel::Completion) {}, [](bool) {});

    model.setUpdatesAutomatically(false);
    model.setUpdateInstalled();
    model.applyRestart(true, 0);
    QVERIFY(!model.restartRequested());
    model.setUpdatesAutomatically(true);
    QVERIFY(!model.restartRequested());
    model.applyRestart(false, 0);
    model.applyRestart(true, 0);
    QVERIFY(model.restartRequested());
    QVERIFY(model.restartsQuietly());
}

QTEST_GUILESS_MAIN(ApplicationLifecycleModelTest)

#include "tst_application_lifecycle_model.moc"
