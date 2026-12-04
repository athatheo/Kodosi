#include "presentation/Notes.hpp"

#include <QDate>
#include <QJsonDocument>
#include <QUuid>

namespace kodosi {

Notes::Notes(CommandDispatcher& commands, QObject* parent)
    : QObject(parent)
    , m_commands(commands)
{
}

void Notes::send(qulonglong notebook, const QString& frame)
{
    const QJsonObject command { { QStringLiteral("type"), QStringLiteral("notes.send") },
        { QStringLiteral("requestId"), QUuid::createUuidV7().toString(QUuid::WithoutBraces) },
        { QStringLiteral("notebook"), static_cast<qint64>(notebook) }, { QStringLiteral("frame"), frame } };
    (void)m_commands.send(QJsonDocument(command).toJson(QJsonDocument::Compact));
}

void Notes::add(const QString& words)
{
    if (!m_notebook)
        return;
    const QJsonObject frame { { QStringLiteral("type"), QStringLiteral("add") },
        { QStringLiteral("day"), QDate::currentDate().toString(Qt::ISODate) }, { QStringLiteral("text"), words } };
    send(*m_notebook, QString::fromUtf8(QJsonDocument(frame).toJson(QJsonDocument::Compact)));
}

void Notes::apply(const QJsonObject& event)
{
    const auto type = event.value(QStringLiteral("type")).toString();
    if (type == QStringLiteral("notes.frame")) {
        emit received(event.value(QStringLiteral("frame")).toString());
    } else if (type == QStringLiteral("notes.state")) {
        const auto named = event.value(QStringLiteral("notebook"));
        turn(named.isDouble() ? std::optional<qulonglong>(static_cast<qulonglong>(named.toInteger())) : std::nullopt);
    }
}

void Notes::renew()
{
    emit lost();
}

void Notes::reset()
{
    turn(std::nullopt);
}

void Notes::turn(std::optional<qulonglong> notebook)
{
    if (notebook == m_notebook)
        return;
    m_notebook = notebook;
    emit notebookChanged();
}

}
