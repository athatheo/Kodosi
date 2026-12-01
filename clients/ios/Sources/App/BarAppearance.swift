import KodosiDesign
import SwiftUI
import UIKit

enum BarAppearance {
    static func apply(_ appFont: AppFont) {
        let ink = color(\.ink)
        let navigation = UINavigationBarAppearance()
        navigation.largeTitleTextAttributes = [
            .font: font(appFont, .largeTitle, size: 34, weight: .semibold),
            .kern: appFont == .kodosi ? 0 : -0.6,
            .foregroundColor: ink,
        ]
        navigation.titleTextAttributes = [
            .font: font(appFont, .headline, size: 17, weight: .semibold),
            .kern: appFont == .kodosi ? 0 : -0.2,
            .foregroundColor: ink,
        ]
        let facts: [NSAttributedString.Key: Any] = [
            .font: font(appFont, .footnote, size: 13, weight: .regular),
            .foregroundColor: color(\.inkMuted),
        ]
        navigation.subtitleTextAttributes = facts
        navigation.largeSubtitleTextAttributes = facts
        style(UINavigationBar.appearance(), navigation)
        // An appearance reaches only the bars made after it.
        for case let scene as UIWindowScene in UIApplication.shared.connectedScenes {
            for window in scene.windows {
                restyle(window, navigation)
            }
        }

        let tabs = UITabBarAppearance()
        for layout in [tabs.stackedLayoutAppearance, tabs.inlineLayoutAppearance, tabs.compactInlineLayoutAppearance] {
            for state in [layout.normal, layout.selected] {
                state.badgeBackgroundColor = color(\.accent)
                state.badgeTextAttributes = [.foregroundColor: color(\.onAccent)]
            }
        }
        UITabBar.appearance().standardAppearance = tabs
        UITabBar.appearance().scrollEdgeAppearance = tabs
    }

    private static func style(_ bar: UINavigationBar, _ navigation: UINavigationBarAppearance) {
        bar.standardAppearance = navigation
        bar.scrollEdgeAppearance = navigation
        bar.compactAppearance = navigation
        bar.compactScrollEdgeAppearance = navigation
    }

    private static func restyle(_ view: UIView, _ navigation: UINavigationBarAppearance) {
        if let bar = view as? UINavigationBar {
            style(bar, navigation)
        }
        for subview in view.subviews {
            restyle(subview, navigation)
        }
    }

    private static func font(_ appFont: AppFont, _ style: UIFont.TextStyle, size: CGFloat, weight: UIFont.Weight) -> UIFont {
        UIFontMetrics(forTextStyle: style).scaledFont(for: KodosiFont.native(appFont, size: size, weight: weight))
    }

    private static func color(_ role: KeyPath<AppTheme.Colors, Color>) -> UIColor {
        let light = UIColor(AppTheme.light.colors[keyPath: role])
        let dark = UIColor(AppTheme.dark.colors[keyPath: role])
        return UIColor { $0.userInterfaceStyle == .dark ? dark : light }
    }
}
