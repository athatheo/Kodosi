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
#include <QQuickWindow>
#include <QSGImageNode>
#include <QSGOpacityNode>
#include <QThreadPool>
#include <QTimer>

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

// This node lives on the render thread. A resize or a transition to
// resting changes its geometry or opacity without uploading the page again.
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
    qint64 picture = 0;
};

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

struct Shown {
    Picture picture;
    std::optional<bool> stale;
};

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

    void hand(QByteArrayView message) noexcept override
    {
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
            waking = !m_shown.picture.frame && !m_shown.stale;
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
        m_pictured = false;
    }

    void caughtUp() { m_behind = false; }

    bool tookState(quint64 generation, qsizetype bytes)
    {
        m_waitingStates.fetch_sub(1);
        m_waitingStateBytes.fetch_sub(bytes);
        return generation == m_stateGeneration.load();
    }

signals:
    void received(quint64 generation, const QByteArray& message);
    void pictureReady();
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
            waking = !m_shown.picture.frame && !m_shown.stale;
            m_shown = { .picture = std::move(picture), .stale = std::nullopt };
            m_pictured = true;
        }
        if (waking)
            emit pictureReady();
    }

    std::atomic<std::shared_ptr<BrowserSound>> m_listener;
    std::unique_ptr<VideoDecoder> m_decoder;
    std::mutex m_showing;
    Shown m_shown;
    bool m_pictured = false;
    std::atomic<bool> m_behind { false };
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
        m_layerPoll.setTimerType(Qt::PreciseTimer);
        m_layerPoll.setInterval(16);
        connect(&m_layerPoll, &QTimer::timeout, this, &StreamVideo::paintLayer);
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
    if (!std::exchange(m_tookUp, false) || !m_canvas)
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
    stopLayer();
    if (std::exchange(m_watching, false))
        emit watchEnded();
}

void StreamVideo::stopLayer()
{
    m_layerDeadline.stop();
    m_layerPoll.stop();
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
        m_layerPoll.stop();
        m_layerRevision.reset();
        return;
    }
    m_layerRevision = static_cast<quint32>(revision);
    if (!m_layerPoll.isActive())
        m_layerPoll.start();
    paintLayer();
}

void StreamVideo::paintLayer()
{
    // CanvasBrowser makes the item visible only after its first picture.
    // The view's active binding stops the feed and its timer in pause().
    if (!m_layer)
        return;
    auto image = m_layer->next();
    if (image.isNull())
        return;
    m_layerDeadline.stop();
    m_frame.reset();
    m_region.reset();
    m_pixels = std::move(image);
    m_live = true;
    update();
    restate();
}

void StreamVideo::showPicture()
{
    auto [picture, stale] = m_stream->takeShown();
    if (picture.frame) {
        stopLayer();
        m_pixels = {};
        const bool moved = picture.region != m_region;
        m_frame = std::move(picture.frame);
        m_region = picture.region;
        m_live = true;
        update();
        if (moved)
            this->moved();
    }
    if (stale)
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
    if (!takesInput())
        return;
    const auto kind = event.value(QStringLiteral("kind")).toString();
    const auto action = event.value(QStringLiteral("action")).toString();
    const bool motion = kind == QStringLiteral("mouse") && (action == QStringLiteral("move") || action == QStringLiteral("wheel"));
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
    if (!m_pixels.isNull() && window()) {
        auto* browser = dynamic_cast<BrowserNode*>(node);
        if (!browser) {
            delete node;
            auto* image = window()->createImageNode();
            if (!image)
                return nullptr;
            browser = new BrowserNode(image);
        }
        if (browser->picture != m_pixels.cacheKey()) {
            auto* texture = window()->createTextureFromImage(m_pixels);
            if (!texture) {
                delete browser;
                return nullptr;
            }
            browser->page->setTexture(texture);
            browser->picture = m_pixels.cacheKey();
        }
        browser->page->setRect(pictureRect());
        browser->setOpacity(1.0 - 0.5 * m_rest);
        return browser;
    }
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
