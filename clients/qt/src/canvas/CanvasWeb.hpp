#pragma once

#include <QObject>
#include <QtWebEngineQuick/QQuickWebEngineProfile>

namespace kodosi {
class CanvasFiles;

class CanvasWeb final : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool available READ available CONSTANT FINAL)
    Q_PROPERTY(QQuickWebEngineProfile* viewProfile READ viewProfile CONSTANT FINAL)

public:
    explicit CanvasWeb(CanvasFiles& files, QObject* parent = nullptr);

    static void registerScheme();
    [[nodiscard]] bool available() const { return m_available; }
    [[nodiscard]] QQuickWebEngineProfile* viewProfile();
    Q_INVOKABLE bool preparePage(QQuickWebEngineProfile* profile);
    Q_INVOKABLE bool prepareCode(QQuickWebEngineProfile* profile);

private:
    CanvasFiles& m_files;
    QQuickWebEngineProfile* m_viewProfile = nullptr;
    bool m_available = false;
};
}
