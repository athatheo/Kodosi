import Foundation
import UniformTypeIdentifiers

public extension NSItemProvider {
    nonisolated var pictureType: UTType? {
        registeredContentTypes.first { $0.conforms(to: .image) }
    }

    nonisolated var fileType: UTType? {
        let types = registeredContentTypes.filter { $0.conforms(to: .data) && !$0.conforms(to: .url) }
        guard suggestedName != nil || !registeredContentTypesForOpenInPlace.isEmpty
            || !types.contains(where: { $0.conforms(to: .text) })
        else { return nil }
        return types.first
    }
}
