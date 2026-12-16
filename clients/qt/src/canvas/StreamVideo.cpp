#include "canvas/StreamVideo.hpp"
#include "canvas/BrowserSound.hpp"
#include "canvas/BrowserSurface.hpp"
#include "canvas/VideoDecoder.hpp"
#include "canvas/VideoNode.hpp"
#include "presentation/CanvasDocuments.hpp"
#include "presentation/CanvasModel.hpp"

#include <kodosi_runtime.h>

#include <QClipboard>
#include <QCoreApplication>
#include <QGuiApplication>
#include <QHash>
#include <QJsonArray>
#include <QJsonDocument>
#include <QPainter>
#include <QQuickWindow>
#include <QRegion>
#include <QThreadPool>
#include <QTimer>
#include <QtEndian>

#include <algorithm>
#include <atomic>
#include <chrono>
#include <mutex>
#include <utility>

namespace kodosi {
namespace {
static_assert(static_cast<int>(VideoCodec::H264) == KODOSI_VIDEO_H264
    && static_cast<int>(VideoCodec::Hevc) == KODOSI_VIDEO_HEVC);
constexpr char messageTag = 0;
constexpr std::chrono::milliseconds gpuWait { 500 };
constexpr int settleWait = 250;
constexpr qsizetype mostTyped = 16 * 1024;
constexpr int mostWaitingStates = 64;
constexpr qsizetype mostWaitingStateBytes = 8 * 1024 * 1024;
constexpr qsizetype mostKeptBytes = 64 * 1024 * 1024;

int viewerModifiers(int modifiers)
{
    return (modifiers & Qt::AltModifier ? 1 : 0) | (modifiers & Qt::ControlModifier ? 2 : 0)
        | (modifiers & Qt::MetaModifier ? 4 : 0) | (modifiers & Qt::ShiftModifier ? 8 : 0);
}

template <typename Done>
void copyIntoMemory(std::shared_ptr<const VideoFrame> frame, QObject& owner, Done done)
{
    QThreadPool::globalInstance()->start([owner = QPointer(&owner), frame = std::move(frame), done = std::move(done)] {
        auto copy = inMemory(frame);
        QMetaObject::invokeMethod(QCoreApplication::instance(), [owner, frame, copy = std::move(copy), done] {
            if (owner)
                done(frame, copy);
        });
    });
}
}

struct Picture {
    std::shared_ptr<const VideoFrame> frame;
    std::optional<QRectF> region;
};

struct Patch {
    QRect rect;
    QImage pixels;
    QRegion clip;
};

struct Shown {
    Picture picture;
    std::optional<bool> stale;
    bool reset = false;
    QList<Patch> patches;

    [[nodiscard]] bool empty() const { return !picture.frame && !stale && patches.isEmpty(); }
};

static QSize detailSize(QByteArrayView bytes)
{
    return { qFromBigEndian<quint16>(bytes.data() + 6), qFromBigEndian<quint16>(bytes.data() + 8) };
}

static QRect detailRect(QByteArrayView bytes, qsizetype offset)
{
    const auto* r = bytes.data() + offset;
    return { qFromBigEndian<quint16>(r), qFromBigEndian<quint16>(r + 2), qFromBigEndian<quint16>(r + 4),
        qFromBigEndian<quint16>(r + 6) };
}

class VideoStream final : public QObject, public VideoSink {
    Q_OBJECT

public:
    bool take(const Frame& frame) noexcept override
    {
        auto* decoder = decoderFor(frame.codec, frame.key);
        auto decoded = decoder != nullptr ? decoder->decode(frame.data)
                                          : std::expected<std::shared_ptr<VideoFrame>, int>(std::unexpect, 0);
        if (!decoded) {
            if (frame.key && decoder != nullptr && decoder->onGpu()) {
                if (const auto gpu = videoGpu(); gpu && !gpu->failed.exchange(true))
                    qCWarning(kodosiVideo) << "This GPU cannot decode the stream, so video decodes in software";
            }
            m_decoder.reset();
            return false;
        }
        if (*decoded)
            show({ std::move(*decoded), frame.region });
        return true;
    }

