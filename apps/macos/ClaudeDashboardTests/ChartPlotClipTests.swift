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

    /// Pixels in the whole image whose RGB satisfies `match`.
    private func pixels(_ view: some View, match: (UInt8, UInt8, UInt8) -> Bool) throws -> Int {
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
            for x in 0..<w {
                let i = (y * w + x) * 4
                if match(data[i], data[i + 1], data[i + 2]) { count += 1 }
            }
        }
        return count
    }

    /// The History chart's ↺ and ⚠ markers are `.annotation(position: .top)`, above the plot.
    func testAnnotationAboveThePlotSurvivesTheClip() throws {
        let view = Chart {
            RuleMark(x: .value("x", 50.0))
                .foregroundStyle(.clear)
                .annotation(position: .top) {
                    Rectangle().fill(Color(red: 1, green: 0, blue: 0)).frame(width: 12, height: 12)
                }
        }
        .chartXScale(domain: 0...100)
        .chartYScale(domain: 0...100)
        .chartXAxis(.hidden)
        .chartYAxis(.hidden)
        .frame(width: 200, height: 100)
        .clipsToPlotArea()
        .padding(60)
        .background(Color.white)
        let red = try pixels(view) { $0 > 200 && $1 < 80 && $2 < 80 }
        XCTAssertGreaterThan(red, 100, "the marker above the plot is drawn")
    }

    /// A 0% line sits on the plot's bottom edge; its stroke keeps both halves.
    func testLineOnThePlotEdgeKeepsItsFullStroke() throws {
        func view(clipped: Bool) -> some View {
            let base = Chart {
                LineMark(x: .value("x", 0.0), y: .value("y", 0.0))
                LineMark(x: .value("x", 100.0), y: .value("y", 0.0))
            }
            .foregroundStyle(Color(red: 0, green: 0, blue: 1))
            .chartXScale(domain: 0...100)
            .chartYScale(domain: 0...100)
            .chartXAxis(.hidden)
            .chartYAxis(.hidden)
            .frame(width: 200, height: 100)
            return Group { if clipped { AnyView(base.clipsToPlotArea()) } else { AnyView(base) } }
                .padding(60)
                .background(Color.white)
        }
        let isBlue: (UInt8, UInt8, UInt8) -> Bool = { $0 < 80 && $1 < 80 && $2 > 200 }
        let full = try pixels(view(clipped: false), match: isBlue)
        let clipped = try pixels(view(clipped: true), match: isBlue)
        XCTAssertGreaterThan(full, 0)
        XCTAssertGreaterThanOrEqual(Double(clipped), Double(full) * 0.9, "the clip only trims x")
    }

    func testUnclippedChartSpillsPastItsPlot() throws {
        XCTAssertGreaterThan(try redPixelsLeftOfChart(chart(clipped: false)), 0,
                             "Swift Charts draws out-of-domain marks outside the plot")
    }

    func testClippedChartStaysInsideItsPlot() throws {
        XCTAssertEqual(try redPixelsLeftOfChart(chart(clipped: true)), 0)
    }
}
