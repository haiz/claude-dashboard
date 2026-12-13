import Charts
import SwiftUI
import XCTest
@testable import ClaudeDashboard

/// A line whose points run past the x domain must not paint outside the chart.
@MainActor
final class ChartPlotClipTests: XCTestCase {
    private struct Point: Identifiable {
        let id: Int
        let x: Double
        let y: Double
    }

    /// Points from x = -100 to 100 on a 0...100 domain: half the line lies left of the plot.
    private func chart(clipped: Bool) -> some View {
        let points = (0...20).map { Point(id: $0, x: Double($0) * 10 - 100, y: 50) }
        let base = Chart(points) {
            LineMark(x: .value("x", $0.x), y: .value("y", $0.y))
                .foregroundStyle(Color(red: 1, green: 0, blue: 0))
                .lineStyle(StrokeStyle(lineWidth: 6))
        }
        .chartXScale(domain: 0...100)
        .chartYScale(domain: 0...100)
        .chartXAxis(.hidden)
        .chartYAxis(.hidden)
        .frame(width: 200, height: 100)
        return Group {
            if clipped { AnyView(base.clipsToPlotArea()) } else { AnyView(base) }
        }
        .padding(60)
        .background(Color.white)
    }

    /// Red pixels in the left padding band (x 5...50), where nothing of the chart belongs.
    private func redPixelsLeftOfChart(_ view: some View) throws -> Int {
        let renderer = ImageRenderer(content: view)
        renderer.scale = 1
        let image = try XCTUnwrap(renderer.cgImage)
        let w = image.width, h = image.height
        var data = [UInt8](repeating: 0, count: w * h * 4)
        let ctx = try XCTUnwrap(CGContext(data: &data, width: w, height: h, bitsPerComponent: 8,
                                          bytesPerRow: w * 4, space: CGColorSpaceCreateDeviceRGB(),
                                          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        var count = 0
        for y in 0..<h {
            for x in 5..<50 {
                let i = (y * w + x) * 4
                if data[i] > 200 && data[i + 1] < 80 && data[i + 2] < 80 { count += 1 }
            }
        }
        return count
    }

    func testUnclippedChartSpillsPastItsPlot() throws {
        XCTAssertGreaterThan(try redPixelsLeftOfChart(chart(clipped: false)), 0,
                             "Swift Charts draws out-of-domain marks outside the plot")
    }

    func testClippedChartStaysInsideItsPlot() throws {
        XCTAssertEqual(try redPixelsLeftOfChart(chart(clipped: true)), 0)
    }
}