    void detail(QByteArrayView update) noexcept override
    {
        if (update.size() < 10 || update[0] != 8)
            return;
        if (update[1] == 1 || update[1] == 2) {
            std::lock_guard lock(m_showing);
            m_damage = update.toByteArray();
            return;
        }
        if (update.size() <= 18)
            return;
        const QRect area = detailRect(update, 10);
        const auto size = detailSize(update);
        if (!QRect(QPoint(), size).contains(area) || qint64(area.width()) * area.height() > 65536)
            return;
        QRegion clip;
        qsizetype start = 18;
        if (update[1] == 3) {
            if (update.size() <= 20)
                return;
            start = 20 + 8 * qFromBigEndian<quint16>(update.data() + 18);
            if (start == 20 || start >= update.size())
                return;
            for (qsizetype at = 20; at < start; at += 8) {
                const QRect part = detailRect(update, at).translated(area.topLeft());
                if (!part.isValid() || !area.contains(part))
                    return;
                clip += part;
            }
        } else if (update[1] != 0) {
            return;
        }
        auto pixels = QImage::fromData(update.sliced(start), "PNG");
        if (pixels.isNull() || pixels.size() != area.size())
            return;
        bool waking = false;
        {
            std::lock_guard lock(m_showing);
            if (!m_pictured || m_size != size || m_shown.patches.size() >= 256)
                return;
            waking = m_shown.empty();
            m_shown.patches.append({ area, std::move(pixels), std::move(clip) });
        }
        if (waking)
            emit pictureReady();
    }

    void hand(QByteArrayView message) noexcept override
    {
        // Each wake reads the newest complete page. Keep motion out of the
        // queue of state changes even while the GUI thread is busy.
        if (message == QByteArrayView(R"({"paint":true})")) {
            if (!m_paintPending.exchange(true))
                emit layerReady();
            return;
        }
        if (m_behind.load())
            return;
        if (const auto waiting = m_waitingStates.load(); waiting >= mostWaitingStates
            || (waiting > 0 && m_waitingStateBytes.load() > mostWaitingStateBytes - message.size())) {
            m_behind = true;
            m_stateGeneration.fetch_add(1);
            emit fellBehind();
            return;
        }
        m_waitingStates.fetch_add(1);
        m_waitingStateBytes.fetch_add(message.size());
        emit received(m_stateGeneration.load(), message.toByteArray());
    }

    void stale(bool stale) noexcept override
    {
        bool waking = false;
        {
            std::lock_guard lock(m_showing);
            if (!stale && !m_pictured)
                return;
            waking = m_shown.empty();
            m_shown.stale = stale;
        }
        if (waking)
            emit pictureReady();
    }

    void listen(std::shared_ptr<BrowserSound> sound) { m_listener.store(std::move(sound)); }

    void sound(std::uint32_t stream, std::span<const std::int16_t> samples) noexcept override
    {
        if (const auto listener = m_listener.load(); listener && listener->stream == stream && listener->push(samples))
            emit soundReady(stream);
    }

    Shown takeShown()
    {
        std::lock_guard lock(m_showing);
        return std::exchange(m_shown, {});
    }

    void forget()
    {
        m_decoder.reset();
        m_stateGeneration.fetch_add(1);
        m_behind = false;
        std::lock_guard lock(m_showing);
        m_shown = {};
        m_damage.clear();
        m_size = {};
        m_pictured = false;
    }

    void caughtUp() { m_behind = false; }
    void readingLayer() { m_paintPending = false; }

    bool tookState(quint64 generation, qsizetype bytes)
    {
        m_waitingStates.fetch_sub(1);
        m_waitingStateBytes.fetch_sub(bytes);
        return generation == m_stateGeneration.load();
    }

signals:
    void received(quint64 generation, const QByteArray& message);
    void pictureReady();
    void layerReady();
    void soundReady(quint32 stream);
    void fellBehind();

private:
    VideoDecoder* decoderFor(quint8 wire, bool key)
    {
        if (wire > static_cast<quint8>(VideoCodec::Hevc))
            return nullptr;
        const auto codec = static_cast<VideoCodec>(wire);
        const auto gpu = videoGpu();
        const bool current
            = m_decoder && m_decoder->codec() == codec && (!m_decoder->onGpu() || (gpu && gpu->decodes(codec)));
        if (!current && key)
            m_decoder = VideoDecoder::open(codec, gpu);
        else if (!current)
            return nullptr;
        return m_decoder.get();
    }

