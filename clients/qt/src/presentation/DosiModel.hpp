#pragma once

#include "presentation/ChatProse.hpp"
#include "presentation/KeyedListModel.hpp"

#include <QByteArray>
#include <QDateTime>
#include <QHash>
#include <QJsonObject>
#include <QObject>
#include <QSet>
#include <QStringList>
#include <QUrl>
#include <QVariantList>
#include <QVariantMap>

#include <optional>

namespace kodosi {
class SessionCatalogModel;
class Workspace;

class DosiModel;

class DosiFile final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString name READ name CONSTANT FINAL)
    Q_PROPERTY(QString text READ text WRITE setText NOTIFY changed FINAL)
    Q_PROPERTY(bool edited READ edited NOTIFY changed FINAL)
    Q_PROPERTY(bool loaded READ loaded NOTIFY changed FINAL)
    Q_PROPERTY(bool dirty READ dirty NOTIFY changed FINAL)
    Q_PROPERTY(bool saving READ saving NOTIFY changed FINAL)
    Q_PROPERTY(QString message READ message NOTIFY changed FINAL)

public:
    DosiFile(DosiModel& owner, QString name);

    QString name() const { return m_name; }
    QString text() const { return m_text; }
    void setText(const QString& text);
    bool edited() const { return m_edited; }
    bool loaded() const { return m_stored.has_value(); }
    bool dirty() const { return m_stored && m_text != *m_stored; }
    bool saving() const { return m_saving; }
    QString message() const { return m_message; }

    Q_INVOKABLE void load();
    Q_INVOKABLE void save();
    Q_INVOKABLE void restore();

signals:
    void changed();

private:
    friend class DosiModel;
    DosiModel& m_owner;
    const QString m_name;
    QString m_text;
    std::optional<QString> m_stored;
    QString m_request;
    QString m_message;
    bool m_edited = false;
    bool m_saving = false;

    void submit(QJsonValue text);
    void finish(const QJsonObject& event, const QString& submitted);
    void clear();
};

class DosiModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString state READ state NOTIFY changed FINAL)
    Q_PROPERTY(bool busy READ busy NOTIFY changed FINAL)
    Q_PROPERTY(bool workingHere READ workingHere NOTIFY changed FINAL)
    Q_PROPERTY(QString mood READ mood NOTIFY changed FINAL)
    Q_PROPERTY(QString line READ line NOTIFY changed FINAL)
    Q_PROPERTY(bool unseen READ unseen NOTIFY changed FINAL)
    Q_PROPERTY(bool asking READ asking NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList touched READ touched NOTIFY changed FINAL)
    Q_PROPERTY(bool empty READ empty NOTIFY changed FINAL)
    Q_PROPERTY(QString liveTurn READ liveTurn NOTIFY changed FINAL)
    Q_PROPERTY(bool pending READ pending NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList rows READ rows NOTIFY changed FINAL)
    Q_PROPERTY(kodosi::KeyedListModel* thread READ thread CONSTANT FINAL)
    Q_PROPERTY(QVariantMap terminalQuestions READ terminalQuestions NOTIFY changed FINAL)
    Q_PROPERTY(QVariantMap touches READ touches NOTIFY touchesChanged FINAL)
    Q_PROPERTY(QVariantMap details READ details NOTIFY changed FINAL)
    Q_PROPERTY(kodosi::DosiFile* instructions READ instructions CONSTANT FINAL)
    Q_PROPERTY(kodosi::DosiFile* memory READ memory CONSTANT FINAL)
    Q_PROPERTY(QString draft READ draft WRITE setDraft NOTIFY draftChanged FINAL)
    Q_PROPERTY(QStringList attachmentNames READ attachmentNames NOTIFY draftChanged FINAL)
    Q_PROPERTY(bool sendingFiles READ sendingFiles NOTIFY draftChanged FINAL)
    Q_PROPERTY(QVariantMap canvas READ canvas NOTIFY canvasChanged FINAL)

