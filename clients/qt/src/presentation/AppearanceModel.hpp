#pragma once

#include <QObject>
#include <QSettings>
#include <QString>
#include <QVariantMap>

#include <functional>
#include <memory>

namespace kodosi {

class AppearanceModel final : public QObject {
    Q_OBJECT
    Q_PROPERTY(Preference preference READ preference NOTIFY preferenceChanged FINAL)
    Q_PROPERTY(bool dark READ dark NOTIFY darkChanged FINAL)
    Q_PROPERTY(bool keepsTerminalsDark READ keepsTerminalsDark NOTIFY terminalLookChanged FINAL)
    Q_PROPERTY(QString terminalLook READ terminalLook NOTIFY terminalLookChanged FINAL)
    Q_PROPERTY(bool reduceMotion READ reduceMotion NOTIFY reduceMotionChanged FINAL)
    Q_PROPERTY(bool systemReducesMotion READ systemReducesMotion NOTIFY reduceMotionChanged FINAL)
    Q_PROPERTY(bool summaryFirst READ summaryFirst NOTIFY summaryFirstChanged FINAL)
    Q_PROPERTY(TextSize textSize READ textSize NOTIFY textSizeChanged FINAL)
    Q_PROPERTY(qreal textScale READ textScale NOTIFY textSizeChanged FINAL)
    Q_PROPERTY(QString initialsFamily READ initialsFamily NOTIFY initialsFamilyChanged FINAL)
    Q_PROPERTY(AppFont appFont READ appFont NOTIFY appFontChanged FINAL)
    Q_PROPERTY(QString fontFamily READ fontFamily NOTIFY appFontChanged FINAL)
    Q_PROPERTY(QString settingsError READ settingsError NOTIFY settingsErrorChanged FINAL)

public:
    enum class Preference {
        System = 0,
        Light = 1,
        Dark = 2,
    };
    Q_ENUM(Preference)

    enum class TextSize {
        Small = 0,
        Normal = 1,
        Large = 2,
        Larger = 3,
    };
    Q_ENUM(TextSize)

    // QML reads the values of both enums by name alone, so these differ from Preference's.
    enum class AppFont {
        SystemFont = 0,
        KodosiFont = 1,
    };
    Q_ENUM(AppFont)

    struct StyleHooks {
        std::function<Qt::ColorScheme()> colorScheme;
        std::function<void(Qt::ColorScheme)> setColorScheme;
        std::function<void()> unsetColorScheme;
    };

    explicit AppearanceModel(std::unique_ptr<QSettings> settings, QObject* parent = nullptr);
    AppearanceModel(
        std::unique_ptr<QSettings> settings,
        StyleHooks styleHooks,
        QObject* parent = nullptr);

    [[nodiscard]] Preference preference() const noexcept;
    [[nodiscard]] bool dark() const noexcept;
    [[nodiscard]] bool keepsTerminalsDark() const noexcept;
    [[nodiscard]] QString terminalLook() const;
    [[nodiscard]] bool reduceMotion() const noexcept;
    [[nodiscard]] bool systemReducesMotion() const noexcept;
    [[nodiscard]] bool summaryFirst() const noexcept;
    [[nodiscard]] TextSize textSize() const noexcept;
    [[nodiscard]] qreal textScale() const noexcept;
    // The family that the font database gives Kodosi NF, which sets people's initials.
    [[nodiscard]] QString initialsFamily() const;
    void setInitialsFamily(const QString& family);
    [[nodiscard]] AppFont appFont() const noexcept;
    // The family of the app's own text: Kodosi NF when the person chose it, else the system's.
    [[nodiscard]] QString fontFamily() const;
    void setFontFamilies(const QString& system, const QString& kodosi);
    [[nodiscard]] QString settingsError() const;

    Q_INVOKABLE [[nodiscard]] bool setPreference(int preference);
    Q_INVOKABLE [[nodiscard]] bool setKeepsTerminalsDark(bool enabled);
    Q_INVOKABLE [[nodiscard]] bool setReducesMotion(bool enabled);
    Q_INVOKABLE [[nodiscard]] bool setSummaryFirst(bool enabled);
    Q_INVOKABLE [[nodiscard]] bool setTextSize(int size);
    Q_INVOKABLE [[nodiscard]] bool setAppFont(int font);
    Q_INVOKABLE [[nodiscard]] static int stableIndex(const QString& key, int count);
    Q_INVOKABLE [[nodiscard]] static int stableBits(const QString& key);
    // Only promote an agent's summary above the terminal name when the subtitle line is free to
    // show the terminal name instead of a connection or status message.
    Q_INVOKABLE [[nodiscard]] static QString leadingSummary(const QVariantMap& session, bool summaryFirst);

    void followSystemColorScheme(Qt::ColorScheme scheme);
    void followSystemMotion(bool reduced);

signals:
    void preferenceChanged();
    void darkChanged();
    void terminalLookChanged();
    void reduceMotionChanged();
    void summaryFirstChanged();
    void textSizeChanged();
    void initialsFamilyChanged();
    void appFontChanged();
    void settingsErrorChanged();

private:
    std::unique_ptr<QSettings> m_settings;
    StyleHooks m_styleHooks;
    Preference m_preference = Preference::System;
    bool m_dark = false;
    bool m_keepsTerminalsDark = false;
    bool m_systemReducesMotion = false;
    bool m_reducesMotion = false;
    bool m_summaryFirst = false;
    TextSize m_textSize = TextSize::Normal;
    QString m_initialsFamily;
    AppFont m_appFont = AppFont::SystemFont;
    QString m_systemFamily;
    QString m_kodosiFamily;
    QString m_settingsError;

    [[nodiscard]] bool store(const QString& key, const QVariant& value);
    [[nodiscard]] bool persist(Preference preference);
    void applyPreference();
    void updateDark(Qt::ColorScheme scheme);
    void updateMotion(bool system, bool chosen);
    void setError(QString error);
};

}
