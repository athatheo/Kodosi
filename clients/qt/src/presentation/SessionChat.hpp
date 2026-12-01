#pragma once

#include "presentation/ChatProse.hpp"

#include <QByteArray>
#include <QCache>
#include <QHash>
#include <QJsonArray>
#include <QJsonObject>
#include <QObject>
#include <QPointer>
#include <QStringList>
#include <QUrl>
#include <QVariantList>
#include <QVariantMap>

#include <functional>
#include <memory>
#include <optional>

class QIODevice;
class QMimeData;

namespace kodosi {
class CanvasDocuments;
class SessionCatalogModel;

// Models a session's agent chat stream. The document pipe stays open only while watched, while
// the instance persists with its draft for the lifetime of the session.
class SessionChat final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString sessionId READ sessionId CONSTANT FINAL)
    Q_PROPERTY(bool loaded READ loaded NOTIFY threadChanged FINAL)
    Q_PROPERTY(QVariantList lines READ lines NOTIFY threadChanged FINAL)
    Q_PROPERTY(bool empty READ empty NOTIFY threadChanged FINAL)
    Q_PROPERTY(QString state READ state NOTIFY stateChanged FINAL)
    Q_PROPERTY(bool working READ working NOTIFY stateChanged FINAL)
    Q_PROPERTY(bool canWrite READ canWrite NOTIFY stateChanged FINAL)
    Q_PROPERTY(QString failure READ failure NOTIFY stateChanged FINAL)
    Q_PROPERTY(QVariantMap ask READ ask NOTIFY asksChanged FINAL)
    Q_PROPERTY(bool asking READ asking NOTIFY asksChanged FINAL)
    Q_PROPERTY(QVariantMap answers READ answers NOTIFY asksChanged FINAL)
    Q_PROPERTY(QVariantList queued READ queued NOTIFY queuedChanged FINAL)
    Q_PROPERTY(QVariantList album READ album NOTIFY albumChanged FINAL)
    Q_PROPERTY(QVariantList tasks READ tasks NOTIFY tasksChanged FINAL)
    Q_PROPERTY(QVariantList helpers READ helpers NOTIFY helpersChanged FINAL)
    Q_PROPERTY(QVariantMap facts READ facts NOTIFY factsChanged FINAL)
    Q_PROPERTY(QVariantList commands READ commands NOTIFY commandsChanged FINAL)
    Q_PROPERTY(QVariantList settings READ settings NOTIFY settingsChanged FINAL)
    Q_PROPERTY(QVariantList peers READ peers NOTIFY peersChanged FINAL)
    Q_PROPERTY(QString draft READ draft WRITE setDraft NOTIFY draftChanged FINAL)
    Q_PROPERTY(QVariantList pictures READ pictures NOTIFY picturesChanged FINAL)
    Q_PROPERTY(int preparing READ preparing NOTIFY picturesChanged FINAL)
    Q_PROPERTY(bool sending READ sending NOTIFY sendingChanged FINAL)
    Q_PROPERTY(QString pictureRefusal READ pictureRefusal NOTIFY picturesChanged FINAL)
    Q_PROPERTY(QStringList opened READ opened NOTIFY openedChanged FINAL)

