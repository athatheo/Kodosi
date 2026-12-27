#pragma once

#include "presentation/settings/TerminalSettings.hpp"

#include <QObject>
#include <QSettings>
#include <QStringList>
#include <QVariantList>
#include <QVariantMap>

#include <memory>

namespace kodosi {

/// What the person chose for this computer. The settings file holds it.
class DesktopSettings final : public QObject {
    Q_OBJECT
    /// system, light or dark.
    Q_PROPERTY(QString appearance READ appearance WRITE setAppearance NOTIFY changed FINAL)
    /// small, normal, large or larger.
    Q_PROPERTY(QString textSize READ textSize WRITE setTextSize NOTIFY changed FINAL)
    /// system or kodosi.
    Q_PROPERTY(QString appFont READ appFont WRITE setAppFont NOTIFY changed FINAL)
    Q_PROPERTY(bool reducesMotion READ reducesMotion WRITE setReducesMotion NOTIFY changed FINAL)
    /// Sessions are named by what they do instead of by their name.
    Q_PROPERTY(bool summaryFirst READ summaryFirst WRITE setSummaryFirst NOTIFY changed FINAL)
    Q_PROPERTY(kodosi::TerminalSettings terminal READ terminal WRITE setTerminal NOTIFY changed FINAL)
    Q_PROPERTY(kodosi::TerminalSettings usualTerminal READ usualTerminal CONSTANT FINAL)
    Q_PROPERTY(bool keepsTerminalsDark READ keepsTerminalsDark WRITE setKeepsTerminalsDark NOTIFY changed FINAL)
    Q_PROPERTY(QString homeDirectory READ homeDirectory CONSTANT FINAL)
    /// Where the last session started.
    Q_PROPERTY(QString workingDirectory READ workingDirectory NOTIFY changed FINAL)
    Q_PROPERTY(QString lastComputer READ lastComputer WRITE setLastComputer NOTIFY changed FINAL)
    /// Where new branches get their folders. Empty for beside the repository.
    Q_PROPERTY(QString branchFolder READ branchFolder WRITE setBranchFolder NOTIFY changed FINAL)
    Q_PROPERTY(bool keepRunning READ keepRunning WRITE setKeepRunning NOTIFY changed FINAL)
    Q_PROPERTY(bool keepRunningChosen READ keepRunningChosen NOTIFY changed FINAL)
    Q_PROPERTY(bool opensCanvas READ opensCanvas WRITE setOpensCanvas NOTIFY changed FINAL)
    Q_PROPERTY(bool showsCode READ showsCode WRITE setShowsCode NOTIFY changed FINAL)
    Q_PROPERTY(bool codeServers READ codeServers WRITE setCodeServers NOTIFY changed FINAL)
    Q_PROPERTY(bool notifies READ notifies WRITE setNotifies NOTIFY changed FINAL)
    Q_PROPERTY(bool updatesAutomatically READ updatesAutomatically WRITE setUpdatesAutomatically NOTIFY changed FINAL)
    Q_PROPERTY(QVariantMap viewers READ viewers NOTIFY changed FINAL)
    /// Empty for the language of the system.
    Q_PROPERTY(QString language READ language WRITE setLanguage NOTIFY changed FINAL)
    Q_PROPERTY(QString currentLanguage READ currentLanguage CONSTANT FINAL)
    /// The name of the language that the app has after a restart. Empty when it stays.
    Q_PROPERTY(QString nextLanguage READ nextLanguage NOTIFY changed FINAL)
    Q_PROPERTY(QVariantList languages READ languages CONSTANT FINAL)
    /// Why the last choice was not saved.
    Q_PROPERTY(QString error MEMBER m_error NOTIFY changed FINAL)

public:
    explicit DesktopSettings(std::unique_ptr<QSettings> file, bool keepRunningByDefault = true);

