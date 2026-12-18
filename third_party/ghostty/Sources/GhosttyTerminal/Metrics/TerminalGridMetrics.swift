import GhosttyKit

public struct TerminalGridMetrics: Sendable, Equatable {
    public var columns: UInt16
    public var rows: UInt16
    public var widthPixels: UInt32
    public var heightPixels: UInt32
    public var cellWidthPixels: UInt32
    public var cellHeightPixels: UInt32

    public init(
        columns: UInt16,
        rows: UInt16,
        widthPixels: UInt32 = 0,
        heightPixels: UInt32 = 0,
        cellWidthPixels: UInt32 = 0,
        cellHeightPixels: UInt32 = 0
    ) {
        self.columns = columns
        self.rows = rows
        self.widthPixels = widthPixels
        self.heightPixels = heightPixels
        self.cellWidthPixels = cellWidthPixels
        self.cellHeightPixels = cellHeightPixels
    }

    init(_ rawValue: ghostty_surface_size_s) {
        self.init(
            columns: rawValue.columns,
            rows: rawValue.rows,
            widthPixels: rawValue.width_px,
            heightPixels: rawValue.height_px,
            cellWidthPixels: rawValue.cell_width_px,
            cellHeightPixels: rawValue.cell_height_px
        )
    }
}