public:
    SessionChat(CanvasDocuments& documents, QString sessionId, QObject* parent = nullptr);
    ~SessionChat() override;

    [[nodiscard]] QString sessionId() const { return m_sessionId; }
    [[nodiscard]] QString pipe() const { return m_pipe; }
    [[nodiscard]] bool watched() const { return m_watchers > 0; }
    [[nodiscard]] bool loaded() const { return m_chat.has_value(); }
    [[nodiscard]] QVariantList lines() const { return m_lines; }
    [[nodiscard]] bool empty() const { return m_empty; }
    [[nodiscard]] QString state() const;
    [[nodiscard]] bool working() const;
    [[nodiscard]] bool canWrite() const;
    [[nodiscard]] QString failure() const { return m_failure; }
    [[nodiscard]] QVariantMap ask() const { return m_ask; }
    // True when the agent has an ask not yet answered locally.
    [[nodiscard]] bool asking() const;
    [[nodiscard]] QVariantMap answers() const;
    [[nodiscard]] QVariantList queued() const { return m_queued; }
    // The pictures that open, in the order that the chat shows them: those of the thread, those of
    // closed tool calls too, then those of the messages that wait.
    [[nodiscard]] QVariantList album() const { return m_album; }
    [[nodiscard]] QVariantList tasks() const { return m_tasks; }
    // The helpers that work now, in the order that the agent started them. A helper that goes on
    // after its turn is here until it ends.
    [[nodiscard]] QVariantList helpers() const { return m_helpers; }
    [[nodiscard]] QVariantMap facts() const { return m_facts; }
    [[nodiscard]] QVariantList commands() const { return m_commands; }
    [[nodiscard]] QVariantList settings() const { return m_settings; }
    // The agents of other sessions that this session's agent can reach, in the order to show.
    [[nodiscard]] QVariantList peers() const { return m_peers; }
    [[nodiscard]] QString draft() const { return m_draft; }
    void setDraft(const QString& draft);
    // The pictures that go with the draft, each with a small picture of it to show.
    [[nodiscard]] QVariantList pictures() const;
    // The pictures that get ready for the draft, which a message waits for.
    [[nodiscard]] int preparing() const { return static_cast<int>(m_waiting.size()); }
    // The runtime does not have the message that the person sent yet.
    [[nodiscard]] bool sending() const { return !m_sent.request.isEmpty(); }
    // Why a picture that the person added last did not join the draft, or the message did not go.
    [[nodiscard]] QString pictureRefusal() const { return m_pictureRefusal; }
    [[nodiscard]] QStringList opened() const { return m_opened; }

    // Reference-counted subscription; multiple views share a single pipe.
    Q_INVOKABLE void watch();
    Q_INVOKABLE void unwatch();
    // Sends the draft with its pictures once they are ready; if an ask is pending, submits the
    // draft's words as a text denial instead and keeps the pictures. The words and the pictures stay
    // in the draft until the runtime has the message. Returns true if it goes.
    Q_INVOKABLE bool submit();
    // Adds the pictures of the clipboard to the draft. False when it holds none, so that the text
    // field pastes its text.
    Q_INVOKABLE bool pastePictures();
    Q_INVOKABLE void addPictures(const QList<QUrl>& files);
    Q_INVOKABLE void removePicture(int index);
    // Expects `kind`: "allow", "always", "deny" (optional `text`), "answers" (`answers` label
    // lists), or "plan" (`choice`).
    Q_INVOKABLE void answer(const QString& ask, const QVariantMap& answer);
    Q_INVOKABLE void unqueue(const QString& id);
    // Asks the agent to go on with the work of the agent of a peer's session, which gets no message.
    Q_INVOKABLE void handOff(const QString& sessionId);
    Q_INVOKABLE void stop();
    // Asks the agent for its own settings, which arrive in `settings`.
    Q_INVOKABLE void askSettings();
    // Changes one of the agent's settings to `value`, in the words of the setting's value.
    Q_INVOKABLE void set(const QString& key, const QString& value);
    Q_INVOKABLE void toggle(const QString& id);
    // The control of the chat that a draft of only a command's name opens in place of sending it.
    Q_INVOKABLE [[nodiscard]] QString control(const QString& draft) const;
    // A link in the chat opens by the rules of a link in the terminal. A file of a session on
    // another computer is on that computer.
    Q_INVOKABLE void follow(const QString& link, const QString& otherComputer);
    // The paths of the files that the session's canvas shows: their names in an agent's words
    // lead to them.
    Q_INVOKABLE void showFiles(const QStringList& paths);

    void pipeOpened();
    void receive(const QByteArray& frame);
    void lose(const QString& reason);
    void pipeClosed();
    // Takes the runtime's answer to a message that this chat sent; false for another's answer.
    bool answered(const QJsonObject& event);
    // The answer to the message on its way is lost, for `reason`.
    void abandonSend(const QString& reason);

signals:
    void threadChanged();
    void stateChanged();
    void asksChanged();
    void queuedChanged();
    void albumChanged();
    void tasksChanged();
    void helpersChanged();
    void factsChanged();
    void commandsChanged();
    void settingsChanged();
    void peersChanged();
    void draftChanged();
    void picturesChanged();
    void sendingChanged();
    void openedChanged();
    void linkQuestionRequested(const QUrl& link, const QString& target);
    void linkRefused(const QString& target, const QString& reason);

