#pragma once

#include <QObject>
#include <QString>
#include <QVariantList>

namespace kodosi {
class CommandSink;

class PeopleModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QVariantList friends MEMBER m_friends NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList incoming MEMBER m_incoming NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList outgoing MEMBER m_outgoing NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList blocked MEMBER m_blocked NOTIFY changed FINAL)
    Q_PROPERTY(bool reporting READ reporting NOTIFY reportingChanged FINAL)

public:
    explicit PeopleModel(CommandSink& commands);

    [[nodiscard]] bool reporting() const;

    Q_INVOKABLE void befriend(const QString& username) { act("friends.befriend", username.trimmed()); }
    Q_INVOKABLE void accept(const QString& username) { act("friends.request.accept", username); }
    Q_INVOKABLE void decline(const QString& username) { act("friends.request.reject", username); }
    Q_INVOKABLE void cancel(const QString& username) { act("friends.request.cancel", username); }
    Q_INVOKABLE void remove(const QString& username) { act("friends.remove", username); }
    Q_INVOKABLE void block(const QString& username) { act("friends.block", username); }
    Q_INVOKABLE void unblock(const QString& username) { act("friends.unblock", username); }
    Q_INVOKABLE void trust(const QString& username) { act("friends.identity.trust", username); }
    Q_INVOKABLE void verify(const QString& username, const QString& invite);
    Q_INVOKABLE QString newReportId() const;
    Q_INVOKABLE void report(const QString& id, const QVariantMap& target, const QString& note);
    Q_INVOKABLE [[nodiscard]] QString clippedNote(const QString& note) const;
    Q_INVOKABLE void copyInvite();
    Q_INVOKABLE [[nodiscard]] QString displayName(const QString& userId) const;
    void reset();

signals:
    void changed();
    void inviteCopied();
    void reportingChanged();
    void reported();
    void reportFailed(const QString& message);

private:
    CommandSink& m_commands;
    QVariantList m_friends;
    QVariantList m_incoming;
    QVariantList m_outgoing;
    QVariantList m_blocked;

    void act(const char* command, const QString& username);
};
}
