#include "presentation/DesktopStateModel.hpp"
#include "app/AppActivation.hpp"
#include "presentation/CanvasModel.hpp"
#include "presentation/SessionCatalogModel.hpp"
#include <QEvent>
#include <QGuiApplication>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QScreen>
#include <QWindow>
#include <algorithm>
#include <utility>

namespace kodosi {
DesktopStateModel::DesktopStateModel(std::unique_ptr<QSettings> settings, QObject* parent)
    : QObject(parent)
    , m_settings(std::move(settings))
{
    m_sidebarOpen = m_settings->value(QStringLiteral("window/sidebar"), true).toBool();
    m_projectsCollapsed = m_settings->value(QStringLiteral("window/projectsCollapsed"), false).toBool();
    m_dosiOpen = m_settings->value(QStringLiteral("window/dosi"), false).toBool();
    m_listWidth = std::clamp(m_settings->value(QStringLiteral("window/sidebarWidth"), 252.0).toDouble(), 220.0, 380.0);
    m_dosiWidth = std::clamp(m_settings->value(QStringLiteral("window/dosiWidth"), 420.0).toDouble(), 340.0, 640.0);
    const auto layout = m_settings->value(QStringLiteral("window/stageLayout"), QStringLiteral("focus")).toString();
    m_preferredMode = layout == QStringLiteral("grid") ? Grid : Focus;
    m_mode = m_preferredMode;
    m_windowSave.setSingleShot(true);
    m_windowSave.setInterval(500);
    connect(&m_windowSave, &QTimer::timeout, this, &DesktopStateModel::saveWindow);
    connect(this, &DesktopStateModel::selectedSessionIdChanged, this, [this] {
        if (m_selected.isEmpty())
            return;
        m_looked.removeAll(m_selected);
        m_looked.append(m_selected);
    });
}
DesktopStateModel::~DesktopStateModel()
{
    saveWindow();
}
void DesktopStateModel::setActiveView(ActiveView value)
{
    if (m_activeView == value)
        return;
    m_activeView = value;
    emit activeViewChanged();
}
void DesktopStateModel::setSidebarOpen(bool value)
{
    if (m_sidebarOpen == value)
        return;
    m_sidebarOpen = value;
    m_settings->setValue(QStringLiteral("window/sidebar"), value);
    emit sidebarOpenChanged();
    emit sidebarWidthChanged();
}
void DesktopStateModel::setProjectsCollapsed(bool value)
{
    if (m_projectsCollapsed == value)
        return;
    m_projectsCollapsed = value;
    m_settings->setValue(QStringLiteral("window/projectsCollapsed"), value);
    emit projectsCollapsedChanged();
}
void DesktopStateModel::setDosiOpen(bool value)
{
    if (m_dosiOpen == value)
        return;
    m_dosiOpen = value;
    m_settings->setValue(QStringLiteral("window/dosi"), value);
    emit dosiOpenChanged();
    emit sidebarWidthChanged();
}
void DesktopStateModel::setDosiOn(bool value)
{
    if (m_dosiOn == value)
        return;
    m_dosiOn = value;
    if (!value)
        setDosiOpen(false);
    emit dosiOnChanged();
}
void DesktopStateModel::openDosi()
{
    if (!m_dosiOn)
        return;
    setSidebarOpen(true);
    setDosiOpen(true);
}
void DesktopStateModel::toggleDosi()
{
    if (m_dosiOpen && m_sidebarOpen)
        setDosiOpen(false);
    else
        openDosi();
}
qreal DesktopStateModel::sidebarWidth() const
{
    return !m_sidebarOpen ? 78 : m_dosiOpen ? m_dosiWidth : m_listWidth;
}
void DesktopStateModel::resizeSidebar(qreal width)
{
    if (!m_sidebarOpen)
        return;
    auto& stored = m_dosiOpen ? m_dosiWidth : m_listWidth;
    const auto next = m_dosiOpen ? std::clamp(width, 340.0, 640.0) : std::clamp(width, 220.0, 380.0);
    if (qFuzzyCompare(stored, next))
        return;
    stored = next;
    m_settings->setValue(m_dosiOpen ? QStringLiteral("window/dosiWidth") : QStringLiteral("window/sidebarWidth"), next);
    emit sidebarWidthChanged();
}
void DesktopStateModel::attachSessionCatalog(SessionCatalogModel* sessions)
{
    if (m_sessions)
        disconnect(m_sessions, nullptr, this, nullptr);
    m_sessions = sessions;
    if (sessions)
        connect(sessions, &SessionCatalogModel::authoritativeSnapshotApplied, this,
            &DesktopStateModel::reconcile);
}
void DesktopStateModel::attachCanvas(CanvasModel* canvas)
{
    m_canvasModel = canvas;
}
bool DesktopStateModel::stageSession(const QString& id, bool revealStage)
{
    if (!m_sessions)
        return false;
    const auto session = m_sessions->presentationSession(id);
    if (!session || !session->canRetainPresentation)
        return false;
    if (!m_staged.contains(id)) {
        if (m_staged.size() >= 6) {
            m_error = tr("Six terminals are open. Minimize one to open another.");
            emit lastErrorChanged();
            return false;
        }
        m_staged.append(id);
        emit stagedSessionIdsChanged();
        saveStage();
    }
    remember(id);
    m_restoredSelected.clear();
    m_standIn.clear();
    if (m_selected != id) {
        m_selected = id;
        emit selectedSessionIdChanged();
        saveStage();
    }
    if (m_mode == Focus)
        followCanvas(id);
    if (revealStage) setActiveView(Sessions);
    clearError();
    return true;
}
bool DesktopStateModel::selectSession(const QString& id)
{
    return stageSession(id, false);
}
void DesktopStateModel::openCanvas(const QString& id, const QString& section)
{
    if (!selectSession(id))
        return;
    m_canvasesLeftOpen.remove(id);
    if (m_mode != Focus) {
        m_mode = Focus;
        emit stageLayoutModeChanged();
    }
    if (m_canvasModel)
        m_canvasModel->open(id, section);
    if (!showsSomething(id)) {
        m_awaitedCanvas = id;
        return;
    }
    m_awaitedCanvas.clear();
    if (m_canvas != id) {
        m_canvas = id;
        emit canvasChanged();
    }
}
void DesktopStateModel::hideCanvas()
{
    const bool hadCanvas = !m_canvas.isEmpty() || m_canvasWide;
    m_canvas.clear();
    m_canvasWide = false;
    if (hadCanvas)
        emit canvasChanged();
    if (m_preferredMode == Grid && m_mode != Grid) {
        m_mode = Grid;
        emit stageLayoutModeChanged();
    }
}
void DesktopStateModel::closeCanvas()
{
    if (m_canvasModel && !m_canvas.isEmpty())
        m_canvasModel->closeCanvas(m_canvas);
    hideCanvas();
}
bool DesktopStateModel::showsSomething(const QString& id) const
{
    return m_canvasModel && m_canvasModel->showsSomething(id);
}
void DesktopStateModel::followCanvas(const QString& id)
{
    if (m_canvas == id)
        return;
    const bool back = m_canvasesLeftOpen.remove(id);
    if (!m_canvas.isEmpty())
        m_canvasesLeftOpen.insert(m_canvas);
    if (showsSomething(id) && (back || !m_canvas.isEmpty())) {
        m_canvas = id;
        emit canvasChanged();
    } else {
        hideCanvas();
    }
}
void DesktopStateModel::setCanvasWide(bool value)
{
    if (m_canvasWide == value || (value && m_canvas.isEmpty()))
        return;
    m_canvasWide = value;
    emit canvasChanged();
}
void DesktopStateModel::setCanvasWidth(qreal value)
{
    if (qFuzzyCompare(m_canvasWidth, value))
        return;
    m_canvasWidth = value;
    emit canvasChanged();
}
QString DesktopStateModel::makingRoom(const QString& id) const
{
    if (m_mode != Focus || m_staged.contains(id) || m_staged.size() < 6)
        return {};
    for (const auto& staged : m_staged) {
        if (staged != m_selected && !m_looked.contains(staged))
            return staged;
    }
    for (const auto& looked : m_looked) {
        if (looked != m_selected && m_staged.contains(looked))
            return looked;
    }
    return {};
}
bool DesktopStateModel::unstageSession(const QString& id)
{
    if (!m_staged.removeOne(id))
        return false;
    if (m_restoredSelected == id)
        m_restoredSelected.clear();
    m_looked.removeAll(id);
    m_canvasesLeftOpen.remove(id);
    if (m_canvas == id)
        hideCanvas();
    m_computers.remove(id);
    emit stagedSessionIdsChanged();
    if (m_selected == id) {
        m_selected = m_staged.isEmpty() ? QString {} : m_staged.first();
        emit selectedSessionIdChanged();
    }
    if (m_staged.isEmpty())
        hideCanvas();
    saveStage();
    return true;
}
void DesktopStateModel::setStageLayoutMode(StageLayoutMode mode)
{
    m_preferredMode = mode;
    m_settings->setValue(
        QStringLiteral("window/stageLayout"), mode == Grid ? QStringLiteral("grid") : QStringLiteral("focus"));
    if (mode == Grid) {
        closeCanvas();
        if (m_mode != Grid) {
            m_mode = Grid;
            emit stageLayoutModeChanged();
        }
        return;
    }
    if (m_selected.isEmpty() && !m_staged.isEmpty()) {
        m_selected = m_staged.first();
        emit selectedSessionIdChanged();
        saveStage();
    }
    if (m_mode != Focus) {
        m_mode = Focus;
        emit stageLayoutModeChanged();
    }
    if (!m_selected.isEmpty())
        followCanvas(m_selected);
}
void DesktopStateModel::toggleFocusForSelectedSession()
{
    setStageLayoutMode(m_mode == Focus ? Grid : Focus);
}
void DesktopStateModel::setModalVisible(QObject* modal, bool visible)
{
    if (!modal) return;
    const bool wasOpen = modalOpen();
    if (visible && !m_modals.contains(modal)) {
        m_modals.insert(modal, connect(modal, &QObject::destroyed, this,
            [this, modal] { setModalVisible(modal, false); }));
    } else if (!visible) {
        disconnect(m_modals.take(modal));
    }
    if (wasOpen != modalOpen()) emit modalOpenChanged();
}
void DesktopStateModel::dismissDialogs()
{
    if (modalOpen())
        emit dialogsDismissed();
}
void DesktopStateModel::clearError()
{
    if (!m_error.isEmpty()) {
        m_error.clear();
        emit lastErrorChanged();
    }
}
void DesktopStateModel::noteOutside(const QString& id)
{
    if (m_notedOutside.contains(id))
        return;
    m_notedOutside.append(id);
    emit notedOutsideChanged();
}
void DesktopStateModel::dismissNote(const QString& id, const QString& note)
{
    if (m_dismissedNotes.value(id).toString() == note)
        return;
    m_dismissedNotes.insert(id, note);
    emit dismissedNotesChanged();
}
QVariantMap DesktopStateModel::faces() const
{
    QVariantMap faces;
    for (const auto& pick : m_faces)
        faces.insert(pick.id, pick.face);
    return faces;
}
void DesktopStateModel::pickFace(const QString& id, const QString& face)
{
    const auto session = m_sessions ? m_sessions->session(id) : std::nullopt;
    auto picks = m_faces;
    picks.removeIf([&id](const FacePick& pick) { return pick.id == id; });
    picks.append({ .id = id,
        .face = face,
        .over = session ? session->face : QString {},
        .computer = session ? Computer { session->ownerUserId, session->hostDeviceId } : Computer {} });
    picks.remove(0, std::max<qsizetype>(0, picks.size() - 64));
    keepFaces(std::move(picks));
}
void DesktopStateModel::keepFaces(QList<FacePick> picks)
{
    if (picks == m_faces)
        return;
    m_faces = std::move(picks);
    emit facesChanged();
    if (m_stageKey.isEmpty())
        return;
    QJsonArray entries;
    for (const auto& pick : std::as_const(m_faces)) {
        entries.append(QJsonObject { { QStringLiteral("id"), pick.id },
            { QStringLiteral("face"), pick.face },
            { QStringLiteral("over"), pick.over },
            { QStringLiteral("owner"), pick.computer.owner },
            { QStringLiteral("host"), pick.computer.host } });
    }
    m_settings->setValue(QStringLiteral("faces/") + m_stageKey.mid(QStringLiteral("stage/").size()),
        QJsonDocument(entries).toJson(QJsonDocument::Compact));
}
// The pick of a terminal that the list does not have stays, because its computer can be away.
void DesktopStateModel::followFaces()
{
    QList<FacePick> kept;
    for (auto pick : std::as_const(m_faces)) {
        auto session = m_sessions->session(pick.id);
        if (!session) {
            if (const auto next = m_sessions->restartedAs(pick.id, pick.computer.owner, pick.computer.host))
                session = m_sessions->session(*next);
        }
        if (session) {
            if (!session->face.isEmpty() && session->face != pick.over)
                continue;
            pick.id = session->id;
            pick.computer = { session->ownerUserId, session->hostDeviceId };
        }
        kept.append(pick);
    }
    keepFaces(std::move(kept));
}
void DesktopStateModel::switchAccount(const QString& userId)
{
    saveStage();
    m_staged.clear();
    m_selected.clear();
    m_canvas.clear();
    m_canvasWide = false;
    m_awaitedCanvas.clear();
    m_canvasesLeftOpen.clear();
    const bool modeChanged = m_mode != m_preferredMode;
    m_mode = m_preferredMode;
    emit canvasChanged();
    emit stagedSessionIdsChanged();
    emit selectedSessionIdChanged();
    if (modeChanged)
        emit stageLayoutModeChanged();
    const auto suffix = userId.isEmpty() ? QStringLiteral("local")
                                         : QString::fromLatin1(userId.toUtf8().toBase64(
                                               QByteArray::Base64UrlEncoding | QByteArray::OmitTrailingEquals));
    m_stageKey = QStringLiteral("stage/") + suffix;
    m_restoring = m_settings->value(m_stageKey).toStringList();
    m_restoredSelected = m_settings->value(QStringLiteral("selected/") + suffix).toString();
    m_selectedWritten = m_restoredSelected;
    m_savedStage = m_restoring;
    m_stageWritten = m_restoring;
    m_pins = m_settings->value(QStringLiteral("pins/") + suffix).toStringList();
    m_pinComputers.clear();
    emit pinnedSessionIdsChanged();
    m_computers.clear();
    m_departures.clear();
    m_closing.clear();
    m_notedOutside.clear();
    emit notedOutsideChanged();
    m_dismissedNotes.clear();
    emit dismissedNotesChanged();
    m_faces.clear();
    const auto saved = QJsonDocument::fromJson(m_settings->value(QStringLiteral("faces/") + suffix).toByteArray()).array();
    for (const auto& entry : saved) {
        const auto object = entry.toObject();
        m_faces.append({ .id = object.value(QStringLiteral("id")).toString(),
            .face = object.value(QStringLiteral("face")).toString(),
            .over = object.value(QStringLiteral("over")).toString(),
            .computer = { object.value(QStringLiteral("owner")).toString(), object.value(QStringLiteral("host")).toString() } });
    }
    emit facesChanged();
}
void DesktopStateModel::noteClosing(const QString& id)
{
    m_closing.insert(id);
}
void DesktopStateModel::saveStage()
{
    if (m_stageKey.isEmpty())
        return;
    auto kept = m_staged;
    for (const auto& id : std::as_const(m_restoring)) {
        if (!kept.contains(id))
            kept.append(id);
    }
    kept = kept.mid(0, 64);
    if (kept != m_stageWritten) {
        m_stageWritten = kept;
        m_settings->setValue(m_stageKey, kept);
    }
    const auto selected = m_restoredSelected.isEmpty() ? m_selected : m_restoredSelected;
    if (selected != m_selectedWritten) {
        m_selectedWritten = selected;
        const auto selectedKey = QStringLiteral("selected/") + m_stageKey.mid(QStringLiteral("stage/").size());
        if (selected.isEmpty())
            m_settings->remove(selectedKey);
        else
            m_settings->setValue(selectedKey, selected);
    }
}
void DesktopStateModel::togglePin(const QString& id)
{
    if (!m_pins.removeOne(id)) {
        m_pins.append(id);
        if (const auto session = m_sessions ? m_sessions->session(id) : std::nullopt)
            m_pinComputers.insert(id, { session->ownerUserId, session->hostDeviceId });
    }
    emit pinnedSessionIdsChanged();
    savePins();
}
bool DesktopStateModel::moveStaged(const QString& id, const QString& target)
{
    const auto from = m_staged.indexOf(id);
    const auto to = m_staged.indexOf(target);
    if (id == target || from < 0 || to < 0)
        return false;
    m_staged.move(from, to);
    emit stagedSessionIdsChanged();
    saveStage();
    return true;
}
void DesktopStateModel::followPins()
{
    QStringList next;
    for (const auto& id : std::as_const(m_pins)) {
        auto current = id;
        if (const auto session = m_sessions->session(id)) {
            m_pinComputers.insert(id, { session->ownerUserId, session->hostDeviceId });
        } else if (const auto local = m_sessions->afterLocalRestart(id); local != id) {
            current = local;
        } else if (m_pinComputers.contains(id)) {
            const auto computer = m_pinComputers.value(id);
            current = m_sessions->restartedAs(id, computer.owner, computer.host).value_or(id);
        }
        if (!next.contains(current))
            next.append(current);
    }
    if (next == m_pins)
        return;
    m_pins = next;
    emit pinnedSessionIdsChanged();
    savePins();
}
void DesktopStateModel::savePins()
{
    if (!m_stageKey.isEmpty())
        m_settings->setValue(QStringLiteral("pins/") + m_stageKey.mid(QStringLiteral("stage/").size()), m_pins.mid(std::max<qsizetype>(0, m_pins.size() - 32)));
}
void DesktopStateModel::setLauncherPrompt(const QString& value)
{
    if (m_launcherPrompt == value)
        return;
    m_launcherPrompt = value;
    emit launcherDraftChanged();
}
void DesktopStateModel::setLauncherFolder(const QString& value)
{
    if (m_launcherFolder == value)
        return;
    m_launcherFolder = value;
    emit launcherDraftChanged();
}
void DesktopStateModel::setLauncherRemoteFolder(const QString& computer, const QString& path)
{
    if (m_launcherRemoteFolders.value(computer).toString() == path)
        return;
    m_launcherRemoteFolders.insert(computer, path);
    emit launcherDraftChanged();
}
void DesktopStateModel::clearLauncherDraft()
{
    if (m_launcherPrompt.isEmpty() && m_launcherFolder.isEmpty() && m_launcherRemoteFolders.isEmpty())
        return;
    m_launcherPrompt.clear();
    m_launcherFolder.clear();
    m_launcherRemoteFolders.clear();
    emit launcherDraftChanged();
}
void DesktopStateModel::reconcile()
{
    if (!m_sessions || !m_sessions->hasAuthoritativeSnapshot())
        return;
    for (auto place = m_staged.size() - 1; place >= 0; --place) {
        const auto id = m_staged.at(place);
        const auto computer = m_computers.value(id);
        if (!m_sessions->containsSession(id) || m_sessions->restartedAs(id, computer.owner, computer.host)) {
            depart(id, place);
            continue;
        }
        const auto session = m_sessions->presentationSession(id);
        if (!session || !session->canRetainPresentation)
            unstageSession(id);
    }
    m_closing.removeIf([this](const QString& id) { return !m_sessions->containsSession(id); });
    if (m_notedOutside.removeIf([this](const QString& id) { return !m_sessions->containsSession(id); }) > 0)
        emit notedOutsideChanged();
    auto notesChanged = false;
    for (auto note = m_dismissedNotes.begin(); note != m_dismissedNotes.end();) {
        if (!m_sessions->containsSession(note.key())) {
            note = m_dismissedNotes.erase(note);
            notesChanged = true;
        } else {
            ++note;
        }
    }
    if (notesChanged)
        emit dismissedNotesChanged();
    followFaces();
    reconcileCanvas();
    followPins();
    const auto followed = follow();
    if (!m_restoredSelected.isEmpty())
        m_restoredSelected = m_sessions->afterLocalRestart(m_restoredSelected);
    const auto rank = [this](const QString& id) {
        const auto found = std::ranges::find_if(
            m_savedStage, [&](const QString& saved) { return m_sessions->afterLocalRestart(saved) == id; });
        return found == m_savedStage.end() ? -1 : int(found - m_savedStage.begin());
    };
    QStringList restored;
    for (const auto& saved : QStringList(m_restoring)) {
        const auto id = m_sessions->afterLocalRestart(saved);
        const auto session = m_sessions->presentationSession(id);
        if (!session)
            continue;
        m_restoring.removeOne(saved);
        if (session->canRetainPresentation && !m_sessions->session(id)->hidden && !m_staged.contains(id)
            && m_staged.size() < 6) {
            m_staged.insert(std::ranges::find_if(m_staged, [&](const QString& staged) { return rank(staged) > rank(id); }),
                id);
            remember(id);
            restored.append(id);
        }
    }
    if (!restored.isEmpty())
        emit stagedSessionIdsChanged();
    if (!m_restoredSelected.isEmpty() && m_staged.contains(m_restoredSelected)) {
        if (m_selected != m_restoredSelected) {
            m_selected = m_restoredSelected;
            emit selectedSessionIdChanged();
        }
        m_restoredSelected.clear();
        m_standIn.clear();
    } else if (!restored.isEmpty() && m_selected.isEmpty()) {
        m_selected = m_staged.first();
        emit selectedSessionIdChanged();
    }
    if (m_mode == Focus && !m_staged.isEmpty() && !m_staged.contains(m_selected)) {
        m_selected = m_staged.first();
        m_standIn = m_selected;
        emit selectedSessionIdChanged();
    }
    if (!followed.isEmpty() || !restored.isEmpty())
        emit this->restored(followed + restored);
    saveStage();
}
void DesktopStateModel::reconcileCanvas()
{
    if (!m_canvas.isEmpty() && !showsSomething(m_canvas))
        hideCanvas();
    if (!m_awaitedCanvas.isEmpty() && showsSomething(m_awaitedCanvas)) {
        const auto awaited = std::exchange(m_awaitedCanvas, QString {});
        if (m_mode == Focus && m_selected == awaited && m_canvas != awaited) {
            m_canvas = awaited;
            emit canvasChanged();
        }
    }
    m_canvasesLeftOpen.removeIf([this](const QString& id) { return !m_sessions->containsSession(id); });
}
void DesktopStateModel::remember(const QString& id)
{
    if (const auto session = m_sessions ? m_sessions->session(id) : std::nullopt)
        m_computers.insert(id, { session->ownerUserId, session->hostDeviceId });
}
void DesktopStateModel::depart(const QString& id, qsizetype place)
{
    if (m_closing.remove(id) || !m_computers.contains(id)) {
        unstageSession(id);
        return;
    }
    const bool shown = m_selected == id;
    m_departures.append({ id, m_computers.take(id), place, shown && m_standIn != id });
    if (m_departures.size() > 64)
        m_departures.removeFirst();
    m_staged.removeAt(place);
    if (shown || m_canvas == id || m_staged.isEmpty())
        hideCanvas();
    emit stagedSessionIdsChanged();
    if (shown) {
        m_selected.clear();
        emit selectedSessionIdChanged();
    }
}
QStringList DesktopStateModel::follow()
{
    QStringList followed;
    auto departures = m_departures;
    std::ranges::reverse(departures);
    for (const auto& departure : std::as_const(departures)) {
        const auto next = m_sessions->restartedAs(departure.id, departure.computer.owner, departure.computer.host);
        if (!next)
            continue;
        m_departures.removeIf([&](const Departure& kept) { return kept.id == departure.id; });
        const auto session = m_sessions->session(*next);
        const auto presentation = m_sessions->presentationSession(*next);
        if (!session || session->hidden || !presentation || !presentation->canRetainPresentation
            || m_staged.contains(*next) || m_staged.size() >= 6)
            continue;
        m_staged.insert(std::min(departure.place, m_staged.size()), *next);
        remember(*next);
        emit stagedSessionIdsChanged();
        if (departure.selected && (m_selected.isEmpty() || m_selected == m_standIn)) {
            m_selected = *next;
            m_standIn.clear();
            emit selectedSessionIdChanged();
        }
        followed.append(*next);
    }
    return followed;
}
void DesktopStateModel::attachWindow(QWindow* window, std::optional<QSize> overrideSize)
{
    if (m_window) {
        m_window->removeEventFilter(this);
        disconnect(m_window, &QWindow::activeChanged, this, &DesktopStateModel::watchingChanged);
    }
    m_window = window;
    emit watchingChanged();
    if (!window)
        return;
    connect(window, &QWindow::activeChanged, this, &DesktopStateModel::watchingChanged);
    const auto* screen = window->screen() ? window->screen() : QGuiApplication::primaryScreen();
    const QRect available = screen ? screen->availableGeometry() : QRect(0, 0, 1280, 820);
    window->setMinimumSize(QSize(std::min(820, available.width()), std::min(560, available.height())));
    QRect geometry = m_settings
                         ->value(QStringLiteral("window/geometry"),
                             QRect(available.topLeft() + QPoint(40, 40), QSize(1280, 820)))
                         .toRect();
    if (overrideSize)
        geometry.setSize(*overrideSize);
    geometry.setSize(geometry.size().boundedTo(available.size()).expandedTo(window->minimumSize()));
    geometry.moveLeft(
        std::clamp(geometry.left(), available.left(), available.right() - geometry.width() + 1));
    geometry.moveTop(std::clamp(geometry.top(), available.top(), available.bottom() - geometry.height() + 1));
    window->setGeometry(geometry);
    window->installEventFilter(this);
    if (!overrideSize && m_settings->value(QStringLiteral("window/maximized"), false).toBool())
        window->setWindowState(Qt::WindowMaximized);
}
bool DesktopStateModel::watching() const
{
    return m_window && m_window->isActive();
}
void DesktopStateModel::bringToFront(const QString& activationToken)
{
    if (!m_window)
        return;
    if (m_window->windowStates() & Qt::WindowMinimized)
        m_window->setWindowStates(m_window->windowStates() & ~Qt::WindowMinimized);
    m_window->setVisible(true);
    withActivationToken(activationToken, [this] {
        m_window->raise();
        m_window->requestActivate();
    });
}
// Unlike bringToFront, this leaves the keyboard where the person types: a window closed to the tray
// shows again, a minimized one stays minimized, and the desktop marks the window, for example with
// a taskbar entry that flashes until the person turns to it.
void DesktopStateModel::askForAttention()
{
    if (!m_window)
        return;
    m_window->setVisible(true);
    m_window->raise();
    m_window->alert(0);
}
void DesktopStateModel::saveWindow()
{
    m_windowSave.stop();
    if (!std::exchange(m_windowUnsaved, false))
        return;
    m_settings->setValue(QStringLiteral("window/maximized"), m_windowMaximized);
    if (m_windowGeometry.isValid())
        m_settings->setValue(QStringLiteral("window/geometry"), m_windowGeometry);
    m_settings->sync();
    if (m_settings->status() != QSettings::NoError) {
        m_error = tr("Kodosi could not save the window preferences.");
        emit lastErrorChanged();
    }
}
void DesktopStateModel::keepShown()
{
    if (m_selected.isEmpty())
        return;
    m_standIn.clear();
    m_restoredSelected.clear();
}
bool DesktopStateModel::eventFilter(QObject* object, QEvent* event)
{
    const auto type = event->type();
    if (object == m_window && type == QEvent::KeyPress)
        keepShown();
    if (object == m_window
        && (type == QEvent::Move || type == QEvent::Resize || type == QEvent::WindowStateChange
            || type == QEvent::Close)) {
        m_windowMaximized = m_window->windowState() == Qt::WindowMaximized;
        if (m_window->windowState() == Qt::WindowNoState)
            m_windowGeometry = m_window->geometry();
        m_windowUnsaved = true;
        if (type == QEvent::Close)
            saveWindow();
        else
            m_windowSave.start();
    }
    return QObject::eventFilter(object, event);
}
}
