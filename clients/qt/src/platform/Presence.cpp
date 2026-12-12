#include "platform/Presence.hpp"

#include "runtime/RuntimeBridge.hpp"

#include <QCoreApplication>
#include <QEvent>
#include <QJsonDocument>
#include <QUuid>

#include <utility>

Q_LOGGING_CATEGORY(kodosiPresence, "kodosi.presence")

namespace kodosi {
namespace {

QString name(const Presence presence)
{
    switch (presence) {
    case Presence::Kodosi:
        return QStringLiteral("kodosi");
    case Presence::Here:
        return QStringLiteral("here");
    case Presence::Idle:
        return QStringLiteral("idle");
    case Presence::Away:
        return QStringLiteral("away");
    }
    return QStringLiteral("away");
}

}

PresenceDecision decidePresence(const PresenceFacts& facts, const std::chrono::milliseconds awayTime)
{
    if (facts.away)
        return { .state = Presence::Away, .next = std::nullopt };
    // The desktop can deliver its idle notification before the input that
    // ended it. Direct input in the active window takes precedence.
    if (facts.active && facts.kodosiInputAge < awayTime)
        return { .state = Presence::Kodosi, .next = awayTime - facts.kodosiInputAge };
    if (facts.system) {
        const auto state = facts.system->quiet ? Presence::Idle : facts.active ? Presence::Kodosi : Presence::Here;
        return { .state = state, .next = facts.system->readAgainIn };
    }
    return { .state = Presence::Idle, .next = std::nullopt };
}

PresenceReporter::PresenceReporter(CommandDispatcher& commands, PresenceSource& source, QObject* parent)
    : QObject(parent)
    , m_commands(commands)
    , m_source(source)
{
    m_next.setSingleShot(true);
    connect(&m_next, &QTimer::timeout, this, &PresenceReporter::decide);
    connect(&m_source, &PresenceSource::changed, this, &PresenceReporter::decide);
    m_kodosiInput.start();
    QCoreApplication::instance()->installEventFilter(this);
}

void PresenceReporter::apply(const QJsonObject& event)
{
    if (event.value(QStringLiteral("type")).toString() != QStringLiteral("system.ready"))
        return;
    const auto seconds = event.value(QStringLiteral("awaySeconds")).toInteger();
    disconnected();
    if (seconds > 0) {
        m_awayTime = std::chrono::seconds(seconds);
        m_source.setAwayTime(*m_awayTime);
    }
    decide();
}

void PresenceReporter::setActive(const bool active)
{
    if (std::exchange(m_active, active) != active)
        decide();
}

bool PresenceReporter::eventFilter(QObject* watched, QEvent* event)
{
    switch (event->type()) {
    case QEvent::KeyPress:
    case QEvent::MouseButtonPress:
    case QEvent::MouseMove:
    case QEvent::Wheel:
    case QEvent::TouchBegin:
    case QEvent::TabletPress:
        m_kodosiInput.restart();
        if (m_reported == Presence::Idle)
            decide();
        break;
    default:
        break;
    }
    return QObject::eventFilter(watched, event);
}

void PresenceReporter::disconnected()
{
    m_next.stop();
    m_reported.reset();
    m_awayTime.reset();
}

bool PresenceReporter::quietForRestart() const
{
    if (!m_awayTime || (m_reported != Presence::Idle && m_reported != Presence::Away))
        return false;
    const auto state = decision().state;
    return state == Presence::Idle || state == Presence::Away;
}

PresenceDecision PresenceReporter::decision() const
{
    return decidePresence(
        {
            .active = m_active,
            .away = m_source.away(),
            .system = m_source.reportsInput() ? std::optional(m_source.input()) : std::nullopt,
            .kodosiInputAge = std::chrono::milliseconds(m_kodosiInput.elapsed()),
        },
        *m_awayTime);
}

void PresenceReporter::decide()
{
    m_next.stop();
    if (!m_awayTime)
        return;
    const auto current = decision();
    if (current.next)
        m_next.start(*current.next);
    if (m_reported == current.state)
        return;
    const QJsonObject command {
        { QStringLiteral("type"), QStringLiteral("app.presence") },
        { QStringLiteral("requestId"), QUuid::createUuidV7().toString(QUuid::WithoutBraces) },
        { QStringLiteral("state"), name(current.state) },
    };
    if (!m_commands.send(QJsonDocument(command).toJson(QJsonDocument::Compact))) {
        m_next.start(std::chrono::seconds(1));
        return;
    }
    m_reported = current.state;
    qCInfo(kodosiPresence).noquote() << "The person is" << name(current.state);
}

}
