#include "app/ApplicationLifecycleModel.hpp"

#include <QCoreApplication>
#include <QJsonObject>
#include <QTimer>
#include <QVersionNumber>

#include <chrono>
#include <utility>

using namespace Qt::StringLiterals;
using namespace std::chrono_literals;

namespace kodosi {

ApplicationLifecycleModel::ApplicationLifecycleModel(RuntimeBridge& runtime)
    : m_runtime(runtime)
{
    connect(&runtime, &RuntimeBridge::hostForegroundChanged, this, &ApplicationLifecycleModel::hostForegroundChanged);
    connect(&runtime, &RuntimeBridge::runningChanged, this, [this](bool running) {
        if (running || m_stopping || m_state == State::Failed)
            return;
        ++m_attempt;
        m_restartQuiet = false;
        setState(State::Failed, tr("Kodosi stopped unexpectedly. Try again."));
    });
    runtime.hear("system.restart"_L1, this, [this](const QJsonObject& event) {
        const auto stops = event["stops"_L1].toInt();
        m_restartQuiet = event["quiet"_L1].toBool();
        if (std::exchange(m_restartStops, stops) != stops)
            emit restartStopsChanged();
        restartIfQuiet();
    });
}

void ApplicationLifecycleModel::setState(State state, const QString& error)
{
    m_state = state;
    m_errorText = error;
    emit stateChanged();
}

void ApplicationLifecycleModel::start()
{
    setState(State::Starting);
    m_runtime.startAsync([this, attempt = ++m_attempt](const RuntimeBridge::Started& result) {
        if (attempt == m_attempt)
            finishStart(result);
    });
}

void ApplicationLifecycleModel::finishStart(const RuntimeBridge::Started& result)
{
    const bool foreground = hostForeground();
    m_outdatedHost = result ? std::nullopt : result.error().outdatedHost;
    if (hostForeground() != foreground)
        emit hostForegroundChanged();
    if (result) {
        setState(State::Ready);
        restartIfQuiet();
        return;
    }
    m_outdatedHostBusy = m_outdatedHostBusy && hostSessions() == 0;
    auto reason = m_outdatedHost ? describe(*m_outdatedHost) : result.error().message;
    if (m_outdatedHostBusy)
        reason += u'\n' + tr("The earlier Kodosi did not stop.");
    setState(State::Failed, reason);
    if (m_outdatedHost && !m_outdatedHost->foreground && m_outdatedHost->terminals == 0 && !std::exchange(m_outdatedHostRestarted, true))
        restartHost();
}

void ApplicationLifecycleModel::retry()
{
    if (m_state == State::Failed && !m_stopping)
        start();
}

void ApplicationLifecycleModel::stop()
{
    if (std::exchange(m_stopping, true))
        return;
    ++m_attempt;
    if (restartsQuietly())
        m_runtime.stop(); // The live host link already committed this update.
    else
        m_runtime.quit(restartRequested() && m_updateInstalled);
}

void ApplicationLifecycleModel::saveWriting(std::function<void()> then)
{
    auto* patience = new QTimer(this);
    patience->setSingleShot(true);
    connect(patience, &QTimer::timeout, this, [patience, then = std::move(then)] {
        patience->deleteLater();
        then();
    });
    connect(this, &ApplicationLifecycleModel::writingChanged, patience, [this, patience] {
        if (m_writing == 0)
            patience->start(0s);
    });
    emit finishing();
    patience->start(m_writing == 0 ? 0s : 2s);
}

void ApplicationLifecycleModel::quit()
{
    saveWriting([] { QCoreApplication::quit(); });
}

void ApplicationLifecycleModel::restartHost()
{
    if (m_state != State::Failed || !m_outdatedHost || m_outdatedHost->foreground || m_stopping)
        return;
    // Only the person ends its sessions, or a host that refused before.
    const bool force = std::exchange(m_outdatedHostBusy, false) || m_outdatedHost->terminals > 0;
    setState(State::Starting);
    m_runtime.stopHostAsync(force ? StopPolicy::Force : StopPolicy::IfEmpty, [this, attempt = ++m_attempt](HostStop result) {
        if (attempt == m_attempt)
            finishHostStop(result);
    });
}

void ApplicationLifecycleModel::finishHostStop(HostStop result)
{
    // Another start says what the host runs now, if a session opened since the last one.
    m_outdatedHostBusy = result == HostStop::Refused && hostSessions() == 0;
    if (result == HostStop::Stopped || m_outdatedHostBusy)
        start();
    else
        setState(State::Failed,
            result == HostStop::Refused ? tr("The earlier Kodosi did not stop.") : tr("Kodosi could not reach the earlier Kodosi."));
}

void ApplicationLifecycleModel::setUpdateInstalled(bool installed)
{
    if (std::exchange(m_updateInstalled, installed) == installed)
        return;
    emit updateInstalledChanged();
    restartIfQuiet();
}

void ApplicationLifecycleModel::setUpdatesAutomatically(bool automatic)
{
    m_updatesAutomatically = automatic;
    restartIfQuiet();
}

void ApplicationLifecycleModel::restartIfQuiet()
{
    if (m_updatesAutomatically && m_restartQuiet && m_state == State::Ready && m_locallyQuiet && m_locallyQuiet())
        requestRestart(true);
}

void ApplicationLifecycleModel::offerRestart(const QString& launched, const QString& running)
{
    if (QVersionNumber::fromString(launched) > QVersionNumber::fromString(running))
        setUpdateInstalled(!m_updateCheck || m_updateCheck());
    if (m_updateInstalled)
        emit restartOffered();
}

void ApplicationLifecycleModel::requestRestart(bool quiet)
{
    if (m_restart != Restart::Idle || m_stopping || !m_updateInstalled)
        return;
    if (m_updateCheck && !m_updateCheck())
        return setUpdateInstalled(false);
    if (!quiet) {
        m_restart = Restart::Manual;
        return quit();
    }
    m_restart = Restart::Checking;
    saveWriting([this] {
        // The pages took a moment to write. The person may have come back, or turned automatic updates off.
        if (m_stopping || !m_updatesAutomatically || !m_locallyQuiet()) {
            m_restart = Restart::Idle;
            return;
        }
        m_runtime.stopHostAsync(StopPolicy::QuietUpdate, [this](HostStop result) {
            if (m_stopping)
                return;
            m_restart = result == HostStop::Stopped ? Restart::Quiet : Restart::Idle;
            if (restartsQuietly())
                QCoreApplication::exit();
        });
    });
}

QString ApplicationLifecycleModel::describe(const OutdatedHost& host)
{
    if (host.foreground)
        return tr("The `kodosi host` command (process %1) runs the earlier version. "
                  "Stop it in its terminal and start it again.")
            .arg(host.pid);
    return tr("The earlier version of Kodosi still runs %n sessions in the background. "
              "Restart it to use the update. Its sessions end.",
        nullptr, static_cast<int>(host.terminals));
}

}
