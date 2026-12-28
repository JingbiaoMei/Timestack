import SwiftUI
import UIKit
import TimestackKit
import ImageIO

struct Thumbnail: View {
    let url: URL
    #if DEBUG
    @Environment(Workshop.self) private var flow
    #endif
    @State private var image: UIImage?
    var body: some View {
        Color.secondary.opacity(0.12)
            .overlay {
                if let image { Image(uiImage: image).resizable().scaledToFill() }
            }
            .clipShape(RoundedRectangle(cornerRadius: 9))
            .task(id: url) {
                #if DEBUG
                // Lazy grids only start tasks for the thumbnails near the viewport.
                flow.loadingThumbnails += 1
                defer { flow.loadingThumbnails -= 1 }
                #endif
                let url = url
                let bitmap = await Task.detached(priority: .utility) { () -> CGImage? in
                    let options: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true,
                        kCGImageSourceCreateThumbnailWithTransform: true, kCGImageSourceThumbnailMaxPixelSize: 280]
                    guard let source = CGImageSourceCreateWithURL(url as CFURL, nil) else { return nil }
                    return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
                }.value
                if !Task.isCancelled, let bitmap { image = UIImage(cgImage: bitmap) }
            }
    }
}

struct Illustrated: View {
    let title, detail: String
    let mode: Mode
    var film = false
    @Environment(\.dynamicTypeSize) private var size

    var body: some View {
        let layout = size.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading))
                                             : AnyLayout(HStackLayout(alignment: .top, spacing: 14))
        layout {
            SceneDrawing(mode: mode, film: film)
                .frame(width: 92, height: 72)
                .clipShape(RoundedRectangle(cornerRadius: 12))
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 5) {
                Text(title).font(.headline)
                Text(detail).font(.subheadline).foregroundStyle(.secondary)
            }
            .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.vertical, 6)
        .accessibilityElement(children: .combine)
    }
}

// The same night, empty arch and sunlit valley as the other apps.
struct SceneDrawing: View {
    let mode: Mode
    let film: Bool
    var body: some View {
        Canvas { context, size in
            context.scaleBy(x: size.width / 100, y: size.height / 80)
            let day = mode == .median || mode == .hdr
            let sky: [Color] = day ? [.blue, .cyan, .orange.opacity(0.6)] :
                [.black, Color(red: 0.06, green: 0.1, blue: 0.27), mode == .darken ? .orange : .indigo]
            let box = CGRect(x: 0, y: 0, width: 100, height: 80)
            context.fill(Path(box), with: .linearGradient(Gradient(colors: sky), startPoint: .zero,
                                                         endPoint: CGPoint(x: 0, y: 77)))
            if mode == .median {
                for (x,y,w) in [(2,32,22), (24,12,16), (40,26,32), (72,37,25)] {
                    context.fill(Path(CGRect(x: x, y: y, width: w, height: 62-y)), with: .color(.indigo))
                }
                context.fill(Path(roundedRect: CGRect(x: 48, y: 39, width: 16, height: 32), cornerRadius: 8),
                             with: .color(.cyan))
                context.fill(Path(CGRect(x: 0, y: 60, width: 100, height: 20)), with: .color(.brown))
                for x in [15, 42, 77] {
                    context.fill(Path(ellipseIn: CGRect(x: x, y: 47, width: 6, height: 6)), with: .color(.white.opacity(0.36)))
                    context.fill(Path(roundedRect: CGRect(x: x-1, y: 54, width: 8, height: 19), cornerRadius: 4),
                                 with: .color(.white.opacity(0.36)))
                }
            } else {
                if day || mode == .darken {
                    context.fill(Path(ellipseIn: CGRect(x: 20, y: 14, width: 14, height: 14)), with: .color(day ? .yellow : .white))
                } else {
                    for i in 0..<62 {
                        let star: Color = [.white, .cyan, .orange, .white][i % 4]
                        let length = mode == .lighten ? 48 : mode == .comet ? 22 : 2
                        let pieces = mode == .comet ? 6 : 1
                        for j in 0..<pieces {
                            var arc = Path()
                            let angle = Double(137*i) + Double(j*length)/Double(pieces)
                            arc.addArc(center: CGPoint(x: 57, y: 23), radius: CGFloat(4 + i),
                                       startAngle: .degrees(angle), endAngle: .degrees(angle + Double(length)/Double(pieces)),
                                       clockwise: false)
                            context.stroke(arc, with: .color(star.opacity(Double(j+1)/Double(pieces))),
                                           lineWidth: i % 4 == 1 ? 1.1 : 0.55)
                        }
                    }
                }
                let ridge = Path { p in
                    p.move(to: CGPoint(x: 0, y: 55)); p.addLine(to: CGPoint(x: 23, y: 43))
                    p.addLine(to: CGPoint(x: 40, y: 57)); p.addLine(to: CGPoint(x: 72, y: day ? 20 : 49))
                    p.addLine(to: CGPoint(x: 100, y: 58)); p.addLine(to: CGPoint(x: 100, y: 80))
                    p.addLine(to: CGPoint(x: 0, y: 80)); p.closeSubpath()
                }
                context.fill(ridge, with: .color(day ? .indigo : .black))
                if day {
                    context.fill(Path(ellipseIn: CGRect(x: -9, y: 57, width: 130, height: 46)), with: .color(.green))
                }
            }
            if film {
                for y in [0,70] {
                    context.fill(Path(CGRect(x: 0, y: y, width: 100, height: 10)), with: .color(.black))
                    for x in stride(from: 4, to: 100, by: 12) {
                        context.fill(Path(CGRect(x: x, y: y+3, width: 7, height: 4)), with: .color(.white))
                    }
                }
            }
        }
    }
}
