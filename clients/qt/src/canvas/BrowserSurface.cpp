#include "canvas/BrowserSurface.hpp"

#include <atomic>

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
};
static_assert(sizeof(Header) == 16 && std::atomic_ref<const quint32>::is_always_lock_free);
constexpr size_t maxPixels = 4096 * 2304;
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
    if (header->magic != 0x3247424b || header->revision != revision || !width || !height || width > 8192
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

QImage BrowserSurface::next()
{
    const auto* header = reinterpret_cast<const Header*>(m_view);
    const std::atomic_ref<const quint32> generation(header->generation);
    const auto version = generation.load(std::memory_order_acquire);
    if (version == m_generation)
        return {};
    const auto stride = m_size.width() * 4;
    const auto* pixels = m_view + sizeof(Header) + (version & 1U) * stride * m_size.height();
    const auto image = QImage(pixels, m_size.width(), m_size.height(), stride, QImage::Format_ARGB32_Premultiplied).copy();
    std::atomic_thread_fence(std::memory_order_acquire);
    if (generation.load(std::memory_order_relaxed) != version)
        return {};
    m_generation = version;
    return image;
}
}
