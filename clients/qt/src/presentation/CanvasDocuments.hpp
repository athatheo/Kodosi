#pragma once

#include "runtime/RuntimeBridge.hpp"

#include <QByteArray>
#include <QHash>
#include <QJsonObject>
#include <QObject>
#include <QString>

#include <memory>
#include <optional>

namespace kodosi {
class SessionCatalogModel;

class PipeParts {
public:
    struct Taken {
        bool broken = false;
        std::optional<QByteArray> frame;
    };

    void open();
    void close();
    void lose();
    [[nodiscard]] Taken take(const QJsonObject& part);

private:
    QByteArray m_filling;
    qint64 m_next = -1;
};

[[nodiscard]] bool sendPipeFrame(CommandDispatcher& commands, const QString& pipe, const QString& frame);

class CanvasDocuments final : public QObject {
    Q_OBJECT

public:
    CanvasDocuments(
        CommandDispatcher& commands, VideoWatcher& videos, SessionCatalogModel& sessions, QObject* parent = nullptr);
    ~CanvasDocuments() override;

    Q_INVOKABLE [[nodiscard]] QString open(const QString& sessionId, const QString& key);
    [[nodiscard]] QString openVideo(const QString& sessionId, const QString& key, std::shared_ptr<VideoSink> sink);
    [[nodiscard]] CommandDispatcher& commands() const { return m_commands; }
    Q_INVOKABLE void send(const QString& pipe, const QString& frame);
    Q_INVOKABLE void close(const QString& pipe);
    void renew(const QString& pipe);
    void apply(const QJsonObject& event);
    void renewPipes();
    void reset();
    void closeAll();

signals:
    void opened(const QString& pipe);
    void received(const QString& pipe, const QString& frame);
    void lost(const QString& pipe, const QString& reason);
    void closed(const QString& pipe, const QString& reason);
    void resetAll();

private:
    struct Pipe {
        QString sessionId;
        QString key;
        PipeParts parts;
        std::shared_ptr<VideoSink> video;
        bool watched = false;
        bool registered = false;
    };

    QString openPipe(const QString& sessionId, const QString& key, std::shared_ptr<VideoSink> video);
    bool command(const QString& type, QJsonObject fields, const QString& requestId = {});
    void registerPipe(const QString& pipe, Pipe& open);
    void unwatch(const QString& pipe, Pipe& open);
    void remove(const QString& pipe);
    void observe();

    CommandDispatcher& m_commands;
    VideoWatcher& m_videos;
    SessionCatalogModel& m_sessions;
    QHash<QString, Pipe> m_pipes;
    QHash<QString, QString> m_opening;
};
}
