#include "presentation/Notes.hpp"

#include <QJsonDocument>
#include <QUuid>

namespace kodosi {

Notes::Notes(CommandDispatcher& commands, QObject* parent)
    : QObject(parent)
    , m_commands(commands)
{
}

void Notes::send(const QString& frame)
{
    const QJsonObject command { { QStringLiteral("type"), QStringLiteral("notes.send") },
        { QStringLiteral("requestId"), QUuid::createUuidV7().toString(QUuid::WithoutBraces) },
        { QStringLiteral("frame"), frame } };
    // A runtime that stopped signs the person out, which releases the page, so a refused frame needs no answer.
    (void)m_commands.send(QJsonDocument(command).toJson(QJsonDocument::Compact));
}

void Notes::apply(const QJsonObject& event)
{
    emit received(event.value(QStringLiteral("frame")).toString());
}

void Notes::renew()
{
    emit lost();
}

}
