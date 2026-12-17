#pragma once

#include "presentation/ChatProse.hpp"
#include "presentation/KeyedListModel.hpp"

#include <QByteArray>
#include <QHash>
#include <QJsonArray>
#include <QJsonObject>
#include <QObject>
#include <QPointer>
#include <QSet>
#include <QStringList>
#include <QTimer>
#include <QUrl>
#include <QVariantList>
#include <QVariantMap>

#include <functional>
#include <memory>
#include <optional>

class QFileInfo;
class QIODevice;
class QMimeData;

namespace kodosi {
class CanvasDocuments;
class SessionCatalogModel;

class SessionChat final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString sessionId READ sessionId CONSTANT FINAL)
    Q_PROPERTY(bool loaded READ loaded NOTIFY threadChanged FINAL)
    Q_PROPERTY(kodosi::KeyedListModel* thread READ thread CONSTANT FINAL)
    Q_PROPERTY(bool empty READ empty NOTIFY threadChanged FINAL)
    Q_PROPERTY(QString state READ state NOTIFY stateChanged FINAL)
    Q_PROPERTY(bool working READ working NOTIFY stateChanged FINAL)
    Q_PROPERTY(bool canWrite READ canWrite NOTIFY stateChanged FINAL)
    Q_PROPERTY(QString failure READ failure NOTIFY stateChanged FINAL)
    Q_PROPERTY(QVariantMap ask READ ask NOTIFY asksChanged FINAL)
    Q_PROPERTY(bool asking READ asking NOTIFY asksChanged FINAL)
    Q_PROPERTY(bool unconfirmed READ unconfirmed NOTIFY asksChanged FINAL)
    Q_PROPERTY(QVariantMap answers READ answers NOTIFY asksChanged FINAL)
    Q_PROPERTY(QVariantMap picks READ picks NOTIFY picksChanged FINAL)
    Q_PROPERTY(QVariantList queued READ queued NOTIFY queuedChanged FINAL)
    Q_PROPERTY(QVariantList album READ album NOTIFY albumChanged FINAL)
    Q_PROPERTY(QVariantList tasks READ tasks NOTIFY tasksChanged FINAL)
    Q_PROPERTY(QVariantList helpers READ helpers NOTIFY helpersChanged FINAL)
    Q_PROPERTY(QVariantMap facts READ facts NOTIFY factsChanged FINAL)
    Q_PROPERTY(QVariantList commands READ commands NOTIFY commandsChanged FINAL)
    Q_PROPERTY(QVariantList settings READ settings NOTIFY settingsChanged FINAL)
    Q_PROPERTY(QVariantList peers READ peers NOTIFY peersChanged FINAL)
    Q_PROPERTY(QString draft READ draft WRITE setDraft NOTIFY draftChanged FINAL)
    Q_PROPERTY(bool literalDraft READ literalDraft NOTIFY draftChanged FINAL)
    Q_PROPERTY(QVariantList pictures READ pictures NOTIFY attachedChanged FINAL)
    Q_PROPERTY(QVariantList files READ files NOTIFY attachedChanged FINAL)
    Q_PROPERTY(int preparing READ preparing NOTIFY attachedChanged FINAL)
    Q_PROPERTY(bool sending READ sending NOTIFY sendingChanged FINAL)
    Q_PROPERTY(QString refusal READ refusal NOTIFY attachedChanged FINAL)
    Q_PROPERTY(QStringList opened READ opened NOTIFY openedChanged FINAL)
    Q_PROPERTY(QVariantMap reading MEMBER m_reading FINAL)

