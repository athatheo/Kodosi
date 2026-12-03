#include "presentation/WindowPlace.hpp"
#include <QEvent>
#include <QGuiApplication>
#include <QScreen>
#include <QSettings>
#include <QWindow>
#include <algorithm>
#include <utility>

namespace kodosi {
WindowPlace::WindowPlace(QSettings& settings, QString group)
    : m_settings(settings)
    , m_group(std::move(group))
{
    m_soon.setSingleShot(true);
    m_soon.setInterval(500);
    connect(&m_soon, &QTimer::timeout, this, &WindowPlace::save);
}
void WindowPlace::attach(QWindow* window, const Start& start, std::optional<QSize> size)
{
    if (m_window)
        m_window->removeEventFilter(this);
    m_window = window;
    if (!window)
        return;
    const auto* screen = window->screen() ? window->screen() : QGuiApplication::primaryScreen();
    const QRect available = screen ? screen->availableGeometry() : QRect(QPoint(), start.size);
    window->setMinimumSize(start.smallest.boundedTo(available.size()));
    QRect geometry = m_settings
                         .value(m_group + QStringLiteral("/geometry"),
                             QRect(available.topLeft() + QPoint(start.inset, start.inset), start.size))
                         .toRect();
    if (size)
        geometry.setSize(*size);
    geometry.setSize(geometry.size().boundedTo(available.size()).expandedTo(window->minimumSize()));
    geometry.moveLeft(std::clamp(geometry.left(), available.left(), available.right() - geometry.width() + 1));
    geometry.moveTop(std::clamp(geometry.top(), available.top(), available.bottom() - geometry.height() + 1));
    window->setGeometry(geometry);
    window->installEventFilter(this);
    if (!size && m_settings.value(m_group + QStringLiteral("/maximized"), false).toBool())
        window->setWindowState(Qt::WindowMaximized);
}
void WindowPlace::save()
{
    m_soon.stop();
    if (!std::exchange(m_unsaved, false))
        return;
    m_settings.setValue(m_group + QStringLiteral("/maximized"), m_maximized);
    if (m_geometry.isValid())
        m_settings.setValue(m_group + QStringLiteral("/geometry"), m_geometry);
    m_settings.sync();
    if (m_settings.status() != QSettings::NoError)
        emit notSaved();
}
bool WindowPlace::eventFilter(QObject* object, QEvent* event)
{
    const auto type = event->type();
    if (object == m_window
        && (type == QEvent::Move || type == QEvent::Resize || type == QEvent::WindowStateChange
            || type == QEvent::Close)) {
        m_maximized = m_window->windowState() == Qt::WindowMaximized;
        if (m_window->windowState() == Qt::WindowNoState)
            m_geometry = m_window->geometry();
        m_unsaved = true;
        if (type == QEvent::Close)
            save();
        else
            m_soon.start();
    }
    return QObject::eventFilter(object, event);
}
}
