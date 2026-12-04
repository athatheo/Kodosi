#pragma once

#include <QAbstractNativeEventFilter>
#include <QColor>
#include <QObject>

class QWindow;

namespace kodosi {

// Created before the window restores its saved geometry.
class WindowFrame final : public QObject, public QAbstractNativeEventFilter {
    Q_OBJECT

public:
    explicit WindowFrame(QWindow& window);
    ~WindowFrame() override;

    void setColor(const QColor& color);
    void setOnTop(bool onTop);
    bool nativeEventFilter(const QByteArray& eventType, void* message, qintptr* result) override;

private:
    QWindow& m_window;
    void* m_handle = nullptr;
    QColor m_color = Qt::black;

    void alignClient();
    [[nodiscard]] bool fitClient(void* parameters) const;
    [[nodiscard]] qintptr hitTest(int x, int y) const;
    void paint() const;
};

}
