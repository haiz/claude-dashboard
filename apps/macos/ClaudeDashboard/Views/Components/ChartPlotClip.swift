import Charts
import SwiftUI

extension View {
    /// How far above and below the plot marks may still draw (annotations, edge strokes).
    private static var verticalOverflow: CGFloat { 200 }

    /// Keeps a Swift Charts plot inside its plot area horizontally. Charts draws marks whose x
    /// lies outside `chartXScale(domain:)` past the plot edges (over the axis and the views
    /// around it), so every chart with a fixed or zoomed domain applies this. Only x is
    /// trimmed: `.top` annotations (the ↺ and ⚠ markers) and the stroke of a line on the
    /// plot's top or bottom edge reach past the plot vertically and must stay.
    ///
    ///     Chart { ... }
    ///         .chartXScale(domain: range.lowerBound...range.upperBound)
    ///         .clipsToPlotArea()
    func clipsToPlotArea() -> some View {
        chartPlotStyle { plot in
            plot.mask(Rectangle().padding(.vertical, -Self.verticalOverflow))
        }
    }
}
