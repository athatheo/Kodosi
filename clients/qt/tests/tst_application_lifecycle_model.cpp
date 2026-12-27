#include "app/ApplicationLifecycleModel.hpp"

#include <QTest>

#include <optional>
#include <utility>
#include <vector>

using namespace Qt::StringLiterals;
using kodosi::HostStop;
using kodosi::StopPolicy;
using State = kodosi::ApplicationLifecycleModel::State;

namespace {
class Runtime final : public kodosi::RuntimeBridge {
public:
    /// What the start meets.
    std::optional<kodosi::OutdatedHost> outdated;
    std::vector<StopPolicy> asked;
    std::function<void(HostStop)> stopped;

    void startAsync(std::function<void(Started)> completion) override
    {
        completion(outdated ? Started(std::unexpected(kodosi::StartFailure { .message = u"old"_s, .outdatedHost = outdated })) : Started());
    }
    void stop() noexcept override {}
    void quit(bool) noexcept override { QFAIL("no host was to stop"); }
    void stopHostAsync(StopPolicy policy, std::function<void(HostStop)> completion) override
    {
        asked.push_back(policy);
        stopped = std::move(completion);
    }
    void answer(HostStop result) { std::exchange(stopped, {})(result); }
};

struct Fixture {
    Runtime runtime;
    kodosi::ApplicationLifecycleModel model { runtime };
};
}

class ApplicationLifecycleModelTest final : public QObject {
    Q_OBJECT

private slots:
    void anEarlierHostWithWorkStopsOnlyWhenThePersonAsksForIt()
    {
        Fixture f;
        f.runtime.outdated = kodosi::OutdatedHost { .foreground = true, .pid = 7, .terminals = 2 };
        f.model.start();
        QCOMPARE(f.model.state(), State::Failed);
        f.model.restartHost();
        QVERIFY(f.runtime.asked.empty());

        f.runtime.outdated->foreground = false;
        f.model.retry();
        QVERIFY(f.model.state() == State::Failed && !f.model.hostForeground());
        QVERIFY(f.runtime.asked.empty());
        f.model.restartHost();
        QVERIFY(f.runtime.asked == std::vector { StopPolicy::Force });
        f.runtime.answer(HostStop::Refused);
        QCOMPARE(f.model.state(), State::Failed);

        // One without sessions stops by itself, once. When it refuses, it still does something for the person.
        Fixture idle;
        idle.runtime.outdated = kodosi::OutdatedHost { .foreground = false, .pid = 7, .terminals = 0 };
        idle.model.start();
        idle.runtime.answer(HostStop::Refused);
        QCOMPARE(idle.model.state(), State::Failed);
        QVERIFY(idle.runtime.asked == std::vector { StopPolicy::IfEmpty });
        idle.model.restartHost();
        QVERIFY(idle.runtime.asked == (std::vector { StopPolicy::IfEmpty, StopPolicy::Force }));
    }

    void anUpdateRestartsTheAppOnlyWhenNothingStopsAndNobodyIsHere()
    {
        Fixture f;
        bool quiet = false;
        f.model.setQuietRestartCheck([&] { return quiet; });
        f.model.start();
        QCOMPARE(f.model.state(), State::Ready);
        const auto hear = [&](bool restful) {
            f.runtime.receive({ { u"type"_s, u"system.restart"_s }, { u"accountEpoch"_s, 0 }, { u"quiet"_s, restful }, { u"stops"_s, 0 } });
        };
        const auto asked = [&] {
            QCoreApplication::processEvents();
            return f.runtime.asked;
        };
        // A page still saves what the person typed before they left.
        connect(&f.model, &kodosi::ApplicationLifecycleModel::finishing, this, [&] { f.model.setProperty("writing", 1); });
        f.model.setUpdateInstalled(true);
        hear(true);
        quiet = true;
        hear(false);
        f.model.setUpdatesAutomatically(false);
        hear(true);
        QVERIFY(asked().empty() && f.model.property("writing") == 0 && !f.model.restartRequested());
        f.model.setUpdatesAutomatically(true);
        QVERIFY(asked().empty());
        // Code can report a draft while the other pages are still finishing.
        f.model.setUpdatesAutomatically(false);
        f.model.setProperty("writing", 0);
        QVERIFY(asked().empty());
        f.model.setUpdatesAutomatically(true);
        f.model.setProperty("writing", 0);
        QVERIFY(asked() == std::vector { StopPolicy::QuietUpdate });
        f.runtime.answer(HostStop::Refused);
        QVERIFY(!f.model.restartRequested());
        hear(true);
        f.model.setProperty("writing", 0);
        QCOMPARE(asked().size(), 2);
        // Even a late edit, while waiting for the host, keeps the app open.
        f.model.setUpdatesAutomatically(false);
        f.runtime.answer(HostStop::Stopped);
        QVERIFY(!f.model.restartRequested());
        f.model.setUpdatesAutomatically(true);
        f.model.setProperty("writing", 0);
        QCOMPARE(asked().size(), 3);
        f.runtime.answer(HostStop::Stopped);
        QVERIFY(f.model.restartsQuietly());
        f.model.stop();
    }
};

QTEST_GUILESS_MAIN(ApplicationLifecycleModelTest)
#include "tst_application_lifecycle_model.moc"
