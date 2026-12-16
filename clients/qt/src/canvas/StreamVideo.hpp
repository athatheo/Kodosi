#pragma once

#include <QImage>
#include <QJsonObject>
#include <QPointer>
#include <QQuickItem>
#include <QTimer>
#include <QVariantMap>

#include <memory>
#include <optional>

namespace kodosi {
class BrowserSound;
class BrowserSurface;
class VideoFrame;
class VideoStream;
class CanvasDocuments;
class CanvasModel;

class StreamVideo : public QQuickItem {
    Q_OBJECT
    Q_PROPERTY(QObject* documents READ documents WRITE setDocuments FINAL)
    Q_PROPERTY(QObject* canvas READ canvas WRITE setCanvas FINAL)
    Q_PROPERTY(QString sessionId READ sessionId WRITE setSessionId FINAL)
    Q_PROPERTY(bool active READ active WRITE setActive FINAL)
    Q_PROPERTY(bool windowOnly READ windowOnly WRITE setWindowOnly FINAL)
    Q_PROPERTY(qint64 authorized READ authorized WRITE setAuthorized FINAL)
    Q_PROPERTY(bool offline READ offline WRITE setOffline FINAL)
    Q_PROPERTY(QString showing READ showing NOTIFY showingChanged FINAL)
    Q_PROPERTY(QString problem READ problem NOTIFY showingChanged FINAL)
    Q_PROPERTY(qreal rest READ rest WRITE setRest NOTIFY restChanged FINAL)

public:
    ~StreamVideo() override;

    [[nodiscard]] QObject* documents() const;
    void setDocuments(QObject* documents);
    [[nodiscard]] QObject* canvas() const;
    void setCanvas(QObject* canvas);
    [[nodiscard]] QString sessionId() const { return m_sessionId; }
    void setSessionId(const QString& sessionId);
    [[nodiscard]] bool active() const { return m_active; }
    void setActive(bool active);
    [[nodiscard]] bool windowOnly() const { return m_key == QStringLiteral("desktop-window"); }
    void setWindowOnly(bool enabled);
    [[nodiscard]] qint64 authorized() const { return m_authorized; }
    void setAuthorized(qint64 generation) { m_authorized = generation; }
    [[nodiscard]] bool offline() const { return m_offline; }
    void setOffline(bool offline);
    [[nodiscard]] QString showing() const;
    [[nodiscard]] QString problem() const { return m_problem; }
    [[nodiscard]] qreal rest() const { return m_rest; }
    void setRest(qreal rest);

    Q_INVOKABLE void pointer(const QString& action, qreal x, qreal y, int button, int clicks, int modifiers);
    Q_INVOKABLE void wheel(qreal x, qreal y, QPoint pixels, QPoint angle, int phase, int modifiers);
    Q_INVOKABLE bool key(int key, const QString& text, int modifiers, bool down);
    Q_INVOKABLE void paste();
    Q_INVOKABLE void step(const QVariantMap& input);
    Q_INVOKABLE void retry();

signals:
    void showingChanged();
    void restChanged();
    void watchEnded();
    void soundReady(quint32 stream);

protected:
    StreamVideo(const QString& key, QQuickItem* parent);

    virtual void take(const QJsonObject& message) = 0;
    [[nodiscard]] virtual std::optional<QPointF> streamPoint(QPointF point, bool clamped) const = 0;
    [[nodiscard]] virtual QRectF pictureRect() const;
    [[nodiscard]] virtual bool takesInput() const { return true; }
    [[nodiscard]] virtual QString away() const;
    [[nodiscard]] virtual bool watchable() const { return true; }
    [[nodiscard]] virtual QVariantMap kept() const { return {}; }
    virtual void resume(const QVariantMap&) { }
    virtual void forget() { }
    virtual void seated() { }
    virtual void settled() { }
    virtual void moved() { }

    void post(const QJsonObject& message, bool motion = false);
    void listen(std::shared_ptr<BrowserSound> sound);
    void join();
    void leave();
    void pause();
    void stale();
    void keep();
    void restate();
    [[nodiscard]] bool watching() const { return m_watching; }
    [[nodiscard]] bool acceptsWindowInput() const { return m_authorized > 0 && (!m_generation || m_generation == m_authorized); }
    [[nodiscard]] QSize pictureSize() const;
    [[nodiscard]] std::optional<QRectF> pictureRegion() const { return m_region; }

    QSGNode* updatePaintNode(QSGNode* node, UpdatePaintNodeData* data) override;
    void geometryChange(const QRectF& next, const QRectF& previous) override;
    void itemChange(ItemChange change, const ItemChangeData& value) override;
    void componentComplete() override;

private:
    void forgetTerminal();
    void takeUp();
    void chosen(const QString& sessionId, const QString& section);
    void opened(const QString& pipe);
    void watch(bool allowLayer = true);
    void stopWatching();
    void stopLayer();
    void layerState(const QJsonObject& state);
    void paintLayer();
    void received(quint64 generation, const QByteArray& message);
    void showPicture();
    void lost(const QString& pipe, const QString& reason);
    void closed(const QString& pipe, const QString& reason);
    void fellBehind();
    void setProblem(const QString& problem);
    void input(const QJsonObject& event);
    void sendSize();
    void press(int key, const QString& typed, bool down, int modifiers);
    void type(const QString& text);
    [[nodiscard]] QJsonObject sizeMessage() const;

    QString m_key;
    qint64 m_generation = 0;
    qint64 m_authorized = 0;
    bool m_fresh = false;
    QPointer<CanvasDocuments> m_documents;
    QPointer<CanvasModel> m_canvas;
    QString m_sessionId;
    QString m_pipe;
    bool m_active = false;
    bool m_offline = false;
    bool m_watching = false;
    bool m_tookUp = false;
    std::unique_ptr<BrowserSurface> m_layer;
    std::optional<quint32> m_layerRevision;
    QTimer m_layerDeadline;
    QImage m_pixels;
    QRect m_changedRows;
    QImage m_detail;
    QRect m_changedDetail;
    std::shared_ptr<const VideoFrame> m_frame;
    std::optional<QRectF> m_region;
    bool m_live = false;
    QTimer m_settle;
    QString m_problem;
    QString m_lastShowing;
    qreal m_rest = 0;
    QJsonObject m_sentSize;
    bool m_holding = false;
    std::shared_ptr<VideoStream> m_stream;
};
}
