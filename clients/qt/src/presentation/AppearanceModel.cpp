#include "presentation/AppearanceModel.hpp"

#include "presentation/DesktopSettings.hpp"

#include <QAccessibilityHints>
#include <QGuiApplication>
#include <QStyleHints>

#include <optional>
#include <utility>

namespace kodosi {
namespace {

const auto preferenceKey = QStringLiteral("appearance/preference");
const auto motionKey = QStringLiteral("appearance/reduceMotion");
const auto terminalsKey = QStringLiteral("appearance/keepTerminalsDark");
const auto summaryKey = QStringLiteral("appearance/summaryFirst");
const auto textSizeKey = QStringLiteral("appearance/textSize");
const auto appFontKey = QStringLiteral("appearance/appFont");
const QStringList appFontNames { QStringLiteral("system"), QStringLiteral("kodosi") };
const QStringList textSizeNames { QStringLiteral("small"), QStringLiteral("normal"), QStringLiteral("large"),
    QStringLiteral("larger") };

QString preferenceName(const AppearanceModel::Preference preference)
{
    switch (preference) {
    case AppearanceModel::Preference::System:
        return QStringLiteral("system");
    case AppearanceModel::Preference::Light:
        return QStringLiteral("light");
    case AppearanceModel::Preference::Dark:
        return QStringLiteral("dark");
    }
    return {};
}

std::optional<AppearanceModel::Preference> preferenceFromName(const QString& name)
{
    if (name == QStringLiteral("system"))
        return AppearanceModel::Preference::System;
    if (name == QStringLiteral("light"))
        return AppearanceModel::Preference::Light;
    if (name == QStringLiteral("dark"))
        return AppearanceModel::Preference::Dark;
    return std::nullopt;
}

AppearanceModel::StyleHooks applicationStyleHooks()
{
    auto* hints = QGuiApplication::styleHints();
    Q_ASSERT(hints != nullptr);
    return {
        .colorScheme = [hints] { return hints->colorScheme(); },
        .setColorScheme =
            [hints](const Qt::ColorScheme scheme) {
                hints->setColorScheme(scheme);
            },
        .unsetColorScheme = [hints] { hints->unsetColorScheme(); },
    };
}

}

AppearanceModel::AppearanceModel(std::unique_ptr<QSettings> settings, QObject* parent)
    : AppearanceModel(std::move(settings), applicationStyleHooks(), parent)
{
    auto* hints = QGuiApplication::styleHints();
    connect(hints, &QStyleHints::colorSchemeChanged, this, &AppearanceModel::followSystemColorScheme);
    const auto* accessibility = hints->accessibility();
    connect(
        accessibility,
        &QAccessibilityHints::motionPreferenceChanged,
        this,
        [this](const Qt::MotionPreference motion) {
            followSystemMotion(motion == Qt::MotionPreference::ReducedMotion);
        });
    followSystemMotion(accessibility->motionPreference() == Qt::MotionPreference::ReducedMotion);
}

AppearanceModel::AppearanceModel(
    std::unique_ptr<QSettings> settings,
    StyleHooks styleHooks,
    QObject* parent)
    : QObject(parent)
    , m_settings(std::move(settings))
    , m_styleHooks(std::move(styleHooks))
{
    Q_ASSERT(m_settings != nullptr);
    Q_ASSERT(m_styleHooks.colorScheme);
    Q_ASSERT(m_styleHooks.setColorScheme);
    Q_ASSERT(m_styleHooks.unsetColorScheme);
    m_preference = preferenceFromName(m_settings->value(preferenceKey).toString()).value_or(Preference::System);
    m_reducesMotion = m_settings->value(motionKey).toString() == QStringLiteral("true");
    m_keepsTerminalsDark = m_settings->value(terminalsKey).toString() == QStringLiteral("true");
    m_summaryFirst = m_settings->value(summaryKey).toString() == QStringLiteral("true");
    const auto storedSize = textSizeNames.indexOf(m_settings->value(textSizeKey).toString());
    m_textSize = storedSize < 0 ? TextSize::Normal : static_cast<TextSize>(storedSize);
    const auto storedFont = appFontNames.indexOf(m_settings->value(appFontKey).toString());
    m_appFont = storedFont < 0 ? AppFont::SystemFont : static_cast<AppFont>(storedFont);
    applyPreference();
}

AppearanceModel::Preference AppearanceModel::preference() const noexcept
{
    return m_preference;
}

namespace {
quint64 stableHash(const QString& key)
{
    quint64 hash = 0xCBF29CE484222325ULL;
    for (const auto byte : key.toUtf8()) {
        hash ^= static_cast<quint8>(byte);
        hash *= 0x00000100000001B3ULL;
    }
    return hash;
}
}

int AppearanceModel::stableIndex(const QString& key, const int count)
{
    return count > 0 ? static_cast<int>(stableHash(key) % static_cast<quint64>(count)) : 0;
}

int AppearanceModel::stableBits(const QString& key)
{
    return static_cast<int>(stableHash(key) & 0xFFFFULL);
}

bool AppearanceModel::dark() const noexcept
{
    return m_dark;
}

bool AppearanceModel::keepsTerminalsDark() const noexcept
{
    return m_keepsTerminalsDark;
}

QString AppearanceModel::terminalLook() const
{
    return m_dark || m_keepsTerminalsDark ? QStringLiteral("dark") : QStringLiteral("light");
}

bool AppearanceModel::reduceMotion() const noexcept
{
    return m_systemReducesMotion || m_reducesMotion;
}

bool AppearanceModel::systemReducesMotion() const noexcept
{
    return m_systemReducesMotion;
}

bool AppearanceModel::summaryFirst() const noexcept
{
    return m_summaryFirst;
}

AppearanceModel::TextSize AppearanceModel::textSize() const noexcept
{
    return m_textSize;
}

QString AppearanceModel::initialsFamily() const
{
    return m_initialsFamily;
}

void AppearanceModel::setInitialsFamily(const QString& family)
{
    if (m_initialsFamily == family)
        return;
    m_initialsFamily = family;
    emit initialsFamilyChanged();
}

AppearanceModel::AppFont AppearanceModel::appFont() const noexcept
{
    return m_appFont;
}

QString AppearanceModel::fontFamily() const
{
    return m_appFont == AppFont::KodosiFont && !m_kodosiFamily.isEmpty() ? m_kodosiFamily : m_systemFamily;
}

void AppearanceModel::setFontFamilies(const QString& system, const QString& kodosi)
{
    if (m_systemFamily == system && m_kodosiFamily == kodosi)
        return;
    m_systemFamily = system;
    m_kodosiFamily = kodosi;
    emit appFontChanged();
}

qreal AppearanceModel::textScale() const noexcept
{
    switch (m_textSize) {
    case TextSize::Small:
        return 0.92;
    case TextSize::Normal:
        return 1;
    case TextSize::Large:
        return 1.08;
    case TextSize::Larger:
        return 1.16;
    }
    return 1;
}

QString AppearanceModel::leadingSummary(const QVariantMap& session, const bool summaryFirst)
{
    const auto connection = session.value(QStringLiteral("connectionState")).toString();
    const auto status = session.value(QStringLiteral("status")).toString();
    const bool troubled = connection == QStringLiteral("blocked") || status == QStringLiteral("offline")
        || (connection == QStringLiteral("offline") && !session.value(QStringLiteral("message")).toString().isEmpty());
    if (!summaryFirst || troubled || connection == QStringLiteral("connecting") || status != QStringLiteral("running")
        || DesktopSettings::agentOf(session.value(QStringLiteral("program")).toString()) == QStringLiteral("shell")) {
        return {};
    }
    return session.value(QStringLiteral("activity")).toString();
}

QString AppearanceModel::settingsError() const
{
    return m_settingsError;
}

bool AppearanceModel::setPreference(const int preference)
{
    if (preference < static_cast<int>(Preference::System)
        || preference > static_cast<int>(Preference::Dark)) {
        setError(tr(
            "Appearance was not saved because the selected preference is invalid."));
        return false;
    }
    const auto candidate = static_cast<Preference>(preference);
    if (candidate == m_preference) {
        if (!m_settingsError.isEmpty() && !persist(candidate)) {
            return false;
        }
        setError({});
        applyPreference();
        return true;
    }
    if (!persist(candidate)) {
        return false;
    }
    m_preference = candidate;
    setError({});
    emit preferenceChanged();
    applyPreference();
    return true;
}

bool AppearanceModel::setKeepsTerminalsDark(const bool enabled)
{
    if (enabled == m_keepsTerminalsDark) {
        return true;
    }
    if (!store(terminalsKey, enabled ? QStringLiteral("true") : QStringLiteral("false"))) {
        setError(tr(
            "Appearance settings could not be written. The previous preference remains active."));
        return false;
    }
    setError({});
    m_keepsTerminalsDark = enabled;
    emit terminalLookChanged();
    return true;
}

bool AppearanceModel::setReducesMotion(const bool enabled)
{
    if (enabled == m_reducesMotion) {
        return true;
    }
    if (!store(motionKey, enabled ? QStringLiteral("true") : QStringLiteral("false"))) {
        setError(tr(
            "Motion settings could not be written. The previous choice remains active."));
        return false;
    }
    setError({});
    updateMotion(m_systemReducesMotion, enabled);
    return true;
}

bool AppearanceModel::setTextSize(const int size)
{
    if (size < 0 || size >= textSizeNames.size()) {
        return false;
    }
    const auto chosen = static_cast<TextSize>(size);
    if (chosen == m_textSize) {
        return true;
    }
    if (!store(textSizeKey, textSizeNames.at(size))) {
        setError(tr(
            "Text size settings could not be written. The previous choice remains active."));
        return false;
    }
    setError({});
    m_textSize = chosen;
    emit textSizeChanged();
    return true;
}

bool AppearanceModel::setAppFont(const int font)
{
    if (font < 0 || font >= appFontNames.size()) {
        return false;
    }
    const auto chosen = static_cast<AppFont>(font);
    if (chosen == m_appFont) {
        return true;
    }
    if (!store(appFontKey, appFontNames.at(font))) {
        setError(tr(
            "App font settings could not be written. The previous choice remains active."));
        return false;
    }
    setError({});
    m_appFont = chosen;
    emit appFontChanged();
    return true;
}

bool AppearanceModel::setSummaryFirst(const bool enabled)
{
    if (enabled == m_summaryFirst) {
        return true;
    }
    if (!store(summaryKey, enabled ? QStringLiteral("true") : QStringLiteral("false"))) {
        setError(tr(
            "Title settings could not be written. The previous choice remains active."));
        return false;
    }
    setError({});
    m_summaryFirst = enabled;
    emit summaryFirstChanged();
    return true;
}

void AppearanceModel::followSystemColorScheme(const Qt::ColorScheme scheme)
{
    updateDark(scheme);
}

void AppearanceModel::followSystemMotion(const bool reduced)
{
    updateMotion(reduced, m_reducesMotion);
}

bool AppearanceModel::store(const QString& key, const QVariant& value)
{
    const auto existed = m_settings->contains(key);
    const auto previous = m_settings->value(key);
    m_settings->setValue(key, value);
    m_settings->sync();
    if (m_settings->status() == QSettings::NoError) {
        return true;
    }
    if (existed) {
        m_settings->setValue(key, previous);
    } else {
        m_settings->remove(key);
    }
    m_settings->sync();
    return false;
}

bool AppearanceModel::persist(const Preference preference)
{
    if (store(preferenceKey, preferenceName(preference))) {
        return true;
    }
    setError(tr(
        "Appearance settings could not be written. The previous preference remains active."));
    return false;
}

void AppearanceModel::applyPreference()
{
    switch (m_preference) {
    case Preference::System:
        m_styleHooks.unsetColorScheme();
        updateDark(m_styleHooks.colorScheme());
        break;
    case Preference::Light:
        m_styleHooks.setColorScheme(Qt::ColorScheme::Light);
        updateDark(Qt::ColorScheme::Light);
        break;
    case Preference::Dark:
        m_styleHooks.setColorScheme(Qt::ColorScheme::Dark);
        updateDark(Qt::ColorScheme::Dark);
        break;
    }
}

void AppearanceModel::updateDark(const Qt::ColorScheme scheme)
{
    const bool dark = m_preference == Preference::Dark
        || (m_preference == Preference::System && scheme == Qt::ColorScheme::Dark);
    if (m_dark == dark) {
        return;
    }
    const auto look = terminalLook();
    m_dark = dark;
    emit darkChanged();
    if (terminalLook() != look) {
        emit terminalLookChanged();
    }
}

void AppearanceModel::updateMotion(const bool system, const bool chosen)
{
    if (m_systemReducesMotion == system && m_reducesMotion == chosen) {
        return;
    }
    m_systemReducesMotion = system;
    m_reducesMotion = chosen;
    emit reduceMotionChanged();
}

void AppearanceModel::setError(QString error)
{
    if (m_settingsError == error) {
        return;
    }
    m_settingsError = std::move(error);
    emit settingsErrorChanged();
}

}
