#pragma once

#include <QImage>

#include <memory>

class QQuickWindow;
class QSGNode;

namespace kodosi {
// Read-only view of an anonymous mapping owned by the local browser engine.
class BrowserSurface final {
public:
    static std::unique_ptr<BrowserSurface> open(quint32 process, quint32 context, quint32 revision);
    ~BrowserSurface();
    BrowserSurface(const BrowserSurface&) = delete;
    BrowserSurface& operator=(const BrowserSurface&) = delete;

    // Keep the last confirmed picture across calls. An empty rectangle
    // leaves it intact, including when a paint overtakes the copy.
    [[nodiscard]] QRect read(QImage& picture);

    // The render thread keeps its texture even when the live mapping closes.
    static QSGNode* draw(QQuickWindow& window, QSGNode* previous, const QImage& picture, QRect changed, QRectF rect, qreal opacity);

private:
    BrowserSurface() = default;
    const uchar* m_view = nullptr;
    size_t m_length = 0;
    QSize m_size;
    quint32 m_generation = 0;
};
}
