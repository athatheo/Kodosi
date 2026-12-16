#pragma once

#include "canvas/StreamVideo.hpp"

#include <QCache>
#include <QElapsedTimer>
#include <QImage>
#include <QVariantList>
#include <QVariantMap>

namespace kodosi {
struct CursorPicture {
    QSize pixels;
    int scale = 1;
    QPoint hotspot;
};

// Wayland compositors disconnect the app when a cursor's scale is not an integer that divides its size.
[[nodiscard]] CursorPicture cursorPicture(QSizeF points, QPointF hotspot, qreal deviceScale);

class ScreenVideo : public StreamVideo {
    Q_OBJECT
    Q_PROPERTY(QVariantList displays READ displays NOTIFY sourcesChanged FINAL)
    Q_PROPERTY(QVariantList windows READ windows NOTIFY sourcesChanged FINAL)
    Q_PROPERTY(QVariantMap source READ source NOTIFY sourceChanged FINAL)
    Q_PROPERTY(QVariantMap access READ access NOTIFY accessChanged FINAL)
    Q_PROPERTY(bool shared READ shared WRITE setShared FINAL)
    Q_PROPERTY(bool zoomed READ zoomed NOTIFY placed FINAL)
    Q_PROPERTY(bool follows READ follows NOTIFY placed FINAL)
    Q_PROPERTY(QVariantMap computerPointer READ computerPointer NOTIFY computerPointerChanged FINAL)
    Q_PROPERTY(QVariantMap windowMark READ windowMark NOTIFY windowMarkChanged FINAL)
    Q_PROPERTY(QRectF windowFrame READ windowFrame NOTIFY placed FINAL)

public:
    explicit ScreenVideo(QQuickItem* parent = nullptr);
    ~ScreenVideo() override;

    [[nodiscard]] QVariantList displays() const { return m_displays; }
    [[nodiscard]] QVariantList windows() const { return m_windows; }
    [[nodiscard]] QVariantMap source() const { return m_source; }
    [[nodiscard]] QVariantMap access() const { return m_access; }
    [[nodiscard]] bool shared() const { return m_shared; }
    void setShared(bool shared);
    [[nodiscard]] bool zoomed() const { return m_zoom > 1; }
    [[nodiscard]] bool follows() const { return !m_control; }
    [[nodiscard]] QVariantMap computerPointer() const;
    [[nodiscard]] QVariantMap windowMark() const { return m_windowMark; }
    [[nodiscard]] QRectF windowFrame() const { return pictureRect(); }

    Q_INVOKABLE void zoom(qreal factor, qreal x, qreal y);
    Q_INVOKABLE bool pan(qreal dx, qreal dy);
    Q_INVOKABLE void showWhole();
    Q_INVOKABLE void followMark();
    Q_INVOKABLE void show(const QString& kind, qint64 id);
    Q_INVOKABLE void giveClipboard();

signals:
    void sourcesChanged();
    void sourceChanged();
    void accessChanged();
    void computerPointerChanged();
    void windowMarkChanged();
    void placed();
    void copied();

protected:
    void take(const QJsonObject& message) override;
    [[nodiscard]] std::optional<QPointF> streamPoint(QPointF point, bool clamped) const override;
    [[nodiscard]] QRectF pictureRect() const override;
    [[nodiscard]] bool takesInput() const override;
    [[nodiscard]] QString away() const override;
    [[nodiscard]] bool watchable() const override { return m_shared; }
    [[nodiscard]] QVariantMap kept() const override;
    void resume(const QVariantMap& kept) override;
    void forget() override;
    void seated() override;
    void settled() override;
    void moved() override;

private:
    struct Shape {
        QString address;
        QImage picture;
        QPointF hotspot;
        QSizeF size;
    };

    void takeShape(const QVariantMap& shape);
    void followShape();
    [[nodiscard]] std::optional<QRectF> look() const;
    [[nodiscard]] std::optional<QRectF> ownLook() const;
    [[nodiscard]] qreal fit() const;
    [[nodiscard]] std::optional<QRectF> shownRegion() const;
    [[nodiscard]] QPointF viewPoint(QPointF point, const QRectF& look) const;
    void looked();
    void sendLook(bool claim = false);

    QVariantList m_displays;
    QVariantList m_windows;
    QVariantMap m_source;
    QVariantMap m_access;
    bool m_shared = true;
    QString m_away;
    bool m_control = true;
    QSizeF m_sourceSize;
    QVariantMap m_pointerAt;
    QVariantMap m_windowMark;
    QCache<quint64, Shape> m_shapes { 256 };
    std::optional<quint64> m_cursorShape;
    qreal m_zoom = 1;
    QPointF m_center;
    std::optional<QRectF> m_sentLook;
    QElapsedTimer m_lookSent;
    QTimer m_looking;
};
}
