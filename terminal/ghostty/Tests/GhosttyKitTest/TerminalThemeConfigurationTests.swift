@testable import GhosttyTerminal
import Testing

struct TerminalThemeConfigurationTests {
    @Test
    func `command builder preserves insertion order`() {
        let configuration = TerminalConfiguration {
            $0.withFontSize(13)
            $0.withCursorStyle(.bar)
            $0.withCursorStyleBlink(false)
            $0.withBackground("#101010")
        }

        #expect(
            configuration.rendered
                == """
                font-size = 13
                cursor-style = bar
                cursor-style-blink = false
                background = #101010
                """
        )
    }

    @Test
    func `machine numeric configuration is ungrouped decimal text`() {
        let configuration = TerminalConfiguration {
            $0.withFontSize(1234.5)
            $0.withMinimumContrast(1.1)
        }
        #expect(configuration.rendered == """
        font-size = 1234.5
        minimum-contrast = 1.1
        """)
    }
}
