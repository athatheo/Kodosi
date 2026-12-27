import Foundation
import KodosiBridge
import Observation

/// An account owns these edits, even when its settings page is closed.
@Observable
final class DosiDraft {
    struct Request {
        let id = UUID()
        let text: String
        let writing: Bool
    }

    let kind: DosiFile.Kind
    var editing = false
    var text = ""
    private(set) var stored: DosiFile?
    private(set) var latest: DosiFile?
    private(set) var message: String?
    private var pending: Request?
    var saving: Bool { pending?.writing == true }
    var changed: Bool { stored.map { text != $0.text } ?? false }

    init(_ kind: DosiFile.Kind) {
        self.kind = kind
    }

    func begin(writing: Bool) -> Request? {
        guard !saving, latest == nil, writing ? stored != nil : !changed else { return nil }
        let request = Request(text: text, writing: writing)
        pending = request
        return request
    }

    @discardableResult
    func finish(_ request: Request, with file: DosiFile?, error: String? = nil) -> Bool {
        guard pending?.id == request.id else { return false }
        pending = nil
        message = error
        guard let file else { return true }
        // A refresh can finish after typing starts. Let the person review the other
        // version before moving an edited draft to a different base.
        if error != nil || (!request.writing && changed) {
            if file.text == text {
                stored = file
            } else if file.revision != stored?.revision {
                latest = file
            }
            return true
        }
        stored = file
        if text == request.text { text = file.text }
        return true
    }

    func resolve(keepDraft: Bool) {
        guard let latest else { return }
        stored = latest
        if !keepDraft { text = latest.text }
        self.latest = nil
        message = nil
    }
}
