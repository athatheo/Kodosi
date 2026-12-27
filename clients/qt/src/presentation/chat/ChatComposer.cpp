#include "presentation/chat/SessionChat.hpp"
#include "presentation/chat/ChatDock.hpp"
#include "presentation/Pipes.hpp"
#include "runtime/CommandSink.hpp"

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
using namespace chat;

bool SessionChat::asking() const
{
    return m_chat && m_current < m_replies.size();
}

bool SessionChat::waitingForAgent() const
{
    return m_chat && !m_replies.isEmpty() && !asking();
}

bool SessionChat::acceptsWords() const
{
    return asking() && kindOf(m_replies.at(m_current).question) != "terminal"_L1;
}

bool SessionChat::unconfirmed() const
{
    return asking() && m_replies.at(m_current).state == Reply::State::Unconfirmed;
}

QVariantMap SessionChat::picks() const
{
    return asking() ? m_replies.at(m_current).picks : QVariantMap {};
}

void SessionChat::pick(quint32 version, int index, const QVariantList& values)
{
    if (version != m_askVersion || !m_visible || !asking() || index < 0 || index >= m_ask.value(u"questions"_s).toList().size())
        return;
    m_replies[m_current].picks.insert(QString::number(index), QVariant(values));
    emit picksChanged();
}

bool SessionChat::answering() const
{
    return asking() && (m_replies.at(m_current).begun() || (m_unsent.blank() && m_attachments.empty()));
}

bool SessionChat::canTurnToQuestion() const
{
    return acceptsWords() && !answering();
}

void SessionChat::turnToQuestion()
{
    if (!canTurnToQuestion())
        return;
    m_replies[m_current].turnedTo = true;
    emit draftChanged();
}

QString SessionChat::draft() const
{
    return answering() && acceptsWords() ? m_replies.at(m_current).words : m_unsent.text();
}

void SessionChat::setDraft(const QString& draft)
{
    if (!answering() || !acceptsWords()) {
        m_unsent.setText(draft);
    } else if (auto& words = m_replies[m_current].words; words != draft) {
        words = draft;
        emit draftChanged();
    }
}

void SessionChat::write(const QString& words, bool replace)
{
    if (replace)
        m_unsent.setText({});
    m_unsent.append(words);
}

void SessionChat::begin(const QString& words)
{
    m_unsent.line(words);
}

void SessionChat::followDraft()
{
    const auto conversation = text(m_chat->facts, "draftKey");
    const auto place = conversation.isEmpty() ? QJsonObject {}
                                              : QJsonObject { { u"in"_s, u"chat"_s }, { u"sessionId"_s, m_sessionId }, { u"conversation"_s, conversation } };
    const bool named = !m_unsent.place().isEmpty();
    const bool reset = m_destination != m_chat->destination;
    // A new connection can still belong to the same saved conversation.
    if (named ? place != m_unsent.place() : reset && !m_destination.isEmpty())
        m_attachments.clear();
    if (reset) {
        // A reset closes the old questions, even if it reopens the same saved conversation.
        const auto replies = std::exchange(m_replies, {});
        if (named) {
            for (const auto& reply : replies) {
                if (reply.unsent())
                    write(reply.words);
            }
        }
    }
    if (place == m_unsent.place())
        return;
    const auto kept = std::exchange(m_keptDraft, {});
    m_unsent.move(place, text(kept, "key") == conversation ? MessageWords::from(kept["draft"_L1].toObject()) : MessageWords {});
}

