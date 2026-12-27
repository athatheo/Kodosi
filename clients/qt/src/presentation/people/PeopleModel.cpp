#include "presentation/people/PeopleModel.hpp"
#include "runtime/CommandSink.hpp"

#include <QClipboard>
#include <QElapsedTimer>
#include <QGuiApplication>
#include <QJsonArray>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
constexpr qsizetype mostNoteBytes = 1000;
}

PeopleModel::PeopleModel(CommandSink& commands)
    : m_commands(commands)
{
    commands.hear("friends.snapshot"_L1, this, [this](const QJsonObject& event) {
        m_friends = event["friends"_L1].toArray().toVariantList();
        m_incoming = event["incoming"_L1].toArray().toVariantList();
        m_outgoing = event["outgoing"_L1].toArray().toVariantList();
        m_blocked = event["blocked"_L1].toArray().toVariantList();
        emit changed();
    });
}

void PeopleModel::act(const char* command, const QString& username)
{
    m_commands.perform(QLatin1StringView(command), { { u"username"_s, username } });
}

void PeopleModel::verify(const QString& username, const QString& invite)
{
    m_commands.perform("friends.verify"_L1, { { u"username"_s, username }, { u"invite"_s, invite.trimmed() } });
}

bool PeopleModel::reporting() const
{
    return m_commands.asks(this, "reports.submit"_L1);
}

QString PeopleModel::newReportId() const
{
    return CommandSink::newId();
}

void PeopleModel::report(const QString& id, const QVariantMap& target, const QString& note)
{
    if (reporting())
        return;
    const QJsonObject fields { { u"reportId"_s, id }, { u"target"_s, QJsonObject::fromVariantMap(target) }, { u"note"_s, note.trimmed() } };
    m_commands.ask("reports.submit"_L1, fields, this,
        [this](const CommandSink::Answer& answer) {
            emit reportingChanged();
            if (answer)
                emit reported();
            else
                emit reportFailed(answer.error().message);
        });
    emit reportingChanged();
}

QString PeopleModel::clippedNote(const QString& note) const
{
    const auto bytes = note.toUtf8();
    if (bytes.size() <= mostNoteBytes)
        return note;
    auto end = mostNoteBytes;
    while (end > 0 && (static_cast<uchar>(bytes.at(end)) & 0xC0) == 0x80)
        --end;
    return QString::fromUtf8(bytes.first(end));
}

void PeopleModel::copyInvite()
{
    QElapsedTimer asked;
    asked.start();
    m_commands.ask("friends.invite"_L1, {}, this, [this, asked](const CommandSink::Answer& answer) {
        if (!answer) {
            m_commands.report(answer.error());
        } else if (!asked.hasExpired(15000)) {
            // Nobody expects a new clipboard later than that.
            QGuiApplication::clipboard()->setText(answer->value("text"_L1).toString());
            emit inviteCopied();
        }
    });
}

QString PeopleModel::displayName(const QString& userId) const
{
    for (const auto& value : m_friends) {
        const auto person = value.toMap();
        if (person.value(u"userId"_s).toString() != userId)
            continue;
        const auto name = person.value(u"displayName"_s).toString();
        return name.isEmpty() ? person.value(u"handle"_s).toString() : name;
    }
    return {};
}

void PeopleModel::reset()
{
    m_friends.clear();
    m_incoming.clear();
    m_outgoing.clear();
    m_blocked.clear();
    emit changed();
}
}
