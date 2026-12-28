import SwiftUI
import UIKit
import TimestackKit

struct Zoom: UIViewRepresentable {
    let image: UIImage
    var source: TileSource?
    var orientation = 1
    var tap: () -> Void = {}

    func makeUIView(context: Context) -> PictureScroll {
        PictureScroll(image: image, source: source, orientation: orientation, tap: tap)
    }

    func updateUIView(_ view: PictureScroll, context: Context) {
        view.preview.image = image
        view.tap = tap
    }
}

// The preview is already upright. Place tiles in file coordinates on a layer
// under the same orientation transform that a player applies to the video.
final class PictureScroll: UIScrollView, UIScrollViewDelegate {
    let preview = UIImageView()
    private let picture = UIView()
    private let surface = UIView()
    private let source: TileSource?
    private let profile: Data?
    private var visible = [Int: UIImageView]()
    private var lastSize = CGSize.zero
    var tap: () -> Void

    init(image: UIImage, source: TileSource?, orientation: Int, tap: @escaping () -> Void) {
        self.source = source
        profile = source.flatMap { try? Data(contentsOf: $0.folder.appendingPathComponent("colour.icc")) }
        self.tap = tap
        super.init(frame: .zero)
        backgroundColor = .black
        contentInsetAdjustmentBehavior = .never
        showsHorizontalScrollIndicator = false
        showsVerticalScrollIndicator = false
        var size = image.size
        if let source {
            let raw = CGSize(width: source.size.width, height: source.size.height)
            size = orientation >= 5 ? CGSize(width: raw.height, height: raw.width) : raw
            surface.bounds = CGRect(origin: .zero, size: raw)
            surface.layer.anchorPoint = .zero
            surface.layer.position = .zero
            surface.transform = orientationTransform(orientation, source.size)
        }
        picture.frame = CGRect(origin: .zero, size: size)
        contentSize = size
        preview.frame = picture.bounds
        preview.image = image
        picture.addSubview(preview)
        picture.addSubview(surface)
        addSubview(picture)
        delegate = self

        let single = UITapGestureRecognizer(target: self, action: #selector(toggle))
        let double = UITapGestureRecognizer(target: self, action: #selector(enlarge(_:)))
        double.numberOfTapsRequired = 2
        single.require(toFail: double)
        addGestureRecognizer(single)
        addGestureRecognizer(double)
        isAccessibilityElement = true
        accessibilityLabel = word("zoom")
        accessibilityTraits = [.image, .adjustable]
    }

    required init?(coder: NSCoder) { nil }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard bounds.width > 0, bounds.height > 0, bounds.size != lastSize else { return }
        lastSize = bounds.size
        let scale = min(bounds.width / picture.bounds.width, bounds.height / picture.bounds.height)
        maximumZoomScale = max(4, scale * 4)
        minimumZoomScale = scale
        zoomScale = scale
        scrollViewDidZoom(self)
    }

    @objc private func toggle() { tap() }

    @objc private func enlarge(_ recognizer: UITapGestureRecognizer) {
        if zoomScale > minimumZoomScale * 1.01 {
            setZoomScale(minimumZoomScale, animated: true)
        } else {
            let at = recognizer.location(in: picture)
            let scale = min(max(1, minimumZoomScale * 2), maximumZoomScale)
            let w = bounds.width / scale, h = bounds.height / scale
            zoom(to: CGRect(x: at.x - w/2, y: at.y - h/2, width: w, height: h), animated: true)
        }
    }

    override func accessibilityIncrement() { setZoomScale(min(maximumZoomScale, zoomScale * 2), animated: true) }
    override func accessibilityDecrement() { setZoomScale(max(minimumZoomScale, zoomScale / 2), animated: true) }
    func viewForZooming(in scrollView: UIScrollView) -> UIView? { picture }

    func scrollViewDidZoom(_ scrollView: UIScrollView) {
        let v = max(0, (bounds.height - contentSize.height)/2)
        let h = max(0, (bounds.width - contentSize.width)/2)
        contentInset = UIEdgeInsets(top: v, left: h, bottom: v, right: h)
        accessibilityValue = word("percent", Int(zoomScale * 100))
        refresh()
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) { refresh() }

    private func refresh() {
        guard let source else { return }
        let side = TileSource.side
        let rect = surface.convert(bounds, from: self).intersection(surface.bounds)
        var needed = [Int: CGRect]()
        if !rect.isEmpty && zoomScale > minimumZoomScale * 1.01 {
            let startX = Int(rect.minX) / side * side
            let startY = Int(rect.minY) / side * side
            for y in stride(from: startY, to: Int(ceil(rect.maxY)), by: side) {
                for x in stride(from: startX, to: Int(ceil(rect.maxX)), by: side) {
                    needed[y * source.size.width + x] = CGRect(x: x, y: y, width: min(side, source.size.width-x),
                                                               height: min(side, source.size.height-y))
                }
            }
        }
        // At low magnification the preview covers the screen. Bound both visible
        // tiles and outstanding reads during fast pans.
        if needed.count > 36 { needed.removeAll() }
        for (key, view) in visible where needed[key] == nil {
            view.removeFromSuperview()
            visible[key] = nil
        }
        for (key, tile) in needed where visible[key] == nil {
            let view = UIImageView(frame: tile)
            surface.addSubview(view)
            visible[key] = view
            let colour = profile
            Task { [weak view] in
                guard view != nil else { return }
                let image = await Task.detached(priority: .userInitiated) { () -> CGImage? in
                    guard let bytes = try? source.read(x: Int(tile.minX), y: Int(tile.minY)),
                          let provider = CGDataProvider(data: bytes as CFData),
                          let rgb = colour.flatMap({ CGColorSpace(iccData: $0 as CFData) }) ?? CGColorSpace(name: CGColorSpace.sRGB)
                    else { return nil }
                    return CGImage(width: Int(tile.width), height: Int(tile.height), bitsPerComponent: 8,
                                   bitsPerPixel: 24, bytesPerRow: Int(tile.width)*3, space: rgb,
                                   bitmapInfo: [], provider: provider, decode: nil, shouldInterpolate: false,
                                   intent: .defaultIntent)
                }.value
                if let image { view?.image = UIImage(cgImage: image) }
            }
        }
    }
}