public:
    SessionChat(CanvasDocuments& documents, QString sessionId, QObject* parent = nullptr);
    ~SessionChat() override;

    [[nodiscard]] QString sessionId() const { return m_sessionId; }
    [[nodiscard]] QString pipe() const { return m_pipe; }
    [[nodiscard]] bool watched() const { return m_watchers > 0; }
    [[nodiscard]] bool loaded() const { return m_chat.has_value(); }
    [[nodiscard]] KeyedListModel* thread() { return &m_thread; }
    [[nodiscard]] QVariantList lines() const { return m_thread.values(); }
    Q_INVOKABLE [[nodiscard]] kodosi::KeyedListModel* prose(const QString& id) const;
    [[nodiscard]] bool empty() const { return m_empty; }
    [[nodiscard]] QString state() const;
    [[nodiscard]] bool working() const;
    [[nodiscard]] bool canWrite() const;
    [[nodiscard]] QString failure() const { return m_failure; }
    [[nodiscard]] QVariantMap ask() const { return m_ask; }
    [[nodiscard]] bool asking() const;
    [[nodiscard]] bool unconfirmed() const;
    [[nodiscard]] QVariantMap answers() const;
    [[nodiscard]] QVariantMap picks() const;
    [[nodiscard]] QVariantList queued() const { return m_queued; }
    [[nodiscard]] QVariantList album() const { return m_album; }
    [[nodiscard]] QVariantList tasks() const { return m_tasks; }
    [[nodiscard]] QVariantList helpers() const { return m_helpers; }
    [[nodiscard]] QVariantMap facts() const { return m_facts; }
    [[nodiscard]] QVariantList commands() const { return m_commands; }
    [[nodiscard]] QVariantList settings() const { return m_settings; }
    [[nodiscard]] QVariantList peers() const { return m_peers; }
    [[nodiscard]] QString draft() const { return m_draft; }
    [[nodiscard]] bool literalDraft() const { return m_literalDraft; }
    void setDraft(const QString& draft);
    Q_INVOKABLE void write(const QString& words, bool replace = false);
    [[nodiscard]] QVariantList pictures() const;
    [[nodiscard]] QVariantList files() const;
    [[nodiscard]] int preparing() const { return static_cast<int>(m_waiting.size()); }
    [[nodiscard]] bool sending() const { return !m_sent.request.isEmpty(); }
    [[nodiscard]] QString refusal() const { return m_refusal; }
    [[nodiscard]] QStringList opened() const { return m_opened; }

    Q_INVOKABLE void watch(bool shown = true);
    Q_INVOKABLE void unwatch(bool shown = true);
    void releaseIdleHistory();
    Q_INVOKABLE bool submit();
    void sendAlone(const QString& words, const QString& agent, const QString& incarnation, std::function<void(bool)> done);
    Q_INVOKABLE bool pasteFiles();
    Q_INVOKABLE bool canAddInk(const QString& encoded) const;
    Q_INVOKABLE bool addInk(const QString& encoded);
    Q_INVOKABLE void addFiles(const QList<QUrl>& files);
    Q_INVOKABLE void removePicture(int index);
    Q_INVOKABLE void removeFile(int index);
    Q_INVOKABLE void answer(quint32 version, const QVariantMap& answer);
    Q_INVOKABLE void pick(quint32 version, int index, const QStringList& values);
    Q_INVOKABLE void unqueue(const QString& id);
    Q_INVOKABLE bool handOff(const QString& sessionId);
    Q_INVOKABLE void stop();
    Q_INVOKABLE void askSettings();
    Q_INVOKABLE void set(const QString& key, const QString& value);
    Q_INVOKABLE void toggle(const QString& id);
    Q_INVOKABLE void ensureOpen(const QString& id);
    Q_INVOKABLE [[nodiscard]] QString control(const QString& draft) const;
    Q_INVOKABLE void follow(const QString& link, const QString& otherComputer);
    Q_INVOKABLE void showFiles(const QStringList& paths);

    void pipeOpened();
    void receive(const QByteArray& frame);
    void lose(const QString& reason);
    void pipeClosed();
    bool answered(const QJsonObject& event);
    void abandonSend(const QString& reason);

signals:
    void threadChanged();
    void stateChanged();
    void asksChanged();
    void picksChanged();
    void queuedChanged();
    void albumChanged();
    void tasksChanged();
    void helpersChanged();
    void factsChanged();
    void commandsChanged();
    void settingsChanged();
    void peersChanged();
    void draftChanged();
    void attachedChanged();
    void sendingChanged();
    void openedChanged();
    void renewed();
    void conversationChanged();
    void linkQuestionRequested(const QUrl& link, const QString& target);
    void linkRefused(const QString& target, const QString& reason);

