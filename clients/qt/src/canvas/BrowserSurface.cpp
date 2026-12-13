#include "canvas/BrowserSurface.hpp"

#include <QQuickWindow>
#include <QSGImageNode>
#include <QSGOpacityNode>
#include <QSGTexture>
#include <rhi/qrhi.h>

#include <atomic>
#include <cstring>
#include <utility>

#ifdef Q_OS_WIN
#include <qt_windows.h>
#else
#include <fcntl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>
#endif

namespace kodosi {
namespace {
// libs/browser/engine/src/pixels.rs publishes a generation only after filling
// its slot. The mapping never changes dimensions and has no file on disk.
struct Header {
    quint32 magic;
    quint16 width;
    quint16 height;
    quint32 revision;
    quint32 generation;
    quint32 rows[2];
};
static_assert(sizeof(Header) == 24 && std::atomic_ref<const quint32>::is_always_lock_free);
constexpr size_t maxPixels = 4096 * 2304;

class PageTexture final : public QSGTexture {
public:
    explicit PageTexture(std::unique_ptr<QRhiTexture> texture)
        : m_texture(std::move(texture))
    {
    }

    [[nodiscard]] qint64 comparisonKey() const override
    {
        return static_cast<qint64>(reinterpret_cast<quintptr>(m_texture.get()));
    }
    [[nodiscard]] QRhiTexture* rhiTexture() const override { return m_texture.get(); }
    [[nodiscard]] QSize textureSize() const override { return m_texture->pixelSize(); }
    [[nodiscard]] bool hasAlphaChannel() const override { return true; }
    [[nodiscard]] bool hasMipmaps() const override { return false; }

    void stage(const QImage& picture, QRect changed)
    {
        // Qt can skip drawing a covered item. The latest image contains
        // everything that changed since the last successful upload.
        m_picture = picture;
        m_changed |= changed;
    }

    void commitTextureOperations(QRhi*, QRhiResourceUpdateBatch* updates) override
    {
        if (m_picture.isNull())
            return;
        QRhiTextureSubresourceUploadDescription upload(m_picture);
        upload.setSourceTopLeft(m_changed.topLeft());
        upload.setSourceSize(m_changed.size());
        upload.setDestinationTopLeft(m_changed.topLeft());
        updates->uploadTexture(m_texture.get(), QRhiTextureUploadEntry(0, 0, upload));
        m_picture = {};
        m_changed = {};
    }

private:
    std::unique_ptr<QRhiTexture> m_texture;
    QImage m_picture;
    QRect m_changed;
};

QSGTexture* pageTexture(QQuickWindow& window, const QImage& picture)
{
    if (auto* rhi = window.rhi(); rhi && rhi->isTextureFormatSupported(QRhiTexture::BGRA8)) {
        std::unique_ptr<QRhiTexture> texture(rhi->newTexture(QRhiTexture::BGRA8, picture.size()));
        if (texture && texture->create()) {
            auto* page = new PageTexture(std::move(texture));
            page->stage(picture, picture.rect());
            return page;
        }
    }
    return window.createTextureFromImage(picture);
}

class BrowserNode final : public QSGOpacityNode {
public:
    explicit BrowserNode(QSGImageNode* image)
        : page(image)
    {
        page->setOwnsTexture(true);
        page->setFiltering(QSGTexture::Linear);
        appendChildNode(page);
    }

