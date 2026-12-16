#include "canvas/ScreenVideo.hpp"

#include <QBuffer>
#include <QClipboard>
#include <QCursor>
#include <QGuiApplication>
#include <QImageReader>
#include <QJsonArray>
#include <QPixmap>
#include <QQuickWindow>

#include <algorithm>
#include <cmath>
#include <utility>

namespace kodosi {
namespace {
constexpr int lookEvery = 200;
constexpr qreal closest = 4;
constexpr qreal smallestPointer = 0.6;
constexpr int largestPointer = 256;
constexpr int mostCursorScale = 4;
constexpr qsizetype mostClipboardBytes = 1024 * 1024;

QSizeF measured(qreal width, qreal height)
{
    return std::isfinite(width) && std::isfinite(height) && width > 0 && height > 0 ? QSizeF(width, height) : QSizeF();
}

QString awayReason(const QString& away)
{
    static const QStringList reasons { QStringLiteral("locked"), QStringLiteral("anotherAccount"), QStringLiteral("asleep") };
    return reasons.contains(away) ? away : QString();
}
}

CursorPicture cursorPicture(QSizeF points, QPointF hotspot, qreal deviceScale)
{
    const auto whole = [](qreal value, qreal least, qreal most) {
        return std::isfinite(value) ? static_cast<int>(std::clamp(std::round(value), least, most)) : static_cast<int>(least);
    };
    const auto scale = whole(std::ceil(deviceScale), 1, mostCursorScale);
    const QSize size(whole(points.width(), 1, largestPointer), whole(points.height(), 1, largestPointer));
    return { size * scale, scale,
        QPoint(whole(hotspot.x(), 0, size.width() - 1), whole(hotspot.y(), 0, size.height() - 1)) };
}

ScreenVideo::ScreenVideo(QQuickItem* parent)
    : StreamVideo(QStringLiteral("screen"), parent)
{
    m_looking.setSingleShot(true);
    connect(&m_looking, &QTimer::timeout, this, [this] { sendLook(); });
    connect(this, &StreamVideo::showingChanged, this, &ScreenVideo::followShape);
}

ScreenVideo::~ScreenVideo()
{
    keep();
}

void ScreenVideo::take(const QJsonObject& message)
{
    if (message.contains(QStringLiteral("windowMark"))) {
        if (windowOnly()) {
            m_windowMark = message.value(QStringLiteral("windowMark")).toObject().toVariantMap();
            emit windowMarkChanged();
        }
        return;
    }
    if (message.contains(QStringLiteral("move"))) {
        const auto at = message.value(QStringLiteral("move")).toObject().toVariantMap();
        if (at != m_pointerAt) {
            m_pointerAt = at;
            emit computerPointerChanged();
            followShape();
        }
        return;
    }
    if (message.contains(QStringLiteral("sources"))) {
        const auto sources = message.value(QStringLiteral("sources")).toObject();
        m_displays = sources.value(QStringLiteral("displays")).toArray().toVariantList();
        m_windows = sources.value(QStringLiteral("windows")).toArray().toVariantList();
        emit sourcesChanged();
    }
    if (const auto shown = message.value(QStringLiteral("source")).toObject().toVariantMap(); shown != m_source) {
        m_source = shown;
        m_zoom = 1;
        m_sentLook.reset();
        emit sourceChanged();
        emit placed();
    }
    if (const auto size = measured(message.value(QStringLiteral("width")).toDouble(), message.value(QStringLiteral("height")).toDouble());
        size != m_sourceSize) {
        m_sourceSize = size;
        emit placed();
        update();
    }
    const auto shapes = message.value(QStringLiteral("shapes")).toArray();
    for (const auto& value : shapes)
        takeShape(value.toObject().toVariantMap());
    if (const auto at = message.value(QStringLiteral("pointer")).toObject().toVariantMap(); at != m_pointerAt || !shapes.isEmpty()) {
        m_pointerAt = at;
        emit computerPointerChanged();
    }
    if (const auto access = message.value(QStringLiteral("access")).toObject().toVariantMap(); access != m_access) {
        m_access = access;
        emit accessChanged();
    }
    m_away = awayReason(message.value(QStringLiteral("away")).toString());
    if (!m_away.isEmpty())
        stale();
    if (const auto control = message.value(QStringLiteral("control")).toBool(true); control != m_control) {
        m_control = control;
        if (!control)
            m_looking.stop();
        emit placed();
        emit computerPointerChanged();
        update();
    }
    if (const auto text = message.value(QStringLiteral("copied")).toString(); !windowOnly() && !text.isEmpty()) {
        QGuiApplication::clipboard()->setText(text);
        emit copied();
    }
    followShape();
    sendLook();
    restate();
}

void ScreenVideo::takeShape(const QVariantMap& shape)
{
    bool valid = false;
    const auto key = shape.value(QStringLiteral("id")).toULongLong(&valid);
    const auto size = measured(shape.value(QStringLiteral("width")).toDouble(), shape.value(QStringLiteral("height")).toDouble());
    const QPointF hotspot(shape.value(QStringLiteral("x")).toDouble(), shape.value(QStringLiteral("y")).toDouble());
    if (!valid || size.isEmpty() || !std::isfinite(hotspot.x()) || !std::isfinite(hotspot.y()))
        return;
    const auto png = shape.value(QStringLiteral("png")).toString();
    auto bytes = QByteArray::fromBase64(png.toLatin1());
    QBuffer buffer(&bytes);
    QImageReader reader(&buffer, "PNG");
    const auto pixels = reader.size();
    if (!pixels.isValid() || pixels.width() > largestPointer || pixels.height() > largestPointer)
        return;
    const auto picture = reader.read();
    if (picture.isNull())
        return;
    m_shapes.insert(key,
        new Shape { QStringLiteral("data:image/png;base64,") + png, picture, hotspot, size.boundedTo(QSizeF(largestPointer, largestPointer)) });
}

void ScreenVideo::followShape()
{
    const auto key = m_pointerAt.value(QStringLiteral("shape")).toULongLong();
    const auto found = !windowOnly() && takesInput() && !m_pointerAt.isEmpty() ? m_shapes.object(key) : nullptr;
    if (!found) {
        if (std::exchange(m_cursorShape, std::nullopt))
            unsetCursor();
        return;
    }
    if (key == m_cursorShape)
        return;
    m_cursorShape = key;
    const auto cursor = cursorPicture(found->size, found->hotspot, window() ? window()->effectiveDevicePixelRatio() : 1.0);
    auto pixmap = QPixmap::fromImage(found->picture.scaled(cursor.pixels, Qt::IgnoreAspectRatio, Qt::SmoothTransformation));
    pixmap.setDevicePixelRatio(cursor.scale);
    setCursor(QCursor(pixmap, cursor.hotspot.x(), cursor.hotspot.y()));
}

void ScreenVideo::forget()
{
    m_windowMark.clear();
    emit windowMarkChanged();
    m_displays.clear();
    m_windows.clear();
    m_source.clear();
    m_access.clear();
    m_away.clear();
    m_control = true;
    m_looking.stop();
    m_lookSent.invalidate();
    m_sourceSize = {};
    m_pointerAt.clear();
    m_shapes.clear();
    m_cursorShape.reset();
    unsetCursor();
    m_zoom = 1;
    m_sentLook.reset();
    emit sourcesChanged();
    emit sourceChanged();
    emit accessChanged();
    emit computerPointerChanged();
    emit placed();
}

QVariantMap ScreenVideo::kept() const
{
    return { { QStringLiteral("displays"), m_displays }, { QStringLiteral("windows"), m_windows },
        { QStringLiteral("source"), m_source }, { QStringLiteral("access"), m_access }, { QStringLiteral("away"), m_away },
        { QStringLiteral("size"), m_sourceSize }, { QStringLiteral("zoom"), m_zoom }, { QStringLiteral("center"), m_center } };
}

void ScreenVideo::resume(const QVariantMap& kept)
{
    m_displays = kept.value(QStringLiteral("displays")).toList();
    m_windows = kept.value(QStringLiteral("windows")).toList();
    m_source = kept.value(QStringLiteral("source")).toMap();
    m_access = kept.value(QStringLiteral("access")).toMap();
    m_away = kept.value(QStringLiteral("away")).toString();
    m_sourceSize = kept.value(QStringLiteral("size")).toSizeF();
    m_zoom = kept.value(QStringLiteral("zoom"), 1.0).toReal();
    m_center = kept.value(QStringLiteral("center")).toPointF();
    emit sourcesChanged();
    emit sourceChanged();
    emit accessChanged();
    emit computerPointerChanged();
    emit placed();
    update();
}

void ScreenVideo::setShared(bool shared)
{
    if (shared == m_shared)
        return;
    m_shared = shared;
    if (shared)
        join();
    else
        pause();
    restate();
}

bool ScreenVideo::takesInput() const
{
    return (!windowOnly() || acceptsWindowInput()) && showing() == QStringLiteral("live")
        && m_access.value(QStringLiteral("input"), true).toBool();
}

QString ScreenVideo::away() const
{
    if (const auto offline = StreamVideo::away(); !offline.isEmpty())
        return offline;
    if (!m_shared)
        return QStringLiteral("sharingOff");
    if (!m_away.isEmpty())
        return m_away;
    if (m_access.contains(QStringLiteral("screen")) && !m_access.value(QStringLiteral("screen")).toBool())
        return QStringLiteral("recording");
    return {};
}

void ScreenVideo::seated()
{
    m_windowMark.clear();
    emit windowMarkChanged();
    m_sentLook.reset();
    m_looking.stop();
    m_lookSent.invalidate();
}

void ScreenVideo::settled()
{
    emit placed();
    emit computerPointerChanged();
    sendLook();
}

void ScreenVideo::moved()
{
    if (m_control)
        return;
    emit placed();
    emit computerPointerChanged();
}

qreal ScreenVideo::fit() const
{
    if (m_sourceSize.isEmpty() || width() <= 0 || height() <= 0)
        return 0;
    return std::min(width() / m_sourceSize.width(), height() / m_sourceSize.height());
}

std::optional<QRectF> ScreenVideo::look() const
{
    if (m_control || windowOnly())
        return ownLook();
    if (fit() <= 0)
        return std::nullopt;
    return shownRegion().value_or(QRectF(QPointF(), m_sourceSize));
}

std::optional<QRectF> ScreenVideo::ownLook() const
{
    const auto whole = fit();
    if (whole <= 0)
        return std::nullopt;
    if (m_zoom <= 1)
        return QRectF(QPointF(), m_sourceSize);
    const auto zoomed = whole * m_zoom;
    const auto lookWidth = std::min(width() / zoomed, m_sourceSize.width());
    const auto lookHeight = std::min(height() / zoomed, m_sourceSize.height());
    return QRectF(std::clamp(m_center.x() - lookWidth / 2, 0.0, m_sourceSize.width() - lookWidth),
        std::clamp(m_center.y() - lookHeight / 2, 0.0, m_sourceSize.height() - lookHeight), lookWidth, lookHeight);
}

QPointF ScreenVideo::viewPoint(QPointF point, const QRectF& look) const
{
    const auto scale = std::min(width() / look.width(), height() / look.height());
    return { (width() - look.width() * scale) / 2 + (point.x() - look.x()) * scale,
        (height() - look.height() * scale) / 2 + (point.y() - look.y()) * scale };
}

std::optional<QPointF> ScreenVideo::streamPoint(QPointF point, bool clamped) const
{
    const auto shown = look();
    if (!shown)
        return std::nullopt;
    const auto scale = std::min(width() / shown->width(), height() / shown->height());
    auto x = shown->x() + (point.x() - (width() - shown->width() * scale) / 2) / scale;
    auto y = shown->y() + (point.y() - (height() - shown->height() * scale) / 2) / scale;
    if (clamped) {
        x = std::clamp(x, 0.0, std::nextafter(m_sourceSize.width(), 0.0));
        y = std::clamp(y, 0.0, std::nextafter(m_sourceSize.height(), 0.0));
    }
    if (x < 0 || y < 0 || x >= m_sourceSize.width() || y >= m_sourceSize.height())
        return std::nullopt;
    return QPointF(x, y);
}

std::optional<QRectF> ScreenVideo::shownRegion() const
{
    const auto region = pictureRegion();
    if (!region || !std::isfinite(region->x()) || !std::isfinite(region->y()) || measured(region->width(), region->height()).isEmpty())
        return std::nullopt;
    return region;
}

QRectF ScreenVideo::pictureRect() const
{
    const auto shown = look();
    if (!shown)
        return StreamVideo::pictureRect();
    const auto region = shownRegion().value_or(QRectF(QPointF(), m_sourceSize));
    const auto scale = std::min(width() / shown->width(), height() / shown->height());
    return { viewPoint(region.topLeft(), *shown), region.size() * scale };
}

QVariantMap ScreenVideo::computerPointer() const
{
    const auto shown = look();
    const auto shape = m_shapes.object(m_pointerAt.value(QStringLiteral("shape")).toULongLong());
    const QPointF pointed(m_pointerAt.value(QStringLiteral("x")).toDouble(), m_pointerAt.value(QStringLiteral("y")).toDouble());
    if (!shown || m_pointerAt.isEmpty() || !shape || !std::isfinite(pointed.x()) || !std::isfinite(pointed.y()))
        return {};
    const auto scale = std::max(std::min(width() / shown->width(), height() / shown->height()), smallestPointer);
    const auto at = viewPoint(pointed, *shown);
    return { { QStringLiteral("x"), at.x() - shape->hotspot.x() * scale }, { QStringLiteral("y"), at.y() - shape->hotspot.y() * scale },
        { QStringLiteral("width"), shape->size.width() * scale }, { QStringLiteral("height"), shape->size.height() * scale },
        { QStringLiteral("image"), shape->address } };
}

void ScreenVideo::zoom(qreal factor, qreal x, qreal y)
{
    const auto held = streamPoint(QPointF(x, y), true);
    const auto whole = fit();
    if (!held || whole <= 0)
        return;
    const auto next = std::clamp(m_zoom * factor, 1.0, std::max(1.0, closest / whole));
    if (next == m_zoom)
        return;
    m_zoom = next;
    const auto zoomed = whole * next;
    m_center = QPointF(held->x() - (x - width() / 2) / zoomed, held->y() - (y - height() / 2) / zoomed);
    looked();
}

bool ScreenVideo::pan(qreal dx, qreal dy)
{
    const auto whole = fit();
    const auto before = ownLook();
    if (m_zoom <= 1 || !before)
        return false;
    m_center += QPointF(dx, dy) / (whole * m_zoom);
    if (ownLook() == before) {
        m_center = before->center();
        return false;
    }
    looked();
    return true;
}

void ScreenVideo::showWhole()
{
    if (m_zoom <= 1)
        return;
    m_zoom = 1;
    looked();
}

void ScreenVideo::followMark()
{
    const auto whole = fit();
    if (!windowOnly() || m_control || m_windowMark.isEmpty() || whole <= 0)
        return;
    const auto x = m_sourceSize.width() / 10000;
    const auto y = m_sourceSize.height() / 10000;
    const QRectF target(m_windowMark.value(QStringLiteral("x")).toDouble() * x,
        m_windowMark.value(QStringLiteral("y")).toDouble() * y,
        m_windowMark.value(QStringLiteral("width")).toDouble() * x,
        m_windowMark.value(QStringLiteral("height")).toDouble() * y);
    const auto readable = std::min({ 1.85, width() / (target.width() + 96), height() / (target.height() + 128) });
    m_zoom = std::clamp(readable / whole, 1.0, 4.0);
    m_center = target.center();
    looked();
}

void ScreenVideo::show(const QString& kind, qint64 id)
{
    if (windowOnly())
        return;
    post({ { QStringLiteral("type"), QStringLiteral("show") },
        { QStringLiteral("source"), QJsonObject { { QStringLiteral("kind"), kind }, { QStringLiteral("id"), id } } } });
}

void ScreenVideo::giveClipboard()
{
    if (windowOnly() || !takesInput())
        return;
    const auto text = QGuiApplication::clipboard()->text();
    if (text.isEmpty() || text.toUtf8().size() > mostClipboardBytes)
        return;
    post({ { QStringLiteral("type"), QStringLiteral("clipboard") }, { QStringLiteral("text"), text } });
}

void ScreenVideo::looked()
{
    const bool claim = !windowOnly() && !std::exchange(m_control, true);
    if (const auto shown = ownLook())
        m_center = shown->center();
    emit placed();
    emit computerPointerChanged();
    update();
    sendLook(claim);
}

void ScreenVideo::sendLook(bool claim)
{
    if (!watching() || m_source.isEmpty() || !m_control)
        return;
    const auto shown = m_zoom > 1 ? ownLook() : std::nullopt;
    if (!claim && shown == m_sentLook)
        return;
    if (!claim && m_lookSent.isValid()) {
        const auto elapsed = m_lookSent.elapsed();
        if (elapsed < lookEvery) {
            m_looking.start(lookEvery - static_cast<int>(elapsed));
            return;
        }
    }
    m_looking.stop();
    m_sentLook = shown;
    m_lookSent.start();
    post({ { QStringLiteral("type"), QStringLiteral("look") }, { QStringLiteral("source"), QJsonObject::fromVariantMap(m_source) },
        { QStringLiteral("claim"), claim },
        { QStringLiteral("region"),
            shown ? QJsonValue(QJsonObject { { QStringLiteral("x"), shown->x() }, { QStringLiteral("y"), shown->y() },
                        { QStringLiteral("width"), shown->width() }, { QStringLiteral("height"), shown->height() } })
                  : QJsonValue(QJsonValue::Null) } });
}
}