bool SessionChat::submit()
{
    if (!canWrite() || sending())
        return false;
    if (answering()) {
        const auto words = draft().trimmed();
        return !words.isEmpty() && sendAnswer({ { u"kind"_s, u"deny"_s }, { u"text"_s, words } });
    }
    if ((m_unsent.blank() && m_attachments.empty()) || m_attachments.preparing() > 0 || !m_pipes || m_pipe.isEmpty())
        return false;
    const auto attached = m_attachments.contents();
    const auto place = m_unsent.place();
    const QJsonObject message { { u"pipe"_s, m_pipes->connection(m_pipe) }, { u"destination"_s, m_chat->destination },
        { u"conversation"_s, place["conversation"_L1] }, { u"draft"_s, m_unsent.words().json() },
        { u"pictures"_s, QJsonArray::fromStringList(attached.pictures) }, { u"files"_s, QJsonArray::fromStringList(attached.files) } };
    m_runtime.ask("chat.send"_L1, message, this,
        [this, place, destination = m_chat->destination, words = m_unsent.words(), version = m_attachments.version()](
            const CommandSink::Answer& answer) {
            const bool current = version == m_attachments.version();
            m_attachments.endSend(answer.has_value());
            if (!answer && current)
                refuse(answer.error().message);
            else if (answer && (place == m_unsent.place() || (place.isEmpty() && destination == m_destination)))
                m_unsent.sent(words);
            closeIfIdle();
            emit sendingChanged();
        });
    m_attachments.beginSend();
    refuse({});
    emit sendingChanged();
    return true;
}

void SessionChat::refuse(const QString& reason)
{
    if (m_refusal == reason)
        return;
    m_refusal = reason;
    emit refusalChanged();
}

void SessionChat::answer(quint32 version, const QVariantMap& answer)
{
    if (version == m_askVersion && m_visible)
        sendAnswer(answer);
}

bool SessionChat::sendAnswer(const QVariantMap& answer)
{
    if (!canWrite() || !acceptsWords())
        return false;
    auto& reply = m_replies[m_current];
    const auto ask = text(reply.question, "id");
    const auto kind = answer.value(u"kind"_s).toString();
    QJsonObject given { { u"kind"_s, kind } };
    if (kind == "deny"_L1 && !answer.value(u"text"_s).toString().isEmpty())
        given.insert(u"text"_s, answer.value(u"text"_s).toString());
    else if (kind == "answers"_L1)
        given.insert(u"answers"_s, QJsonArray::fromVariantList(answer.value(u"answers"_s).toList()));
    else if (kind == "plan"_L1)
        given.insert(u"choice"_s, answer.value(u"choice"_s).toString());
    else if (kind != "allow"_L1 && kind != "always"_L1 && kind != "deny"_L1)
        return false;
    const bool sent = request({ { u"do"_s, u"answer"_s }, { u"ask"_s, ask }, { u"answer"_s, given } });
    reply.state = sent ? Reply::State::Sent : Reply::State::Unconfirmed;
    if (sent) {
        // Only a denial carries the typed words. With any other answer they stay, for the message.
        reply.submitted = text(given, "text");
        if (!reply.submitted.isEmpty())
            reply.words = reply.submitted;
    }
    refreshQuestion();
    return sent;
}

void SessionChat::refreshQuestion()
{
    m_current = 0;
    while (m_current < m_replies.size() && m_replies.at(m_current).state == Reply::State::Sent)
        ++m_current;
    ++m_askVersion;
    m_ask = asking() ? dock::ask(m_replies.at(m_current).question, m_thread) : QVariantMap {};
    if (asking())
        m_ask.insert(u"version"_s, m_askVersion);
    emit asksChanged();
    emit draftChanged();
}

void SessionChat::reconcileReplies(bool snapshot)
{
    const auto previous = std::exchange(m_replies, {});
    // Unsent text from a closed question becomes the message.
    for (const auto& reply : previous) {
        if (reply.unsent() && !m_chat->asks.contains(reply.question))
            write(reply.words);
    }
    for (const auto& value : std::as_const(m_chat->asks)) {
        const auto ask = value.toObject();
        const auto kept = std::ranges::find(previous, ask, &Reply::question);
        auto& next = m_replies.emplaceBack();
        if (kept == previous.cend())
            next.question = ask;
        else
            next = *kept;
        if (snapshot && next.state == Reply::State::Sent)
            next.state = Reply::State::Unconfirmed;
    }
    refreshQuestion();
}

QString SessionChat::control(const QString& draft) const
{
    const auto words = draft.trimmed();
    if (literalDraft() || answering() || !words.startsWith(u'/'))
        return {};
    const auto name = words.sliced(1);
    for (const auto& command : m_commands) {
        const auto values = command.toMap();
        if (values.value(u"name"_s).toString() == name)
            return values.value(u"opens"_s).toString();
    }
    return {};
}

}