public:
    DosiModel(Workspace& workspace, SessionCatalogModel& sessions);

    QString state() const;
    bool busy() const;
    bool workingHere() const;
    QString mood() const;
    QString line() const;
    bool unseen() const;
    bool asking() const;
    QVariantList touched() const;
    bool empty() const { return m_items.isEmpty(); }
    QString liveTurn() const;
    bool pending() const;
    QVariantList rows() const { return m_rows; }
    KeyedListModel* thread() { return &m_thread; }
    Q_INVOKABLE [[nodiscard]] kodosi::KeyedListModel* prose(const QString& id) const;
    QVariantMap terminalQuestions() const { return m_terminalQuestions; }
    QVariantMap touches() const { return m_touches; }
    QVariantMap details() const;
    DosiFile* instructions() { return &m_instructions; }
    DosiFile* memory() { return &m_memory; }
    QString draft() const { return m_draft; }
    void setDraft(const QString& draft);
    QStringList attachmentNames() const;
    bool sendingFiles() const { return m_sendingFiles; }
    Q_INVOKABLE void addFiles(const QList<QUrl>& files);
    Q_INVOKABLE bool addInk(const QString& encoded);
    Q_INVOKABLE bool pasteFiles();
    Q_INVOKABLE void removeFile(int index);
    QVariantMap canvas() const;

    Q_INVOKABLE void send(const QString& text = {});
    Q_INVOKABLE void stop();
    Q_INVOKABLE void unqueue(const QString& id);
    Q_INVOKABLE void use(bool on);
    Q_INVOKABLE void answer(const QString& itemId, const QStringList& choices);
    Q_INVOKABLE void renew();
    Q_INVOKABLE void choose(const QVariantMap& change);
    Q_INVOKABLE static QVariantMap memoryUsage(const QString& text);
    Q_INVOKABLE void loadEarlier();
    Q_INVOKABLE void open(const QString& place, const QString& value);
    Q_INVOKABLE void show(const QString& itemId, const QString& sessionId, const QString& key);
    Q_INVOKABLE void showSection(const QString& place, const QString& value, const QString& computer);
    Q_INVOKABLE void ask(const QString& words);
    Q_INVOKABLE static QString moodLabel(const QString& name);
    QVariantList buildRows(const QDateTime& now) const;

signals:
    void changed();
    void touchesChanged();
    void draftChanged();
    void canvasChanged();
    void asked();
    void saved();

private:
    friend class Workspace;
    friend class DosiFile;

    struct Pending {
        QString operation;
        QString value;
        DosiFile* file = nullptr;
    };
    struct Prose {
        ProseReading reading;
        KeyedListModel* rows = nullptr;
    };
    struct DraftFile {
        QString path;
        QByteArray ink;
    };

    Workspace& m_workspace;
    SessionCatalogModel& m_sessions;
    QJsonObject m_snapshot;
    QVariantList m_items;
    QVariantList m_rows;
    KeyedListModel m_thread;
    QHash<QString, Prose> m_prose;
    QVariantMap m_terminalQuestions;
    QVariantMap m_touches;
    QSet<QString> m_touched;
    DosiFile m_instructions;
    DosiFile m_memory;
    QHash<QString, Pending> m_pending;
    QString m_seenTurn;
    QString m_draft;
    QList<DraftFile> m_files;
    QStringList m_preparedPictures;
    QString m_fileRequest;
    quint64 m_fileGeneration = 0;
    bool m_sendingFiles = false;
    bool m_primed = false;
    bool m_earlier = false;
    bool m_loadingEarlier = false;

    QString terminalId(const QString& reference) const;
    QString projectId(const QString& reference) const;
    void apply(const QString& type, const QJsonObject& event);
    void applySnapshot(const QJsonObject& dosi);
    void upsert(const QVariantMap& item);
    [[nodiscard]] bool grow(const QVariantMap& item);
    void showRows();
    void touch(const QVariantMap& item);
    void receiveResult(const QJsonObject& event);
    void receiveError(const QJsonObject& event);
    QString request(const QString& type, QJsonObject values = {},
        std::optional<QString> tracked = std::nullopt, DosiFile* file = nullptr);
    void rebuild(bool alwaysNotify = true);
    void refreshSeen();
    QJsonObject context() const;
    QVariantMap confirmedCanvas(const QVariantMap& item) const;
    QVariantMap present(const QVariantMap& item) const;
    QVariantMap workRow(const QVariantList& trail, bool starts) const;
    QVariantMap row(const QVariantMap& item, bool starts) const;
    void reset();
    qint64 attachmentBytes() const;
    void sendFiles(const QString& message, QJsonObject values);
    void endFileSend();
};

}
