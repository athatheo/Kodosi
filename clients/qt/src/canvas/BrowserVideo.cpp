#include "canvas/BrowserVideo.hpp"
#include "canvas/BrowserSound.hpp"
#include "presentation/CanvasModel.hpp"

#include <QAudioSink>
#include <QClipboard>
#include <QGuiApplication>
#include <QMediaDevices>
#include <QSet>

#include <algorithm>
#include <utility>

namespace kodosi {
struct BrowserVideo::Listener {
    explicit Listener(quint32 stream)
        : sound(std::make_shared<BrowserSound>(stream))
    {
    }

    ~Listener()
    {
        sound->mute();
        if (output)
            output->reset();
    }

    std::shared_ptr<BrowserSound> sound;
    QMediaDevices devices;
    QAudioDevice device = QMediaDevices::defaultAudioOutput();
    std::unique_ptr<QAudioSink> output;
    QTimer quiet;
    bool waiting = true;
};

BrowserVideo::BrowserVideo(QQuickItem* parent)
    : StreamVideo(QStringLiteral("browser"), parent)
{
    connect(this, &StreamVideo::soundReady, this, &BrowserVideo::play);
    connect(this, &StreamVideo::watchEnded, this, [this] {
        mute();
        const auto selection = m_window.remove(QStringLiteral("selection"));
        const auto chooser = m_window.remove(QStringLiteral("chooser"));
        if (selection || chooser)
            emit windowChanged();
    });
}

BrowserVideo::~BrowserVideo() = default;

bool BrowserVideo::waitingForSound() const
{
    return m_listener && m_listener->waiting;
}

void BrowserVideo::toggleSound()
{
    if (listening()) {
        mute();
        return;
    }
    const auto selection = m_window.value(QStringLiteral("selection"));
    if (!watching() || offline() || selection.isNull())
        return;
    m_listener = std::make_unique<Listener>(++m_nextListener);
    connect(&m_listener->devices, &QMediaDevices::audioOutputsChanged, this, [this] {
        if (m_listener && m_listener->device != QMediaDevices::defaultAudioOutput())
            mute();
    });
    connect(&m_listener->quiet, &QTimer::timeout, this, [this] {
        if (!m_listener || !m_listener->output)
            return;
        if (m_listener->output->state() == QtAudio::StoppedState) {
            mute();
            return;
        }
        if (m_listener->sound->idle()) {
            m_listener->quiet.stop();
            m_listener->output->reset();
            m_listener->output.reset();
            m_listener->sound->discardBuffered();
        }
    });
    listen(m_listener->sound);
    post({ { QStringLiteral("type"), QStringLiteral("listen") },
        { QStringLiteral("selection"), selection.toLongLong() },
        { QStringLiteral("stream"), static_cast<qint64>(m_nextListener) } });
    emit listeningChanged();
}

void BrowserVideo::mute()
{
    if (!m_listener)
        return;
    listen(nullptr);
    m_listener.reset();
    if (watching()) {
        post({ { QStringLiteral("type"), QStringLiteral("listen") },
            { QStringLiteral("selection"), m_window.value(QStringLiteral("selection")).toLongLong() } });
    }
    emit listeningChanged();
}

void BrowserVideo::play(quint32 stream)
{
    if (!m_listener || m_listener->sound->stream != stream || m_listener->output)
        return;
    QAudioFormat format;
    format.setSampleRate(48000);
    format.setChannelCount(2);
    format.setSampleFormat(QAudioFormat::Int16);
    auto& output = m_listener->output;
    output = std::make_unique<QAudioSink>(m_listener->device, format);
    if (output->isNull()) {
        mute();
        return;
    }
    output->start([sound = m_listener->sound](QSpan<qint16> data) {
        sound->pull({ data.data(), static_cast<std::size_t>(data.size()) });
    });
    if (output->state() == QtAudio::StoppedState) {
        mute();
        return;
    }
    m_listener->quiet.start(250);
    m_listener->waiting = false;
    emit listeningChanged();
}

void BrowserVideo::take(const QJsonObject& message)
{
    if (message.contains(QStringLiteral("motion"))) {
        auto pointers = m_pointers;
        const auto changes = message.value(QStringLiteral("motion")).toArray();
        for (const auto change : changes) {
            const auto pointer = change.toObject().toVariantMap();
            const auto viewer = pointer.value(QStringLiteral("viewer"));
            if (viewer.toString().isEmpty())
                continue;
            auto found = std::ranges::find_if(pointers, [&viewer](const QVariant& value) {
                return value.toMap().value(QStringLiteral("viewer")) == viewer;
            });
            if (found == pointers.end())
                pointers.append(pointer);
            else
                *found = pointer;
        }
        setPointers(std::move(pointers));
        return;
    }
    auto state = message;
    const auto pointers = state.take(QStringLiteral("pointers")).toArray();
    const auto copied = state.take(QStringLiteral("copied")).toString();
    const auto icons = state.take(QStringLiteral("icons")).toObject();
    if (!icons.isEmpty() || !m_icons.isEmpty())
        keepIcons(icons, state.value(QStringLiteral("tabs")).toArray());
    auto window = state.toVariantMap();
    if (window.value(QStringLiteral("selection")) != m_window.value(QStringLiteral("selection")))
        mute();
    if (window != m_window) {
        m_window = std::move(window);
        emit windowChanged();
    }
    setPointers(pointers.toVariantList());
    if (!copied.isEmpty())
        QGuiApplication::clipboard()->setText(copied);
}

void BrowserVideo::setPointers(QVariantList pointers)
{
    if (pointers != m_pointers) {
        m_pointers = std::move(pointers);
        emit pointersChanged();
    }
}

void BrowserVideo::forget()
{
    mute();
    setPointers({});
    if (!m_window.isEmpty()) {
        m_window.clear();
        emit windowChanged();
    }
    if (!m_icons.isEmpty()) {
        m_icons.clear();
        emit iconsChanged();
    }
}

void BrowserVideo::keepIcons(const QJsonObject& changed, const QJsonArray& tabs)
{
    auto kept = m_icons;
    for (auto icon = changed.begin(); icon != changed.end(); ++icon) {
        const auto png = icon.value().toString();
        if (png.isEmpty())
            kept.remove(icon.key());
        else
            kept.insert(icon.key(), QStringLiteral("data:image/png;base64,") + png);
    }
    QSet<QString> open;
    for (const auto& tab : tabs)
        open.insert(tab.toObject().value(QStringLiteral("id")).toString());
    for (auto icon = kept.begin(); icon != kept.end();)
        icon = open.contains(icon.key()) ? std::next(icon) : kept.erase(icon);
    if (kept != m_icons) {
        m_icons = kept;
        emit iconsChanged();
    }
}

QSizeF BrowserVideo::browserSize() const
{
    return QSizeF(m_window.value(QStringLiteral("width")).toReal(), m_window.value(QStringLiteral("height")).toReal());
}

std::optional<QPointF> BrowserVideo::streamPoint(QPointF point, bool clamped) const
{
    return CanvasModel::browserPoint(point, size(), browserSize(), clamped);
}

QVariant BrowserVideo::viewPoint(qreal x, qreal y) const
{
    const auto at = CanvasModel::pointInView(QPointF(x, y), size(), browserSize());
    return at ? QVariant(*at) : QVariant {};
}
}
