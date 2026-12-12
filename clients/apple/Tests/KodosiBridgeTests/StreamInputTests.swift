import CoreGraphics
import KodosiBridge
@testable import KodosiDesign
import Testing

@MainActor
private final class RecordingTarget: InputTarget {
    var events: [ViewerInput] = []

    func send(_ input: ViewerInput) {
        events.append(input)
    }

    func placement(in _: CGSize) -> VideoPlacement? {
        let source = CGSize(width: 100, height: 50)
        return VideoPlacement(source: source, look: CGRect(origin: .zero, size: source))
    }

    #if os(iOS)
        func zoom(by _: CGFloat, at _: CGPoint, in _: CGSize) {}
        func pan(by _: CGSize, in _: CGSize) {}
    #endif
}

@MainActor
struct StreamInputTests {
    private let size = CGSize(width: 100, height: 100)
    private let start = CGPoint(x: 8, y: 36)
    private let end = CGPoint(x: 24, y: 50)
    private let target = RecordingTarget()

    @Test func `interrupted drag ends on its own target`() throws {
        let shift = try #require(ViewerKeys.key(macKeyCode: 56))
        let letter = try #require(ViewerKeys.key(macKeyCode: 0))
        var held = InputPresses()
        held.key(shift, typed: nil, down: true, modifiers: .shift, on: target)
        for _ in 0 ..< 2 {
            held.key(letter, typed: "A", down: true, modifiers: .shift, on: target)
        }
        held.mouse(.mousePressed, at: start, in: size, on: target, button: .left, clicks: 2)
        held.mouse(.mouseMoved, at: end, in: size, on: target, button: .left)
        held.release(on: target)
        held.release(on: target)
        #expect(target.events.count == 8)
        #expect(Array(target.events.suffix(3)) == [
            .mouse(.mouseReleased, x: 24, y: 25, button: .left, clicks: 2),
            .key(letter, typed: "A", down: false, modifiers: []),
            .key(shift, typed: nil, down: false, modifiers: []),
        ])

        let next = RecordingTarget()
        held.mouse(.mouseMoved, at: end, in: size, on: next, button: .left)
        held.mouse(.mouseReleased, at: end, in: size, on: next, button: .left)
        held.key(letter, typed: "a", down: false, modifiers: [], on: next)
        #expect(next.events.isEmpty)
    }

    @Test func `missing or collapsed picture cannot strand A button`() {
        var held = InputPresses()
        held.mouse(.mousePressed, at: .zero, in: size, on: target, button: .left)
        held.mouse(.mouseMoved, at: start, in: size, on: target, button: .left)
        held.mouse(.mouseReleased, at: end, in: size, on: target, button: .left)
        #expect(target.events.isEmpty)

        held.mouse(.mousePressed, at: start, in: size, on: target, button: .right, clicks: 1)
        held.mouse(.mouseMoved, at: end, in: size, on: target, button: .right)
        held.mouse(.mouseReleased, at: end, in: .zero, on: target, button: .right, clicks: 1)
        held.release(on: target)
        #expect(target.events.count == 3)
        #expect(target.events.last == .mouse(.mouseReleased, x: 24, y: 25, button: .right, clicks: 1))
    }

    @Test func `menu consumes only its own button up`() {
        var held = InputPresses()
        held.mouse(.mousePressed, at: start, in: size, on: target, button: .right, clicks: 1)
        held.mouse(.mousePressed, at: end, in: size, on: target, button: .left, clicks: 1)
        held.mouse(.mouseReleased, at: end, in: size, on: target, button: .left)
        held.releaseButton(on: target)
        held.mouse(.mouseReleased, at: end, in: size, on: target, button: .right)
        #expect(target.events == [
            .mouse(.mousePressed, x: 8, y: 11, button: .right, clicks: 1),
            .mouse(.mouseReleased, x: 8, y: 11, button: .right, clicks: 1),
        ])
    }
}