    void show(Picture picture)
    {
        bool waking = false;
        {
            std::lock_guard lock(m_showing);
            waking = m_shown.empty();
            const auto size = picture.frame->size();
            // Frames can coalesce before the GUI wakes. Keep every intervening
            // clear in order, but only the last decoded video picture.
            if (size != m_size || m_damage.size() < 10 || m_damage[1] != 1 || detailSize(m_damage) != size
                || m_shown.patches.size() + (m_damage.size() - 10) / 8 > 512) {
                m_shown.reset = true;
                m_shown.patches.clear();
            } else {
                for (qsizetype at = 10; at + 8 <= m_damage.size(); at += 8)
                    m_shown.patches.append(Patch { detailRect(m_damage, at), {}, {} });
            }
            m_damage.clear();
            m_size = size;
            m_shown.picture = std::move(picture);
            m_shown.stale.reset();
            m_pictured = true;
        }
        if (waking)
            emit pictureReady();
    }

    std::atomic<std::shared_ptr<BrowserSound>> m_listener;
    std::unique_ptr<VideoDecoder> m_decoder;
    std::mutex m_showing;
    Shown m_shown;
    QByteArray m_damage;
    QSize m_size;
    bool m_pictured = false;
    std::atomic<bool> m_behind { false };
    std::atomic<bool> m_paintPending { false };
    std::atomic<int> m_waitingStates { 0 };
    std::atomic<qsizetype> m_waitingStateBytes { 0 };
    std::atomic<quint64> m_stateGeneration { 0 };
};

class KeptFeeds final : public QObject {
    Q_OBJECT

public:
    struct Feed {
        std::shared_ptr<const VideoFrame> still;
        std::optional<QRectF> region;
        QVariantMap view;
    };

    static KeptFeeds& of(CanvasModel& canvas)
    {
        if (auto* kept = canvas.findChild<KeptFeeds*>(QString(), Qt::FindDirectChildrenOnly))
            return *kept;
        return *new KeptFeeds(canvas);
    }

    void keep(const QString& sessionId, const QString& key, Feed feed)
    {
        if (!m_canvas.holds(sessionId, key))
            return;
        const auto id = feedId(sessionId, key);
        auto still = feed.still;
        m_order.removeOne(id);
        m_order.append(id);
        m_feeds.insert(id, std::move(feed));
        if (still && still->onGpu()) {
            copyIntoMemory(std::move(still), *this, [this, id](const auto& picture, const auto& copy) {
                const auto found = m_feeds.find(id);
                if (found != m_feeds.end() && found->still == picture)
                    found->still = copy;
            });
        }
        fit();
    }

    std::optional<Feed> take(const QString& sessionId, const QString& key)
    {
        const auto id = feedId(sessionId, key);
        m_order.removeOne(id);
        const auto found = m_feeds.find(id);
        if (found == m_feeds.end())
            return std::nullopt;
        auto feed = std::move(*found);
        m_feeds.erase(found);
        return feed;
    }

private:
    explicit KeptFeeds(CanvasModel& canvas)
        : QObject(&canvas)
        , m_canvas(canvas)
    {
        connect(&canvas, &CanvasModel::changed, this, &KeptFeeds::prune);
    }

    static QString feedId(const QString& sessionId, const QString& key) { return sessionId + QLatin1Char('\n') + key; }

    void prune()
    {
        for (const auto& id : QStringList(m_order)) {
            if (!m_canvas.holds(id.section(QLatin1Char('\n'), 0, 0), id.section(QLatin1Char('\n'), 1))) {
                m_feeds.remove(id);
                m_order.removeOne(id);
            }
        }
    }

    void fit()
    {
        qsizetype bytes = 0;
        for (auto id = m_order.crbegin(); id != m_order.crend(); ++id) {
            const auto found = m_feeds.find(*id);
            if (found == m_feeds.end() || !found->still)
                continue;
            const auto size = found->still->size();
            bytes += qsizetype(size.width()) * size.height() * 3 / 2;
            if (bytes > mostKeptBytes)
                found->still.reset();
        }
    }