    QSGImageNode* const page;
};
}

std::unique_ptr<BrowserSurface> BrowserSurface::open(quint32 process, quint32 context, quint32 revision)
{
    if (process == 0 || revision == 0)
        return {};
    std::unique_ptr<BrowserSurface> mapping(new BrowserSurface);
#ifdef Q_OS_WIN
    HANDLE engine = OpenProcess(PROCESS_DUP_HANDLE, FALSE, process);
    if (!engine)
        return {};
    HANDLE copy = nullptr;
    const auto source = reinterpret_cast<HANDLE>(static_cast<quintptr>(context));
    const bool opened = DuplicateHandle(engine, source, GetCurrentProcess(), &copy, FILE_MAP_READ, FALSE, 0);
    CloseHandle(engine);
    if (!opened)
        return {};
    mapping->m_view = static_cast<const uchar*>(MapViewOfFile(copy, FILE_MAP_READ, 0, 0, 0));
    CloseHandle(copy);
    MEMORY_BASIC_INFORMATION info {};
    if (!mapping->m_view || !VirtualQuery(mapping->m_view, &info, sizeof(info)))
        return {};
    mapping->m_length = info.RegionSize;
#else
    const auto path = QByteArray("/proc/") + QByteArray::number(process) + "/fd/" + QByteArray::number(context);
    const int fd = ::open(path.constData(), O_RDONLY | O_CLOEXEC | O_NONBLOCK);
    if (fd < 0)
        return {};
    struct stat file {};
    const int seals = fcntl(fd, F_GET_SEALS);
    const int required = F_SEAL_SHRINK | F_SEAL_GROW | F_SEAL_SEAL;
    if (seals >= 0 && (seals & required) == required && fstat(fd, &file) == 0 && S_ISREG(file.st_mode)
        && file.st_uid == geteuid() && file.st_size > 0 && static_cast<size_t>(file.st_size) <= sizeof(Header) + maxPixels * 8) {
        mapping->m_length = static_cast<size_t>(file.st_size);
        const auto* view = mmap(nullptr, mapping->m_length, PROT_READ, MAP_SHARED, fd, 0);
        if (view != MAP_FAILED)
            mapping->m_view = static_cast<const uchar*>(view);
    }
    close(fd);
#endif
    if (!mapping->m_view || mapping->m_length < sizeof(Header))
        return {};
    const auto* header = reinterpret_cast<const Header*>(mapping->m_view);
    // A delayed state can name a descriptor now owned by a different window.
    const quint32 width = header->width;
    const quint32 height = header->height;
    if (header->magic != 0x3347424b || header->revision != revision || !width || !height || width > 8192
        || height > 8192 || width * height > maxPixels || sizeof(Header) + width * height * 8 > mapping->m_length)
        return {};
    mapping->m_size = QSize(static_cast<int>(width), static_cast<int>(height));
    return mapping;
}

BrowserSurface::~BrowserSurface()
{
    if (!m_view)
        return;
#ifdef Q_OS_WIN
    UnmapViewOfFile(m_view);
#else
    munmap(const_cast<uchar*>(m_view), m_length);
#endif
}

QRect BrowserSurface::read(QImage& picture)
{
    const auto* header = reinterpret_cast<const Header*>(m_view);
    const std::atomic_ref<const quint32> generation(header->generation);
    const auto version = generation.load(std::memory_order_acquire);
    if (version == m_generation)
        return {};
    const auto stride = m_size.width() * 4;
    const auto slot = version & 1U;
    const auto* pixels = m_view + sizeof(Header) + slot * stride * m_size.height();
    auto changed = QRect(QPoint(), m_size);
    if (m_generation && version == m_generation + 1 && picture.size() == m_size && picture.format() == QImage::Format_ARGB32_Premultiplied
        && picture.bytesPerLine() == stride) {
        const auto rows = std::atomic_ref<const quint32>(header->rows[slot]).load(std::memory_order_relaxed);
        const int start = rows & 0xffff;
        const int end = rows >> 16;
        if (start < end && end <= m_size.height())
            changed = QRect(0, start, m_size.width(), end - start);
    }
    // Validate a small patch before touching the last good picture. For a
    // large change or a picture still in use, one fresh copy costs less.
    const bool patch = changed.height() * 2 < m_size.height() && picture.isDetached();
    const auto frame = QImage(pixels, m_size.width(), m_size.height(), stride, QImage::Format_ARGB32_Premultiplied);
    auto copy = patch ? frame.copy(changed) : frame.copy();
    std::atomic_thread_fence(std::memory_order_acquire);
    if (generation.load(std::memory_order_relaxed) != version || copy.isNull())
        return {};
    if (patch)
        std::memcpy(picture.scanLine(changed.y()), copy.constBits(), static_cast<size_t>(copy.sizeInBytes()));
    else
        picture = std::move(copy);
    m_generation = version;
    return changed;
}

QSGNode* BrowserSurface::draw(QQuickWindow& window, QSGNode* previous, const QImage& picture, QRect changed, QRectF rect, qreal opacity)
{
    auto* node = dynamic_cast<BrowserNode*>(previous);
    if (!node) {
        delete previous;
        auto* image = window.createImageNode();
        if (!image)
            return nullptr;
        node = new BrowserNode(image);
        changed = picture.rect();
    }
    if (!changed.isEmpty()) {
        auto* page = node->page;
        auto* current = dynamic_cast<PageTexture*>(page->texture());
        if (current && current->textureSize() == picture.size()) {
            current->stage(picture, changed);
            page->markDirty(QSGNode::DirtyMaterial);
        } else if (auto* next = pageTexture(window, picture)) {
            page->setTexture(next);
        } else {
            delete node;
            return nullptr;
        }
    }
    node->page->setRect(rect);
    node->setOpacity(opacity);
    return node;
}
}
