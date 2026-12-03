#pragma once
#include <QObject>
#include <QPointer>
#include <QRect>
#include <QSize>
#include <QString>
#include <QTimer>
#include <optional>

class QSettings;
class QWindow;
namespace kodosi {
class WindowPlace final : public QObject {
    Q_OBJECT
public:
    struct Start {
        QSize size;
        QSize smallest;
        int inset;
    };
    WindowPlace(QSettings& settings, QString group);
    void attach(QWindow* window, const Start& start, std::optional<QSize> size = std::nullopt);
    void save();

signals:
    void notSaved();

protected:
    bool eventFilter(QObject*, QEvent*) override;

private:
    QSettings& m_settings;
    const QString m_group;
    QPointer<QWindow> m_window;
    QTimer m_soon;
    QRect m_geometry;
    bool m_maximized = false;
    bool m_unsaved = false;
};
}