    [[nodiscard]] QString appearance() const { return m_file->value(u"appearance/preference", QStringLiteral("dark")).toString(); }
    void setAppearance(const QString& name) { store(u"appearance/preference", name); }
    [[nodiscard]] QString textSize() const { return m_file->value(u"appearance/textSize", QStringLiteral("normal")).toString(); }
    void setTextSize(const QString& name) { store(u"appearance/textSize", name); }
    [[nodiscard]] QString appFont() const { return m_file->value(u"appearance/appFont", QStringLiteral("system")).toString(); }
    void setAppFont(const QString& name) { store(u"appearance/appFont", name); }
    [[nodiscard]] bool reducesMotion() const { return m_file->value(u"appearance/reduceMotion").toBool(); }
    void setReducesMotion(bool on) { store(u"appearance/reduceMotion", on); }
    [[nodiscard]] bool summaryFirst() const { return m_file->value(u"appearance/summaryFirst").toBool(); }
    void setSummaryFirst(bool on) { store(u"appearance/summaryFirst", on); }
    [[nodiscard]] TerminalSettings terminal() const;
    void setTerminal(const TerminalSettings& settings);
    [[nodiscard]] static TerminalSettings usualTerminal() { return {}; }
    [[nodiscard]] bool keepsTerminalsDark() const { return m_file->value(u"appearance/keepTerminalsDark").toBool(); }
    void setKeepsTerminalsDark(bool on) { store(u"appearance/keepTerminalsDark", on); }
    [[nodiscard]] QString homeDirectory() const;
    [[nodiscard]] QString workingDirectory() const;
    void setWorkingDirectory(const QString& path);
    [[nodiscard]] QString lastComputer() const { return m_file->value(u"terminal/computer").toString(); }
    void setLastComputer(const QString& id) { store(u"terminal/computer", id); }
    [[nodiscard]] QString branchFolder() const { return m_file->value(u"terminal/branchFolder").toString(); }
    void setBranchFolder(const QString& path) { store(u"terminal/branchFolder", path); }
    [[nodiscard]] bool keepRunning() const { return m_file->value(u"app/keepRunning", m_keepRunningByDefault).toBool(); }
    [[nodiscard]] bool keepRunningChosen() const { return m_file->contains(u"app/keepRunning"); }
    void setKeepRunning(bool on) { store(u"app/keepRunning", on); }
    [[nodiscard]] bool opensCanvas() const { return m_file->value(u"canvas/opensItself", true).toBool(); }
    void setOpensCanvas(bool on) { store(u"canvas/opensItself", on); }
    [[nodiscard]] bool showsCode() const { return m_file->value(u"canvas/showsCode", false).toBool(); }
    void setShowsCode(bool on) { store(u"canvas/showsCode", on); }
    /// Whether a jump in Code asks the language's server. Someone can read without one.
    [[nodiscard]] bool codeServers() const { return m_file->value(u"canvas/codeServers", true).toBool(); }
    void setCodeServers(bool on) { store(u"canvas/codeServers", on); }
    [[nodiscard]] bool notifies() const { return m_file->value(u"app/notifies", true).toBool(); }
    void setNotifies(bool on) { store(u"app/notifies", on); }
    [[nodiscard]] bool updatesAutomatically() const { return m_file->value(u"app/updatesAutomatically", true).toBool(); }
    void setUpdatesAutomatically(bool on) { store(u"app/updatesAutomatically", on); }
    [[nodiscard]] QVariantMap viewers() const;
    Q_INVOKABLE void setViewer(const QString& name, bool on);
    [[nodiscard]] QString language() const { return m_file->value(u"app/language").toString(); }
    void setLanguage(const QString& tag) { store(u"app/language", tag); }
    [[nodiscard]] QString currentLanguage() const;
    [[nodiscard]] QString nextLanguage() const;
    [[nodiscard]] QVariantList languages() const;
    /// The fixed-width fonts of this computer.
    Q_INVOKABLE [[nodiscard]] static QStringList fixedFonts();

signals:
    void changed();

private:
    const std::unique_ptr<QSettings> m_file;
    const bool m_keepRunningByDefault;
    QString m_error;

    void store(QAnyStringView key, const QVariant& value);
    void save();
};

}
