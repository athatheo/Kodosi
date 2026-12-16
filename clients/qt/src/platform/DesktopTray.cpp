#include "platform/DesktopTray.hpp"

#include "presentation/DesktopSettings.hpp"

#include <QAction>
#include <QIcon>
#include <QMenu>
#include <QSystemTrayIcon>

namespace kodosi {

DesktopTray::DesktopTray(DesktopSettings& settings, QObject* parent)
    : QObject(parent)
    , m_settings(settings)
{
    if (!QSystemTrayIcon::isSystemTrayAvailable())
        return;
    m_menu = std::make_unique<QMenu>();
    m_menu->addAction(tr("Open Kodosi"), this, &DesktopTray::openRequested);
    m_notesAction = m_menu->addAction(tr("Notes"), this, &DesktopTray::notesRequested);
    m_notesAction->setVisible(m_notesOffered);
    m_stopControl = m_menu->addAction(tr("Stop control"), this, &DesktopTray::stopControlRequested);
    m_stopControl->setVisible(false);
    m_menu->addSeparator();
    m_menu->addAction(tr("Quit Kodosi"), this, &DesktopTray::quitRequested);
    m_icon = std::make_unique<QSystemTrayIcon>(QIcon(QStringLiteral(":/kodosi/kodosi-tray.svg")));
    m_icon->setToolTip(QStringLiteral("Kodosi"));
    m_icon->setContextMenu(m_menu.get());
    connect(m_icon.get(), &QSystemTrayIcon::activated, this, [this](QSystemTrayIcon::ActivationReason reason) {
        if (reason == QSystemTrayIcon::Trigger || reason == QSystemTrayIcon::DoubleClick)
            emit openRequested();
    });
    connect(&m_settings, &DesktopSettings::settingsChanged, this, &DesktopTray::follow);
    follow();
}

DesktopTray::~DesktopTray() = default;

void DesktopTray::setNotesOffered(bool value)
{
    if (m_notesOffered == value)
        return;
    m_notesOffered = value;
    if (m_notesAction)
        m_notesAction->setVisible(value);
    emit notesOfferedChanged();
}

void DesktopTray::setControlling(bool value)
{
    if (m_controlling == value)
        return;
    m_controlling = value;
    if (m_stopControl) {
        m_stopControl->setVisible(value);
        follow();
    }
    emit controllingChanged();
}

void DesktopTray::follow()
{
    m_icon->setVisible(m_settings.keepRunning() || m_controlling);
}

}
