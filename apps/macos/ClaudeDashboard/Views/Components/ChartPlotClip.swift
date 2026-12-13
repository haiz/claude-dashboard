import Charts
import SwiftUI

extension View {
    /// Keeps a Swift Charts plot inside its plot area. Charts draws marks whose x lies outside
    /// `chartXScale(domain:)` past the plot edges (over the axis and the views around it), so
    /// every chart with a fixed or zoomed domain applies this.
    ///
    ///     Chart { ... }
    ///         .chartXScale(domain: range.lowerBound...range.upperBound)
    ///         .clipsToPlotArea()
    func clipsToPlotArea() -> some View {
        chartPlotStyle { $0.clipped() }
    }
}