private:
    struct Snapshot {
        QString destination;
        quint64 revision = 0;
        QString state;
        QJsonObject now;
        QJsonObject facts;
        QList<QJsonObject> items;
        QJsonArray asks;
        QJsonArray queued;
        QJsonArray tasks;
        QJsonArray helpers;
        QJsonArray commands;
        QJsonArray settings;
        QJsonArray peers;

        QJsonObject* lastItem(const QString& id);
    };
    struct Prose {
        ProseReading reading;
        KeyedListModel* rows = nullptr;
        QString said;
        QString folder;
        QStringList shown;
        ChatProse::Lines lines;
    };
    struct Written {
        qsizetype line = 0;
        bool prose = false;
        qsizetype entry = -1;
        bool pending = false;
    };
    struct Picture {
        QString file;
        qint64 bytes = 0;
        QString thumbnail;
    };
    struct File {
        QString path;
        QString name;
        qint64 bytes = 0;
    };
    struct Waiting {
        std::function<std::unique_ptr<QIODevice>()> open;
        QString file;
    };
    struct FormDraft {
        QString destination;
        QJsonObject question;
        QVariantMap picks;
    };
    struct Reply {
        QString destination;
        QJsonObject question;
        QJsonObject answer;
        bool unconfirmed;
    };
    struct Sent {
        QString request;
        QString draft;
        QStringList pictures;
        QStringList files;
    };
    struct Alone {
        QString words;
        QString agent;
        QString incarnation;
        QString request;
        std::function<void(bool)> done;
    };

    [[nodiscard]] static std::optional<Snapshot> snapshotFrom(const QJsonObject& value);
    [[nodiscard]] static bool apply(Snapshot& chat, const QJsonObject& change);
    [[nodiscard]] bool grows(const QJsonArray& changes) const;
    void flushText();
    void changeDraft(const QString& draft, bool literal);
    [[nodiscard]] bool addFilesOf(const QMimeData& mime);
    void prepare(Waiting waiting);
    void prepareNext();
    void take(const std::optional<Picture>& picture, const QString& file);
    void attach(const QFileInfo& file);
    [[nodiscard]] qsizetype attached() const;
    [[nodiscard]] qint64 attachedBytes() const;
    [[nodiscard]] QByteArray inkForDraft(const QString& encoded) const;
    [[nodiscard]] static std::optional<Picture> ready(QIODevice& source, const QString& file);
    bool request(const QJsonObject& request);
    bool sendAnswer(const QString& ask, const QVariantMap& answer);
    void reconcileReplies(bool snapshot);
    void recoverReply();
    void closeIfIdle();
    void renew();
    void shape();
    void setLinked(bool linked);
    void deliverAlone();
    void finishAlone(bool sent);
    [[nodiscard]] QVariantList blocks(const QString& id, const QString& text);
    void showProse(const QString& id, const QString& text);
    void retainProse(const QSet<QString>& kept);
    [[nodiscard]] ChatProse::Lines said(const QString& id, const QString& text);
    [[nodiscard]] QVariantMap shapedAsk(const QJsonObject& ask);
    [[nodiscard]] QVariantMap shapedFacts() const;
    [[nodiscard]] QVariantMap step(const QJsonObject& item);
    [[nodiscard]] QString nowWords() const;
    [[nodiscard]] QJsonObject question() const;

    QPointer<CanvasDocuments> m_documents;
    QString m_sessionId;
    QString m_pipe;
    int m_watchers = 0;
    int m_visible = 0;
    bool m_needsShape = false;
    QString m_readingDestination;
    QVariantMap m_reading;
    std::optional<Snapshot> m_chat;
    bool m_awaitsSnapshot = true;
    bool m_linked = false;
    QString m_failure;
    QHash<QString, Reply> m_replies;
    QHash<QString, FormDraft> m_forms;
    QString m_reviewing;
    QString m_recoveredDraft;
    QString m_draft;
    bool m_literalDraft = false;
    QString m_message;
    QList<Picture> m_pictures;
    QList<Waiting> m_waiting;
    QList<File> m_files;
    Sent m_sent;
    std::optional<Alone> m_alone;
    QTimer m_aloneWait;
    QString m_refusal;
    QStringList m_opened;
    QHash<QString, Prose> m_prose;
    QHash<QString, Written> m_written;
    QStringList m_shownFiles;
    KeyedListModel m_thread;
    bool m_empty = false;
    QVariantMap m_ask;
    quint32 m_askVersion = 0;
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
    void apply(const QJsonObject& event);
    void abandonPending(const QString& reason);
    void forgetClosed();
    void pictureFile(const QString& sessionId, const QString& name, bool smallCopy, std::function<void(const QString&)> done);
    Q_INVOKABLE void copyPicture(const QString& sessionId, const QString& name);
    Q_INVOKABLE void savePicture(const QString& sessionId, const QString& name);
    Q_INVOKABLE void sendAlone(const QString& request, const QString& sessionId, const QString& incarnation, const QString& agent,
        const QString& words);

signals:
    void copyReady(const QString& name, const QByteArray& content);
    void aloneSent(const QString& request, bool sent);

private:
    [[nodiscard]] SessionChat* byPipe(const QString& pipe) const;

    CanvasDocuments& m_documents;
    SessionCatalogModel& m_sessions;
    QHash<QString, SessionChat*> m_chats;
    QHash<QString, std::function<void(const QString&)>> m_pictureRequests;
};

}