private:
    struct Snapshot {
        quint64 revision = 0;
        QString state;
        QJsonObject now;
        QJsonObject facts;
        QList<QJsonObject> items;
        QJsonArray asks;
        QJsonArray queued;
        QJsonArray tasks;
        QJsonArray commands;
        QJsonArray settings;
        QJsonArray peers;
    };
    struct Prose {
        QString text;
        QString folder;
        QStringList shown;
        QVariantList blocks;
        ChatProse::Lines lines;
    };
    struct Picture {
        QString file;
        qint64 bytes = 0;
        QString thumbnail;
    };
    // A message on its way: its request, the draft that it came from, and the files of its pictures.
    struct Sent {
        QString request;
        QString draft;
        QStringList files;
    };

    [[nodiscard]] static std::optional<Snapshot> snapshotFrom(const QJsonObject& value);
    [[nodiscard]] static bool apply(Snapshot& chat, const QJsonObject& change);
    [[nodiscard]] bool addPicturesOf(const QMimeData& mime);
    // Makes the picture that `open` gives ready off the GUI thread after the pictures given before
    // it, then adds it to the draft.
    void prepare(std::function<std::unique_ptr<QIODevice>()> open);
    void prepareNext();
    void take(const std::optional<Picture>& picture, const QString& file);
    [[nodiscard]] static std::optional<Picture> ready(QIODevice& source, const QString& file);
    void request(const QJsonObject& request);
    void renew();
    void shape();
    void setLinked(bool linked);
    [[nodiscard]] QVariantList blocks(const QString& id, const QString& text);
    // What an agent says in a few lines of small text, as the runtime reads its words.
    [[nodiscard]] ChatProse::Lines said(const QString& id, const QString& text);
    [[nodiscard]] QVariantMap shapedAsk(const QJsonObject& ask);
    [[nodiscard]] QVariantMap shapedFacts() const;
    [[nodiscard]] QVariantMap step(const QJsonObject& item);
    [[nodiscard]] QString nowWords() const;
    [[nodiscard]] QString question() const;

    QPointer<CanvasDocuments> m_documents;
    QString m_sessionId;
    QString m_pipe;
    int m_watchers = 0;
    std::optional<Snapshot> m_chat;
    // Ignore incremental updates after a pipe opens until the host sends the initial snapshot.
    bool m_awaitsSnapshot = true;
    bool m_linked = false;
    QString m_failure;
    // Locally submitted answers kept until the host clears the ask or sends a fresh snapshot.
    QHash<QString, QJsonObject> m_answers;
    QString m_draft;
    // The id of the message that the draft makes. It stays while the person sends the same draft
    // again, so that a chat that took the message already takes it once.
    QString m_message;
    QList<Picture> m_pictures;
    // One picture gets ready at a time, in the order that the person gave them, so that a few large
    // photos never take much memory at once.
    QList<std::function<std::unique_ptr<QIODevice>()>> m_waiting;
    Sent m_sent;
    QString m_pictureRefusal;
    QStringList m_opened;
    QHash<QString, Prose> m_prose;
    QStringList m_shownFiles;
    QVariantList m_lines;
    bool m_empty = false;
    QVariantMap m_ask;
    QVariantList m_queued;
    QVariantList m_album;
    QVariantList m_tasks;
    QVariantList m_helpers;
    QVariantMap m_facts;
    QVariantList m_commands;
    QVariantList m_settings;
    QVariantList m_peers;
};

class SessionChats final : public QObject {
    Q_OBJECT

public:
    SessionChats(CanvasDocuments& documents, SessionCatalogModel& sessions, QObject* parent = nullptr);

    Q_INVOKABLE kodosi::SessionChat* chat(const QString& sessionId);
    Q_INVOKABLE [[nodiscard]] static QString modelName(const QString& model, const QVariantMap& models);
    Q_INVOKABLE [[nodiscard]] static QString modeIcon(const QString& mode);
    // Gives the answer to a message to the chat that sent it.
    void apply(const QJsonObject& event);
    // The answers to the messages on their way are lost, for `reason`.
    void abandonPending(const QString& reason);
    // Calls `done` on the GUI thread with the file on this device of the picture `name` of the chat
    // of `sessionId`, or of its small copy, or with no file when the chat cannot give it. The runtime
    // fetches each picture once for all the views that ask for it.
    void pictureFile(const QString& sessionId, const QString& name, bool smallCopy, std::function<void(const QString&)> done);
    Q_INVOKABLE void copyPicture(const QString& sessionId, const QString& name);
    // Offers to save the picture where the person picks, through `copyReady`.
    Q_INVOKABLE void savePicture(const QString& sessionId, const QString& name);

signals:
    void copyReady(const QString& name, const QByteArray& content);

private:
    [[nodiscard]] SessionChat* byPipe(const QString& pipe) const;
    void forgetClosed();
    void givePictureFile(const QString& key, const QString& file);

    CanvasDocuments& m_documents;
    SessionCatalogModel& m_sessions;
    QHash<QString, SessionChat*> m_chats;
    // By the picture's name and copy, which name the same bytes in every chat.
    QCache<QString, QString> m_pictureFiles { 1024 };
    QHash<QString, QList<std::function<void(const QString&)>>> m_pictureWaits;
    // The copy that each request of a picture asks for.
    QHash<QString, QString> m_pictureRequests;
};

}
