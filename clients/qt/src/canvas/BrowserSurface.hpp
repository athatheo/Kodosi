#pragma once

#include <QImage>

#include <memory>

class QQuickWindow;
class QSGNode;

namespace kodosi {
class BrowserSurface final {
public:
    static std::unique_ptr<BrowserSurface> open(quint32 process, quint32 context, quint32 revision);
    ~BrowserSurface();
    BrowserSurface(const BrowserSurface&) = delete;
    BrowserSurface& operator=(const BrowserSurface&) = delete;

    [[nodiscard]] QRect read(QImage& picture);

    static QSGNode* draw(QQuickWindow& window, QSGNode* previous, const QImage& picture, QRect changed, QRectF rect, qreal opacity);

private:
    BrowserSurface() = default;
    const uchar* m_view = nullptr;
    size_t m_length = 0;
    QSize m_size;
    quint32 m_generation = 0;
};
}
