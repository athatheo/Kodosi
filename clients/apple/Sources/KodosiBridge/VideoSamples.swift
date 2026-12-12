import CoreMedia
import Darwin
import Foundation

enum VideoCodec: UInt8, Sendable {
    case h264 = 0
    case hevc = 1

    fileprivate var parameterSets: [UInt8] {
        switch self {
        case .h264: [7, 8]
        case .hevc: [32, 33, 34]
        }
    }

    fileprivate func type(of header: UInt8) -> UInt8 {
        switch self {
        case .h264: header & 0x1F
        case .hevc: (header >> 1) & 0x3F
        }
    }

    fileprivate func isPicture(_ type: UInt8) -> Bool {
        switch self {
        case .h264: type == 1 || type == 5
        case .hevc: type < 32
        }
    }
}

struct VideoSamples {
    private var codec: VideoCodec?
    private var format: CMVideoFormatDescription?

    mutating func sample(of bytes: UnsafeRawBufferPointer, codec: VideoCodec) -> CMSampleBuffer? {
        if codec != self.codec {
            self.codec = codec
            format = nil
        }
        var sets: [UInt8: Data] = [:]
        var slices: [UnsafeRawBufferPointer] = []
        for unit in Self.units(of: bytes) where !unit.isEmpty {
            let type = codec.type(of: bytes[unit.lowerBound])
            if codec.parameterSets.contains(type) {
                sets[type] = Data(bytes[unit])
            } else if codec.isPicture(type) {
                slices.append(UnsafeRawBufferPointer(rebasing: bytes[unit]))
            }
        }
        if !sets.isEmpty {
            let units = codec.parameterSets.compactMap { sets[$0] }
            guard units.count == codec.parameterSets.count else {
                format = nil
                return nil
            }
            format = Self.format(codec, units)
        }
        guard let format, !slices.isEmpty else { return nil }
        return Self.sample(slices, format)
    }

    static func units(of bytes: UnsafeRawBufferPointer) -> [Range<Int>] {
        guard bytes.count >= 3, let base = bytes.baseAddress else { return [] }
        var ranges: [Range<Int>] = []
        var start: Int?
        var at = 2
        // Annex B delimiters end in 01 after at least two zero bytes.
        // Skip directly to candidates, including in large keyframes.
        while at < bytes.count, let one = memchr(base + at, 1, bytes.count - at) {
            let marker = base.distance(to: UnsafeRawPointer(one))
            at = marker + 1
            guard bytes[marker - 1] == 0, bytes[marker - 2] == 0 else { continue }
            if let start {
                var end = marker - 2
                while end > start, bytes[end - 1] == 0 {
                    end -= 1
                }
                ranges.append(start ..< end)
            }
            start = at
        }
        if let start {
            ranges.append(start ..< bytes.count)
        }
        return ranges
    }

    private static func format(_ codec: VideoCodec, _ units: [Data]) -> CMVideoFormatDescription? {
        let bytes = [UInt8](units.joined())
        let sizes = units.map(\.count)
        let starts = sizes.indices.map { sizes[..<$0].reduce(0, +) }
        return bytes.withUnsafeBufferPointer { joined in
            let sets = starts.map { joined.baseAddress! + $0 }
            var format: CMVideoFormatDescription?
            let status = switch codec {
            case .h264:
                CMVideoFormatDescriptionCreateFromH264ParameterSets(
                    allocator: kCFAllocatorDefault, parameterSetCount: sets.count, parameterSetPointers: sets,
                    parameterSetSizes: sizes, nalUnitHeaderLength: 4, formatDescriptionOut: &format,
                )
            case .hevc:
                CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                    allocator: kCFAllocatorDefault, parameterSetCount: sets.count, parameterSetPointers: sets,
                    parameterSetSizes: sizes, nalUnitHeaderLength: 4, extensions: nil, formatDescriptionOut: &format,
                )
            }
            return status == noErr ? format : nil
        }
    }

    private static func sample(_ slices: [UnsafeRawBufferPointer], _ format: CMVideoFormatDescription) -> CMSampleBuffer? {
        var size = slices.reduce(0) { $0 + 4 + $1.count }
        var block: CMBlockBuffer?
        var status = CMBlockBufferCreateWithMemoryBlock(
            allocator: kCFAllocatorDefault, memoryBlock: nil, blockLength: size, blockAllocator: kCFAllocatorDefault,
            customBlockSource: nil, offsetToData: 0, dataLength: size, flags: kCMBlockBufferAssureMemoryNowFlag,
            blockBufferOut: &block,
        )
        guard status == noErr, let block else { return nil }
        var offset = 0
        for slice in slices {
            status = withUnsafeBytes(of: UInt32(slice.count).bigEndian) { length in
                CMBlockBufferReplaceDataBytes(with: length.baseAddress!, blockBuffer: block, offsetIntoDestination: offset, dataLength: 4)
            }
            guard status == noErr, let start = slice.baseAddress else { return nil }
            status = CMBlockBufferReplaceDataBytes(
                with: start, blockBuffer: block, offsetIntoDestination: offset + 4, dataLength: slice.count,
            )
            guard status == noErr else { return nil }
            offset += 4 + slice.count
        }
        var sample: CMSampleBuffer?
        status = CMSampleBufferCreateReady(
            allocator: kCFAllocatorDefault, dataBuffer: block, formatDescription: format, sampleCount: 1, sampleTimingEntryCount: 0,
            sampleTimingArray: nil, sampleSizeEntryCount: 1, sampleSizeArray: &size, sampleBufferOut: &sample,
        )
        guard status == noErr, let sample else { return nil }
        return sample
    }
}
