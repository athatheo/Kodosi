#include "canvas/BrowserVideo.hpp"
#include "presentation/CanvasModel.hpp"

#include <QClipboard>
#include <QGuiApplication>
#include <QSet>

#include <algorithm>
#include <utility>

namespace kodosi {
BrowserVideo::BrowserVideo(QQuickItem* parent)
    : StreamVideo(QStringLiteral("browser"), parent)
{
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
