@testable import GhosttyTerminal
import Testing

struct TerminalKeyStrokeTests {
    @Test
    func `synthetic keys only carry text when no shortcut modifier is held`() {
        #expect(TerminalKeyStroke.key(hidUsage: 0x06, modifiers: .ctrl) == TerminalKeyStroke(
            keyCode: 0x08,
            modifiers: .ctrl,
            consumedModifiers: [],
            text: nil,
            unshiftedCodepoint: 99
        ))
        #expect(TerminalKeyStroke.key(hidUsage: 0x05, modifiers: .alt) == TerminalKeyStroke(
            keyCode: 0x0B,
            modifiers: .alt,
            consumedModifiers: [],
            text: "b",
            unshiftedCodepoint: 98
        ))
        #expect(TerminalKeyStroke.key(hidUsage: 0x2D, modifiers: .shift).text == "_")
        #expect(TerminalKeyStroke.key(hidUsage: 0x52) == TerminalKeyStroke(
            keyCode: 0x7E,
            modifiers: [],
            consumedModifiers: [],
            text: nil,
            unshiftedCodepoint: 0
        ))
    }
}

struct TerminalHardwareKeyMapTests {
    @Test
    func `hid usages map to distinct mac virtual key codes`() {
        let keyCodes = TerminalHardwareKeyMap.macKeyCodes.values
        #expect(Set(keyCodes).count == keyCodes.count)
    }

    @Test
    func `us layout characters round trip through their keys`() {
        for usage in TerminalHardwareKeyMap.macKeyCodes.keys {
            for shifted in [false, true] {
                guard let character = TerminalHardwareKeyMap.character(
                    forHIDUsage: usage,
                    shifted: shifted
                ) else { continue }
                let key = TerminalHardwareKeyMap.hidUsage(for: character)
                #expect(key?.usage == usage)
                #expect(key?.shifted == (shifted && character != " "))
            }
        }
        #expect(TerminalHardwareKeyMap.isModifier(hidUsage: 0xE0))
        #expect(!TerminalHardwareKeyMap.isModifier(hidUsage: 0x28))
    }
}
