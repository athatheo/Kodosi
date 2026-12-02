#pragma once

#include <QObject>
#include <QtWebEngineQuick/QQuickWebEngineProfile>

namespace kodosi {
class CanvasModel;

class CanvasWeb final : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool available READ available CONSTANT FINAL)
    Q_PROPERTY(QQuickWebEngineProfile* viewProfile READ viewProfile CONSTANT FINAL)

public:
    explicit CanvasWeb(CanvasModel& canvas, QObject* parent = nullptr);

    static void registerScheme();
    [[nodiscard]] bool available() const { return m_available; }
    [[nodiscard]] QQuickWebEngineProfile* viewProfile();
    Q_INVOKABLE QQuickWebEngineProfile* pageProfile(QObject* view);

private:
    CanvasModel& m_canvas;
    QQuickWebEngineProfile* m_viewProfile = nullptr;
    bool m_available = false;
};
}