    CanvasModel& m_canvas;
    QHash<QString, Feed> m_feeds;
    QStringList m_order;
};

StreamVideo::StreamVideo(const QString& key, QQuickItem* parent)
    : QQuickItem(parent)
    , m_key(key)
    , m_lastShowing(QStringLiteral("waiting"))
    , m_stream(std::make_shared<VideoStream>())
{
    setFlag(ItemHasContents);
    connect(m_stream.get(), &VideoStream::received, this, &StreamVideo::received, Qt::QueuedConnection);
    connect(m_stream.get(), &VideoStream::pictureReady, this, &StreamVideo::showPicture, Qt::QueuedConnection);
    connect(m_stream.get(), &VideoStream::soundReady, this, &StreamVideo::soundReady, Qt::QueuedConnection);
    connect(m_stream.get(), &VideoStream::fellBehind, this, &StreamVideo::fellBehind, Qt::QueuedConnection);
    if (m_key == QStringLiteral("browser")) {
        connect(m_stream.get(), &VideoStream::layerReady, this, [this] {
            m_stream->readingLayer();
            paintLayer();
        }, Qt::QueuedConnection);
        m_layerDeadline.setSingleShot(true);
        m_layerDeadline.setInterval(1500);
        connect(&m_layerDeadline, &QTimer::timeout, this, [this] {
            if (m_watching)
                watch(false);
        });
    }
    videoGpu();
    m_settle.setSingleShot(true);
    m_settle.setInterval(settleWait);
    connect(&m_settle, &QTimer::timeout, this, [this] {
        sendSize();
        settled();
    });
}

StreamVideo::~StreamVideo()
{
    keep();
    if (m_documents && !m_pipe.isEmpty())
        m_documents->close(m_pipe);
}

QObject* StreamVideo::documents() const
{
    return m_documents;
}

void StreamVideo::setDocuments(QObject* documents)
{
    m_documents = qobject_cast<CanvasDocuments*>(documents);
    if (!m_documents)
        return;
    connect(m_documents, &CanvasDocuments::opened, this, &StreamVideo::opened);
    connect(m_documents, &CanvasDocuments::lost, this, &StreamVideo::lost);
    connect(m_documents, &CanvasDocuments::closed, this, &StreamVideo::closed);
    join();
}

QObject* StreamVideo::canvas() const
{
    return m_canvas;
}

void StreamVideo::setCanvas(QObject* canvas)
{
    m_canvas = qobject_cast<CanvasModel*>(canvas);
    if (!m_canvas)
        return;
    connect(m_canvas, &CanvasModel::videoChosen, this, &StreamVideo::chosen);
    takeUp();
}

void StreamVideo::setSessionId(const QString& sessionId)
{
    if (sessionId == m_sessionId)
        return;
    keep();
    leave();
    m_sessionId = sessionId;
    forgetTerminal();
    takeUp();
    join();
}

void StreamVideo::chosen(const QString& sessionId, const QString& section)
{
    if (sessionId == m_sessionId && section == m_key && m_watching)
        watch();
}

void StreamVideo::forgetTerminal()
{
    m_problem.clear();
    m_region.reset();
    m_live = false;
    m_tookUp = false;
    if (m_frame || !m_pixels.isNull()) {
        m_pixels = {};
        m_changedRows = {};
        m_frame.reset();
        update();
    }
    forget();
    restate();
}

void StreamVideo::componentComplete()
{
    QQuickItem::componentComplete();
    takeUp();
    join();
}

void StreamVideo::keep()
{
    if (!std::exchange(m_tookUp, false) || !m_canvas || windowOnly())
        return;
    KeptFeeds::of(*m_canvas).keep(m_sessionId, m_key, { .still = m_frame, .region = m_region, .view = kept() });
}

void StreamVideo::takeUp()
{
    if (m_tookUp || !m_canvas || m_sessionId.isEmpty() || !isComponentComplete())
        return;
    m_tookUp = true;
    auto feed = KeptFeeds::of(*m_canvas).take(m_sessionId, m_key);
    if (!feed)
        return;
    resume(feed->view);
    if (feed->still && !m_frame) {
        m_frame = std::move(feed->still);
        m_region = feed->region;
        update();
    }
    restate();
}

void StreamVideo::setWindowOnly(bool enabled)
{
    if (enabled && !isComponentComplete() && m_key == QStringLiteral("screen"))
        m_key = QStringLiteral("desktop-window");
}

void StreamVideo::setActive(bool active)
{
    if (active == m_active)
        return;
    m_active = active;
    if (active)
        join();
    else
        pause();
}

void StreamVideo::setOffline(bool offline)
{
    if (offline == m_offline)
        return;
    m_offline = offline;
    if (!offline && !m_problem.isEmpty())
        retry();
    restate();
}

void StreamVideo::join()
{
    if (!m_active || !watchable() || !m_documents || m_sessionId.isEmpty() || !m_pipe.isEmpty()
        || !isComponentComplete())
        return;
    m_pipe = m_documents->openVideo(m_sessionId, m_key, m_stream);
    if (!m_pipe.isEmpty())
        setProblem({});
}

void StreamVideo::leave()
{
    if (m_documents && !m_pipe.isEmpty())
        m_documents->close(m_pipe);
    m_stream->forget();
    m_detail = {};
    m_changedDetail = {};
    m_pipe.clear();
    stopWatching();
    m_live = false;
    restate();
}

void StreamVideo::pause()
{
    leave();
    if (m_frame && m_frame->onGpu()) {
        copyIntoMemory(m_frame, *this, [this](const auto& picture, const auto& copy) {
            if (m_frame == picture && copy) {
                m_frame = copy;
                update();
            }
        });
    }
}

void StreamVideo::stale()
{
    m_live = false;
    restate();
}

void StreamVideo::opened(const QString& pipe)
{
    if (pipe != m_pipe)
        return;
    m_holding = false;
    setProblem({});
    seated();
    watch();
}

void StreamVideo::watch(bool allowLayer)
{
    const bool layer = allowLayer && m_key == QStringLiteral("browser") && m_canvas && m_canvas->hostsSession(m_sessionId);
    if (!layer)
        stopLayer();
    else if (!m_layer && !m_layerDeadline.isActive())
        m_layerDeadline.start();
    m_sentSize = sizeMessage();
    m_watching = true;
    static bool waited = false;
    const auto gpu = videoGpu(layer || std::exchange(waited, true) ? std::chrono::milliseconds {} : gpuWait);
    const auto decoder = [&gpu](const QString& codec, VideoCodec decoded) {
        return QJsonObject { { QStringLiteral("codec"), codec },
            { QStringLiteral("detail"), true },
            { QStringLiteral("hardware"), gpu && gpu->decodes(decoded) } };
    };
    post({ { QStringLiteral("type"), QStringLiteral("watch") },
        { QStringLiteral("size"), m_sentSize },
        { QStringLiteral("decoders"),
            QJsonArray { decoder(QStringLiteral("h264"), VideoCodec::H264),
                decoder(QStringLiteral("hevc"), VideoCodec::Hevc) } },
        { QStringLiteral("anchors"), true },
        { QStringLiteral("layer"), layer },
        { QStringLiteral("opened"), m_canvas && m_canvas->takeChoice(m_sessionId, m_key) } });
}

void StreamVideo::received(quint64 generation, const QByteArray& message)
{
    if (!m_stream->tookState(generation, message.size()))
        return;
    auto state = QJsonDocument::fromJson(message).object();
    if (windowOnly() && state.contains(QStringLiteral("control"))) {
        const auto writer = state.value(QStringLiteral("generation")).toInteger();
        if (writer != m_generation) {
            m_generation = writer;
            m_fresh = false;
            if (writer != m_authorized)
                m_holding = false;
            if (writer > 0) {
                QTimer::singleShot(400, this, [this, writer] {
                    if (writer == m_generation && !m_fresh)
                        post({ { QStringLiteral("type"), QStringLiteral("keyframe") } });
                });
            }
        }
    }
    if (m_key == QStringLiteral("browser")) {
        if (m_layer || m_layerDeadline.isActive())
            layerState(state);
        state.remove(QStringLiteral("layer"));
        state.remove(QStringLiteral("layerProcess"));
        state.remove(QStringLiteral("layerRevision"));
    }
    take(state);
}

void StreamVideo::listen(std::shared_ptr<BrowserSound> sound)
{
    m_stream->listen(std::move(sound));
}

void StreamVideo::stopWatching()
{
    m_fresh = false;
    m_generation = 0;
    stopLayer();
    if (std::exchange(m_watching, false))
        emit watchEnded();
}

void StreamVideo::stopLayer()
{
    m_layerDeadline.stop();
    m_layer.reset();
    m_layerRevision.reset();
}

void StreamVideo::layerState(const QJsonObject& state)
{
    if (!m_watching || !m_canvas || !m_canvas->hostsSession(m_sessionId)) {
        stopLayer();
        return;
    }
    const auto revision = state.value(QStringLiteral("layerRevision")).toInteger(-1);
    if (revision <= 0 || m_layerRevision == revision)
        return;
    const auto process = state.value(QStringLiteral("layerProcess")).toInteger();
    const auto context = state.value(QStringLiteral("layer")).toInteger(-1);
    if (process <= 0 || process > UINT32_MAX || context < 0 || context > UINT32_MAX || revision > UINT32_MAX)
        return;
    // A resize can retire the descriptor before this message arrives. Keep
    // the displayed pixels and require a complete new picture before giving
    // up the video fallback.
    m_layer = BrowserSurface::open(
        static_cast<quint32>(process), static_cast<quint32>(context), static_cast<quint32>(revision));
    if (!m_layerDeadline.isActive())
        m_layerDeadline.start();
    if (!m_layer) {
        m_layerRevision.reset();
        return;
    }
    m_layerRevision = static_cast<quint32>(revision);
    paintLayer();
}

void StreamVideo::paintLayer()
{
    // CanvasBrowser makes the item visible only after its first picture.
    // The view's active binding stops the feed in pause().
    if (!m_layer)
        return;
    const auto changed = m_layer->read(m_pixels);
    if (changed.isEmpty())
        return;
    m_layerDeadline.stop();
    m_frame.reset();
    m_detail = {};
    m_changedDetail = {};
    m_region.reset();
    m_changedRows = (m_changedRows | changed) & m_pixels.rect();
    m_live = true;
    update();
    restate();
}

void StreamVideo::showPicture()
{
    auto [picture, stale, reset, patches] = m_stream->takeShown();
    if (picture.frame) {
        stopLayer();
        m_pixels = {};
        m_changedRows = {};
        const bool moved = picture.region != m_region;
        m_frame = std::move(picture.frame);
        m_region = picture.region;
        m_live = true;
        m_fresh = true;
        update();
        if (moved)
            this->moved();
    }
    if (reset) {
        m_detail = {};
        m_changedDetail = {};
    }
    if (m_frame && !patches.isEmpty()) {
        for (const auto& patch : patches) {
            if (m_detail.isNull()) {
                if (patch.pixels.isNull())
                    continue;
                m_detail = QImage(m_frame->size(), QImage::Format_ARGB32_Premultiplied);
                m_detail.fill(Qt::transparent);
                m_changedDetail = m_detail.rect();
            }
            QPainter painter(&m_detail);
            painter.setCompositionMode(QPainter::CompositionMode_Source);
            if (!patch.clip.isEmpty())
                painter.setClipRegion(patch.clip);
            if (patch.pixels.isNull())
                painter.fillRect(patch.rect, Qt::transparent);
            else
                painter.drawImage(patch.rect.topLeft(), patch.pixels);
            m_changedDetail |= patch.rect;
        }
        update();
    }
    // Beside a local picture the stream carries none, so its silence says
    // nothing about what this view shows.
    if (stale && !m_layer)
        m_live = !*stale;
    restate();
}

void StreamVideo::lost(const QString& pipe, const QString& reason)
{
    if (pipe != m_pipe)
        return;
    stopWatching();
    m_live = false;
    setProblem(reason);
    restate();
}

void StreamVideo::closed(const QString& pipe, const QString& reason)
{
    if (pipe != m_pipe)
        return;
    m_stream->forget();
    m_pipe.clear();
    stopWatching();
    m_live = false;
    setProblem(reason);
    restate();
}

void StreamVideo::retry()
{
    leave();
    setProblem({});
    join();
}

void StreamVideo::fellBehind()
{
    if (m_documents && !m_pipe.isEmpty()) {
        stopWatching();
        m_documents->renew(m_pipe);
    }
    m_stream->caughtUp();
}

QString StreamVideo::showing() const
{
    if (const auto reason = away(); !reason.isEmpty())
        return reason;
    if (!m_problem.isEmpty())
        return QStringLiteral("failed");
    if (m_frame || !m_pixels.isNull())
        return m_live ? QStringLiteral("live") : QStringLiteral("resting");
    return QStringLiteral("waiting");
}

QString StreamVideo::away() const
{
    return m_offline ? QStringLiteral("offline") : QString();
}

void StreamVideo::restate()
{
    if (auto now = showing(); now != m_lastShowing) {
        m_lastShowing = std::move(now);
        emit showingChanged();
    }
}

void StreamVideo::setProblem(const QString& problem)
{
    if (problem == m_problem)
        return;
    m_problem = problem;
    if (!problem.isEmpty())
        qCWarning(kodosiVideo).noquote() << "A canvas video stopped:" << problem;
    m_lastShowing = showing();
    emit showingChanged();
}

void StreamVideo::setRest(qreal rest)
{
    if (rest == m_rest)
        return;
    m_rest = rest;
    update();
    emit restChanged();
}

void StreamVideo::post(const QJsonObject& message, bool motion)
{
    if (!m_documents || m_pipe.isEmpty())
        return;
    QByteArray bytes(1, messageTag);
    bytes += QJsonDocument(message).toJson(QJsonDocument::Compact);
    m_documents->sendVideo(m_pipe, bytes, motion);
}

QJsonObject StreamVideo::sizeMessage() const
{
    const auto scale = QQuickItem::window() ? QQuickItem::window()->devicePixelRatio() : 1.0;
    return { { QStringLiteral("width"), qRound(width()) }, { QStringLiteral("height"), qRound(height()) },
        { QStringLiteral("scale"), scale } };
}

void StreamVideo::input(const QJsonObject& event)
{
    const auto kind = event.value(QStringLiteral("kind")).toString();
    const auto action = event.value(QStringLiteral("action")).toString();
    const bool releases = (kind == QStringLiteral("key") && action == QStringLiteral("up"))
        || (m_holding && kind == QStringLiteral("mouse") && action == QStringLiteral("release"));
    // The picture can stop in the middle of a drag. The button must still come up.
    if (!takesInput() && !(releases && (!windowOnly() || m_authorized > 0)))
        return;
    if (windowOnly() && !m_generation && kind == QStringLiteral("mouse") && action == QStringLiteral("move") && !m_holding)
        return;
    const bool motion = kind == QStringLiteral("mouse") && (action == QStringLiteral("move") || action == QStringLiteral("wheel"));
    if (windowOnly())
        post({ { QStringLiteral("type"), QStringLiteral("windowInput") }, { QStringLiteral("input"), event },
                 { QStringLiteral("generation"), m_authorized } }, motion);
    else
        post({ { QStringLiteral("type"), QStringLiteral("input") }, { QStringLiteral("input"), event } }, motion);
    if (kind == QStringLiteral("cancelInput")) {
        m_holding = false;
    } else if (kind == QStringLiteral("mouse")) {
        if (action == QStringLiteral("move") && event.value(QStringLiteral("button")).toString() == QStringLiteral("none"))
            return;
        if (action == QStringLiteral("press"))
            m_holding = true;
        else if (action == QStringLiteral("release"))
            m_holding = false;
    }
    sendSize();
}

void StreamVideo::sendSize()
{
    const auto size = sizeMessage();
    if (m_holding || size == m_sentSize)
        return;
    m_sentSize = size;
    post({ { QStringLiteral("type"), QStringLiteral("size") }, { QStringLiteral("size"), size } });
}

void StreamVideo::step(const QVariantMap& input)
{
    this->input(QJsonObject::fromVariantMap(input));
}

void StreamVideo::pointer(const QString& action, qreal x, qreal y, int button, int clicks, int modifiers)
{
    const auto at = streamPoint(QPointF(x, y), m_holding);
    if (!at)
        return;
    const bool moving = action == QStringLiteral("move");
    const auto name = button == Qt::LeftButton ? QStringLiteral("left")
        : button == Qt::RightButton            ? QStringLiteral("right")
        : button == Qt::MiddleButton           ? QStringLiteral("middle")
                                               : QStringLiteral("none");
    input({ { QStringLiteral("kind"), QStringLiteral("mouse") }, { QStringLiteral("action"), action },
        { QStringLiteral("x"), at->x() }, { QStringLiteral("y"), at->y() }, { QStringLiteral("button"), name },
        { QStringLiteral("clicks"), moving ? 0 : std::clamp(clicks, 0, 3) },
        { QStringLiteral("modifiers"), viewerModifiers(modifiers) } });
}

void StreamVideo::wheel(qreal x, qreal y, QPoint pixels, QPoint angle, int phase, int modifiers)
{
    const auto at = streamPoint(QPointF(x, y), false);
    if (!at)
        return;
    const bool notch = phase == Qt::NoScrollPhase && !angle.isNull();
    const auto delta = notch || pixels.isNull() ? angle * 100 / 120 : pixels;
    input({ { QStringLiteral("kind"), QStringLiteral("mouse") }, { QStringLiteral("action"), QStringLiteral("wheel") },
        { QStringLiteral("x"), at->x() }, { QStringLiteral("y"), at->y() }, { QStringLiteral("deltaX"), -delta.x() },
        { QStringLiteral("deltaY"), -delta.y() }, { QStringLiteral("modifiers"), viewerModifiers(modifiers) } });
}

bool StreamVideo::key(int key, const QString& text, int modifiers, bool down)
{
    const bool command = modifiers & (Qt::ControlModifier | Qt::AltModifier | Qt::MetaModifier);
    const auto printable = !text.isEmpty() && std::ranges::all_of(text, [](QChar character) { return character.isPrint(); });
    if (!CanvasModel::viewerKey(key)) {
        if (down && printable && !command)
            type(text);
        return down && printable && !command;
    }
    QString typed = printable ? text : QString {};
    if (key >= Qt::Key_A && key <= Qt::Key_Z && !printable)
        typed = modifiers & Qt::ShiftModifier ? QChar(u'A' + (key - Qt::Key_A)) : QChar(u'a' + (key - Qt::Key_A));
    else if (key >= Qt::Key_0 && key <= Qt::Key_9 && !printable)
        typed = QChar(u'0' + (key - Qt::Key_0));
    press(key, typed, down, modifiers);
    return true;
}

void StreamVideo::press(int key, const QString& typed, bool down, int modifiers)
{
    const auto found = CanvasModel::viewerKey(key);
    const bool command = modifiers & (Qt::ControlModifier | Qt::AltModifier | Qt::MetaModifier);
    QString text;
    if (down && found->code == QStringLiteral("Space"))
        text = QStringLiteral(" ");
    else if (down && found->named == QStringLiteral("Enter"))
        text = QStringLiteral("\r");
    else if (down && found->named.isEmpty() && !command)
        text = typed;
    QJsonObject event { { QStringLiteral("kind"), QStringLiteral("key") },
        { QStringLiteral("action"), down ? QStringLiteral("down") : QStringLiteral("up") },
        { QStringLiteral("key"), found->named.isEmpty() ? typed : found->named }, { QStringLiteral("code"), found->code },
        { QStringLiteral("keyCode"), found->windows }, { QStringLiteral("modifiers"), viewerModifiers(modifiers) } };
    if (!text.isEmpty())
        event.insert(QStringLiteral("text"), text);
    input(event);
}

void StreamVideo::type(const QString& text)
{
    if (!text.isEmpty())
        input({ { QStringLiteral("kind"), QStringLiteral("text") }, { QStringLiteral("text"), text.left(mostTyped) } });
}

void StreamVideo::paste()
{
    type(QGuiApplication::clipboard()->text());
}

QSize StreamVideo::pictureSize() const
{
    return m_frame ? m_frame->size() : m_pixels.size();
}

QRectF StreamVideo::pictureRect() const
{
    const auto picture = QSizeF(pictureSize()).scaled(size(), Qt::KeepAspectRatio);
    return QRectF(QPointF((width() - picture.width()) / 2, (height() - picture.height()) / 2), picture);
}

QSGNode* StreamVideo::updatePaintNode(QSGNode* node, UpdatePaintNodeData*)
{
    if (!m_pixels.isNull() && window())
        return BrowserSurface::draw(*window(), node, m_pixels, std::exchange(m_changedRows, {}), pictureRect(), 1.0 - 0.5 * m_rest);
    auto* video = dynamic_cast<VideoNode*>(node);
    if (!video)
        delete node;
    if (!m_frame) {
        delete video;
        return nullptr;
    }
    if (video == nullptr)
        video = new VideoNode;
    video->show(m_frame, pictureRect(), static_cast<float>(m_rest));
    if (m_detail.isNull() || !window()) {
        delete video->firstChild();
    } else if (auto* overlay = BrowserSurface::draw(*window(), video->firstChild(), m_detail,
                   std::exchange(m_changedDetail, {}), pictureRect(), 1.0 - m_rest);
               overlay && !overlay->parent()) {
        video->appendChildNode(overlay);
    }
    return video;
}

void StreamVideo::geometryChange(const QRectF& next, const QRectF& previous)
{
    QQuickItem::geometryChange(next, previous);
    if (next.size() != previous.size())
        m_settle.start();
    update();
}

void StreamVideo::itemChange(ItemChange change, const ItemChangeData& value)
{
    QQuickItem::itemChange(change, value);
    if (change == ItemDevicePixelRatioHasChanged) {
        m_settle.start();
        update();
    }
}
}

#include "StreamVideo.moc"
