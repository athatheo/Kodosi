#include "presentation/DesktopSettings.hpp"
#include "app/AppLanguage.hpp"
#include "terminal/TerminalSettings.hpp"
#include <QDir>
#include <QFileInfo>
#include <QList>
#include <algorithm>
#include <cmath>
namespace kodosi {
namespace {
struct KnownAgent {
    QString id, label;
};
const QList<KnownAgent>& knownAgents()
{
    static const QList<KnownAgent> agents { { QStringLiteral("claude"), QStringLiteral("Claude Code") },
        { QStringLiteral("codex"), QStringLiteral("Codex") }, { QStringLiteral("copilot"), QStringLiteral("Copilot CLI") },
        { QStringLiteral("cursor"), QStringLiteral("Cursor") }, { QStringLiteral("opencode"), QStringLiteral("OpenCode") },
        { QStringLiteral("antigravity"), QStringLiteral("Antigravity CLI") } };
    return agents;
}
const QList<std::pair<QString, bool>>& viewerDefaults()
{
    static const QList<std::pair<QString, bool>> defaults { { QStringLiteral("documents"), true },
        { QStringLiteral("documentPages"), true }, { QStringLiteral("darkDocuments"), false },
        { QStringLiteral("sheets"), true }, { QStringLiteral("darkSheets"), true },
        { QStringLiteral("presentations"), true }, { QStringLiteral("pdfs"), true },
        { QStringLiteral("darkPdfs"), false }, { QStringLiteral("texts"), true } };
    return defaults;
}
}
DesktopSettings::DesktopSettings(std::unique_ptr<QSettings> settings, bool keepRunningByDefault, QObject* parent)
    : QObject(parent)
    , m_settings(std::move(settings))
    , m_keepRunningByDefault(keepRunningByDefault)
{
    const auto family
        = m_settings->value(QStringLiteral("terminal/fontFamily"), QStringLiteral("monospace")).toString();
    if (!family.trimmed().isEmpty() && family.size() <= 256 && !family.contains(QChar::Null))
        m_fontFamily = family;
    m_fontSize = terminalFontPixels.clamp(m_settings->value(QStringLiteral("terminal/fontSize"), 13).toInt());
    m_scrollback
        = terminalScrollbackLines.clamp(m_settings->value(QStringLiteral("terminal/scrollback"), 10000).toInt());
    m_cursor = static_cast<CursorStyle>(
        std::clamp(m_settings->value(QStringLiteral("terminal/cursor"), 0).toInt(), 0, 2));
    const auto line = m_settings->value(QStringLiteral("terminal/lineHeight"), 1.0).toDouble();
    m_lineHeight = std::isfinite(line) ? terminalLineHeights.clamp(line) : 1.0;
    m_blink = m_settings->value(QStringLiteral("terminal/blink"), false).toBool();
    m_directory = m_settings->value(QStringLiteral("terminal/directory")).toString();
    m_branchFolder = m_settings->value(QStringLiteral("terminal/branchFolder")).toString();
    m_computer = m_settings->value(QStringLiteral("terminal/computer")).toString();
    if (const auto keep = m_settings->value(QStringLiteral("app/keepRunning")); keep.isValid())
        m_keepRunning = keep.toBool();
    m_opensCanvas = m_settings->value(QStringLiteral("canvas/opensItself"), true).toBool();
    m_notifies = m_settings->value(QStringLiteral("app/notifies"), true).toBool();
    m_updatesAutomatically = m_settings->value(QStringLiteral("app/updatesAutomatically"), true).toBool();
    m_language = m_settings->value(QStringLiteral("app/language")).toString();
    for (const auto& [name, usual] : viewerDefaults())
        m_viewers.insert(name, m_settings->value(QStringLiteral("viewers/") + name, usual).toBool());
}
QVariantMap DesktopSettings::viewers() const
{
    QVariantMap viewers;
    for (const auto& [name, on] : m_viewers.asKeyValueRange())
        viewers.insert(name, on);
    return viewers;
}
QVariantMap DesktopSettings::shownViews() const
{
    return { { QStringLiteral("docx"), m_viewers.value(QStringLiteral("documents")) },
        { QStringLiteral("xlsx"), m_viewers.value(QStringLiteral("sheets")) },
        { QStringLiteral("pptx"), m_viewers.value(QStringLiteral("presentations")) },
        { QStringLiteral("pdf"), m_viewers.value(QStringLiteral("pdfs")) },
        { QStringLiteral("text"), m_viewers.value(QStringLiteral("texts")) } };
}
QVariantMap DesktopSettings::viewPreferences() const
{
    const auto dark = [this](const QString& name) { return QVariantMap { { QStringLiteral("dark"), m_viewers.value(name) } }; };
    return { { QStringLiteral("docx"),
                 QVariantMap { { QStringLiteral("pages"), m_viewers.value(QStringLiteral("documentPages")) },
                     { QStringLiteral("dark"), m_viewers.value(QStringLiteral("darkDocuments")) } } },
        { QStringLiteral("xlsx"), dark(QStringLiteral("darkSheets")) }, { QStringLiteral("pptx"), QVariantMap {} },
        { QStringLiteral("pdf"), dark(QStringLiteral("darkPdfs")) }, { QStringLiteral("text"), QVariantMap {} } };
}
void DesktopSettings::setViewer(const QString& name, bool on)
{
    if (!m_viewers.contains(name) || m_viewers.value(name) == on)
        return;
    m_viewers.insert(name, on);
    persist();
    emit settingsChanged();
}
QString DesktopSettings::agentOf(const QString& program)
{
    const auto agent = std::ranges::find(knownAgents(), program, &KnownAgent::id);
    return agent == knownAgents().end() ? QStringLiteral("shell") : agent->id;
}
QString DesktopSettings::agentNamed(const QString& name)
{
    const auto agent = std::ranges::find_if(
        knownAgents(), [&](const KnownAgent& known) { return name.contains(known.id, Qt::CaseInsensitive); });
    return agent == knownAgents().end() ? QStringLiteral("shell") : agent->id;
}
QString DesktopSettings::agentLabel(const QString& agent)
{
    const auto known = std::ranges::find(knownAgents(), agent, &KnownAgent::id);
    return known == knownAgents().end() ? tr("Shell") : known->label;
}
QString DesktopSettings::effortLabel(const QString& effort)
{
    if (effort == QStringLiteral("none"))
        return tr("None");
    if (effort == QStringLiteral("minimal"))
        return tr("Minimal");
    if (effort == QStringLiteral("low"))
        return tr("Low");
    if (effort == QStringLiteral("medium"))
        return tr("Medium");
    if (effort == QStringLiteral("high"))
        return tr("High");
    if (effort == QStringLiteral("xhigh"))
        return tr("Extra high");
    if (effort == QStringLiteral("max"))
        return tr("Max");
    return effort.left(1).toUpper() + effort.mid(1);
}
QString DesktopSettings::opening(const QString& agent, bool chat)
{
    if (agent == QStringLiteral("antigravity"))
        return chat ? tr("It works in the chat, in a conversation of its own.") : tr("Its own app runs in the terminal.");
    return chat ? tr("Its chat shows first. Its own app keeps running in the terminal.")
                : tr("Its own app shows first. You can switch to its chat at any time.");
}
QString DesktopSettings::homeDirectory() const
{
    return QDir::homePath();
}
QString DesktopSettings::effectiveWorkingDirectory() const
{
    const QFileInfo info(m_directory);
    return !m_directory.isEmpty() && info.isDir() && info.isReadable() ? info.canonicalFilePath()
                                                                       : homeDirectory();
}
bool DesktopSettings::apply(
    const QString& family, int size, int cursor, double line, int scrollback, bool blink)
{
    if (family.trimmed().isEmpty() || family.size() > 256 || family.contains(QChar::Null)
        || !terminalFontPixels.holds(size) || cursor < 0 || cursor > 2 || !terminalLineHeights.holds(line)
        || !terminalScrollbackLines.holds(scrollback)) {
        m_error = tr("Choose valid terminal settings.");
        emit settingsErrorChanged();
        return false;
    }
    m_fontFamily = family.trimmed();
    m_fontSize = size;
    m_cursor = static_cast<CursorStyle>(cursor);
    m_lineHeight = line;
    m_scrollback = scrollback;
    m_blink = blink;
    const bool saved = persist();
    emit settingsChanged();
    return saved;
}
void DesktopSettings::setWorkingDirectory(const QString& path)
{
    const QFileInfo info(path);
    if (!QDir::isAbsolutePath(path) || !info.isDir() || !info.isReadable())
        return;
    m_directory = info.canonicalFilePath();
    persist();
    emit settingsChanged();
}
void DesktopSettings::setLastComputer(const QString& computer)
{
    if (computer == m_computer)
        return;
    m_computer = computer;
    persist();
    emit settingsChanged();
}
void DesktopSettings::setKeepRunning(bool keep)
{
    if (m_keepRunning == keep)
        return;
    m_keepRunning = keep;
    persist();
    emit settingsChanged();
}
void DesktopSettings::setOpensCanvas(bool opens)
{
    if (opens == m_opensCanvas)
        return;
    m_opensCanvas = opens;
    persist();
    emit settingsChanged();
}
void DesktopSettings::setNotifies(bool notifies)
{
    if (notifies == m_notifies)
        return;
    m_notifies = notifies;
    persist();
    emit settingsChanged();
}
void DesktopSettings::setUpdatesAutomatically(bool automatic)
{
    if (automatic == m_updatesAutomatically)
        return;
    m_updatesAutomatically = automatic;
    persist();
    emit settingsChanged();
}
void DesktopSettings::setLanguage(const QString& language)
{
    if (language == m_language)
        return;
    m_language = language;
    persist();
    emit settingsChanged();
}
QString DesktopSettings::currentLanguage() const
{
    return AppLanguage::current();
}
QString DesktopSettings::nextLanguage() const
{
    return AppLanguage::resolved(m_language);
}
QVariantList DesktopSettings::languages() const
{
    QVariantList languages;
    for (const auto& choice : AppLanguage::choices())
        languages.append(QVariantMap { { QStringLiteral("tag"), choice.tag }, { QStringLiteral("name"), choice.name } });
    return languages;
}
QString DesktopSettings::languageName(const QString& tag) const
{
    return AppLanguage::name(tag);
}
void DesktopSettings::setBranchFolder(const QString& path)
{
    const QFileInfo info(path);
    if (!path.isEmpty() && (!QDir::isAbsolutePath(path) || !info.isDir() || !info.isWritable()))
        return;
    m_branchFolder = path.isEmpty() ? QString {} : info.canonicalFilePath();
    persist();
    emit settingsChanged();
}
void DesktopSettings::resetTerminal()
{
    apply(QStringLiteral("monospace"), 13, Block, 1.0, 10000, false);
}
void DesktopSettings::clearError()
{
    if (!m_error.isEmpty()) {
        m_error.clear();
        emit settingsErrorChanged();
    }
}
bool DesktopSettings::persist()
{
    m_settings->setValue(QStringLiteral("terminal/fontFamily"), m_fontFamily);
    m_settings->setValue(QStringLiteral("terminal/fontSize"), m_fontSize);
    m_settings->setValue(QStringLiteral("terminal/cursor"), static_cast<int>(m_cursor));
    m_settings->setValue(QStringLiteral("terminal/lineHeight"), m_lineHeight);
    m_settings->setValue(QStringLiteral("terminal/scrollback"), m_scrollback);
    m_settings->setValue(QStringLiteral("terminal/blink"), m_blink);
    m_settings->setValue(QStringLiteral("terminal/directory"), m_directory);
    m_settings->setValue(QStringLiteral("terminal/branchFolder"), m_branchFolder);
    m_settings->setValue(QStringLiteral("terminal/computer"), m_computer);
    if (m_keepRunning)
        m_settings->setValue(QStringLiteral("app/keepRunning"), *m_keepRunning);
    m_settings->setValue(QStringLiteral("canvas/opensItself"), m_opensCanvas);
    m_settings->setValue(QStringLiteral("app/notifies"), m_notifies);
    m_settings->setValue(QStringLiteral("app/updatesAutomatically"), m_updatesAutomatically);
    if (m_language.isEmpty())
        m_settings->remove(QStringLiteral("app/language"));
    else
        m_settings->setValue(QStringLiteral("app/language"), m_language);
    for (const auto& [name, on] : m_viewers.asKeyValueRange())
        m_settings->setValue(QStringLiteral("viewers/") + name, on);
    m_settings->sync();
    if (m_settings->status() != QSettings::NoError) {
        m_error = tr("Kodosi could not save its settings.");
        emit settingsErrorChanged();
        return false;
    }
    clearError();
    return true;
}
}
