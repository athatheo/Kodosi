#pragma once

#include <QByteArray>
#include <QHash>
#include <QJsonObject>
#include <QMap>
#include <QObject>
#include <QPointer>
#include <QString>

#include <cstdint>
#include <expected>
#include <functional>

namespace kodosi {

/// Why a command was not done.
struct Refusal {
    QString message;
    /// What the runtime names as the cause. The app itself says "ended" for a question of an account or a runtime that is gone.
    QString cause;
    /// The code of a command that the runtime did not take.
    std::int32_t code = 0;

    /// Nobody has to read about it. The person said No themselves, or Kodosi tries again by itself.
    [[nodiscard]] bool quiet() const;
};

/// The app's one line to the runtime: what it sends, asks and hears.
class CommandSink : public QObject {
    Q_OBJECT

public:
    struct Account {
        QString userId;
        std::uint64_t epoch = 0;

        bool operator==(const Account&) const = default;
    };
    using Sent = std::expected<void, Refusal>;
    using Answer = std::expected<QJsonObject, Refusal>;
    using Answered = std::function<void(const Answer&)>;
    using Heard = std::function<void(const QJsonObject&)>;
    using Which = std::function<bool(const QString& type, const QJsonObject& fields)>;

    using QObject::QObject;

    [[nodiscard]] static QString newId();
    /// What a person reads about a code of the runtime.
    [[nodiscard]] static QString words(std::int32_t code);
    /// The account that commands are for and events come from.
    [[nodiscard]] const Account& account() const { return m_account; }

    /// Sends a command that nobody waits for.
    [[nodiscard]] Sent send(QLatin1StringView type, QJsonObject fields = {});
    /// Sends a whole frame through a pipe.
    [[nodiscard]] virtual Sent sendFrame(const QString& pipe, const QByteArray& frame) = 0;
    /// Sends a command, and says in the window when it was not done. Answers whether the runtime took it.
    bool perform(QLatin1StringView type, QJsonObject fields = {});
    /// Send a command and deliver one reply to its owner only after this call returns. Discard the reply
    /// if the owner is gone. An empty request ID means the runtime refused the command. The reply explains
    /// why.
    QString ask(QLatin1StringView type, QJsonObject fields, QObject* owner, Answered answered);
    /// Whether the owner still waits for an answer.
    [[nodiscard]] bool asks(const QObject* owner, QLatin1StringView type) const;
    [[nodiscard]] bool asks(const QObject* owner, const Which& which) const;
    /// Something else took the place of these questions. Their answers go to nobody.
    void forget(const QObject* owner, QLatin1StringView type);
    void forget(const QObject* owner, const Which& which);

    /// Gives every event of a type to its one owner.
    void hear(QLatin1StringView type, QObject* owner, Heard heard);
    /// An event that nobody hears goes nowhere, without a word.
    [[nodiscard]] bool hears(const QString& type) const { return m_hearers.contains(type); }
    void receive(const QJsonObject& event);
    /// Notes once that the app could not use an event.
    void unreadable(const QString& type, const QString& reason);

    void report(const Refusal& refusal);
    void report(const QString& message) { emit failed(message); }

signals:
    /// A whole frame came through a pipe.
    void frameCame(const QString& pipe, const QByteArray& frame);
    /// Something was not done, and a person should read it.
    void failed(const QString& message);
    /// Another account came, or none. Everything that the app holds of the one before goes. Its questions have ended.
    void accountChanged();

protected:
    /// Gives a command to the runtime. The answer is the runtime's code.
    [[nodiscard]] virtual std::int32_t post(const QByteArray& command) = 0;
    /// What the runtime's code says about something that it was asked to do.
    [[nodiscard]] static Sent taken(std::int32_t code);
    /// No open question gets an answer any more.
    void endQuestions(const Refusal& why);
    void setAccount(const Account& account);

private:
    struct Question {
        QString type;
        QJsonObject fields;
        QPointer<QObject> owner;
        Answered answered;
    };
    struct Hearer {
        QPointer<QObject> owner;
        Heard heard;
    };

    [[nodiscard]] bool admits(const QString& type, const Account& from);
    void answer(const QString& id, const Answer& answer);

    Account m_account;
    /// In the order they were asked, because the ids grow with time.
    QMap<QString, Question> m_questions;
    QHash<QString, Hearer> m_hearers;
    QString m_lastFault;
};

}
