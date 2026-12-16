#pragma once

#include <QObject>
#include <memory>

class QAction;
class QMenu;
class QSystemTrayIcon;

namespace kodosi {

class DesktopSettings;

class DesktopTray final : public QObject {
    Q_OBJECT
    Q_PROPERTY(bool available READ available CONSTANT FINAL)
    Q_PROPERTY(bool notesOffered READ notesOffered WRITE setNotesOffered NOTIFY notesOfferedChanged FINAL)
    Q_PROPERTY(bool controlling READ controlling WRITE setControlling NOTIFY controllingChanged FINAL)
public:
    explicit DesktopTray(DesktopSettings& settings, QObject* parent = nullptr);
    ~DesktopTray() override;
    DesktopTray(const DesktopTray&) = delete;
    DesktopTray& operator=(const DesktopTray&) = delete;

    [[nodiscard]] bool available() const noexcept { return m_icon != nullptr; }
    [[nodiscard]] bool notesOffered() const noexcept { return m_notesOffered; }
    void setNotesOffered(bool value);
    [[nodiscard]] bool controlling() const noexcept { return m_controlling; }
    void setControlling(bool value);

signals:
    void openRequested();
    void notesRequested();
    void stopControlRequested();
    void controllingChanged();
    void quitRequested();
    void notesOfferedChanged();

private:
    DesktopSettings& m_settings;
    std::unique_ptr<QMenu> m_menu;
    std::unique_ptr<QSystemTrayIcon> m_icon;
    QAction* m_notesAction = nullptr;
    QAction* m_stopControl = nullptr;
    bool m_controlling = false;
    bool m_notesOffered = false;

    void follow();
};

}
