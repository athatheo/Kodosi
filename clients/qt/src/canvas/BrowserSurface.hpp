#pragma once

#include <QImage>

#include <memory>

namespace kodosi {
// Read-only view of an anonymous mapping owned by the local browser engine.
class BrowserSurface final {
public:
    static std::unique_ptr<BrowserSurface> open(quint32 process, quint32 context, quint32 revision);
    ~BrowserSurface();
    BrowserSurface(const BrowserSurface&) = delete;
    BrowserSurface& operator=(const BrowserSurface&) = delete;

    [[nodiscard]] QImage next();

private:
    BrowserSurface() = default;
    const uchar* m_view = nullptr;
    size_t m_length = 0;
    QSize m_size;
    quint32 m_generation = 0;
};
}
