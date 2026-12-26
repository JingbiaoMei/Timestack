#if os(iOS)
import CoreGraphics
import Darwin
import Foundation
import ImageIO
import UniformTypeIdentifiers
import os

struct AppleDevice: Device {
    var fastCores: Int {
        // Performance level zero is the fastest. Some runtimes omit the key.
        var cores: Int32 = 0
        var size = MemoryLayout.size(ofValue: cores)
        guard sysctlbyname("hw.perflevel0.physicalcpu", &cores, &size, nil, 0) == 0 else { return 1 }
        return max(1, min(Int(cores), ProcessInfo.processInfo.activeProcessorCount))
    }

    var available: Int {
        #if targetEnvironment(simulator)
        // The simulator may give no per-process limit.
        let bytes = Int(os_proc_available_memory())
        return bytes == 0 ? 1 << 30 : bytes
        #else
        return Int(os_proc_available_memory())
        #endif
    }

    private func source(_ url: URL) throws -> CGImageSource {
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil) else { throw Problem.unreadable }
        return source
    }

    private func properties(_ source: CGImageSource) throws -> [CFString: Any] {
        let options = [kCGImageSourceShouldCache: false] as CFDictionary
        guard let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, options) as? [CFString: Any]
        else { throw Problem.unreadable }
        return properties
    }

    func dimensions(_ url: URL) throws -> Dimensions {
        try autoreleasepool {
            let p = try properties(source(url))
            guard let w = p[kCGImagePropertyPixelWidth] as? Int, let h = p[kCGImagePropertyPixelHeight] as? Int
            else { throw Problem.unreadable }
            return Dimensions(w, h)
        }
    }

    func heicHeader(_ url: URL) throws -> Data {
        try autoreleasepool {
            let input = try source(url)
            let properties = try properties(input)
            // Use ImageIO to serialize EXIF, including the container orientation.
            // Only metadata reaches the engine this way. HEIC pixels are never JPEG compressed.
            let keep = [kCGImagePropertyOrientation, kCGImagePropertyTIFFDictionary,
                        kCGImagePropertyExifDictionary, kCGImagePropertyGPSDictionary]
            let metadata = properties.filter { keep.contains($0.key) }
            let options: [CFString: Any] = [kCGImageSourceThumbnailMaxPixelSize: 32,
                                            kCGImageSourceCreateThumbnailFromImageAlways: true]
            let data = NSMutableData()
            guard let small = CGImageSourceCreateThumbnailAtIndex(input, 0, options as CFDictionary),
                  let dest = CGImageDestinationCreateWithData(data as CFMutableData, UTType.jpeg.identifier as CFString, 1, nil)
            else { throw Problem.unreadable }
            CGImageDestinationAddImage(dest, small, metadata as CFDictionary)
            guard CGImageDestinationFinalize(dest) else { throw Problem.unreadable }
            return data as Data
        }
    }

    func pixels(_ url: URL) throws -> Pixels {
        try autoreleasepool {
            let input = try source(url)
            let options = [kCGImageSourceShouldCache: false] as CFDictionary
            guard let image = CGImageSourceCreateImageAtIndex(input, 0, options),
                  let srgb = CGColorSpace(name: CGColorSpace.sRGB) else { throw Problem.unreadable }
            let rgb = image.colorSpace.flatMap { $0.model == .rgb && $0.copyICCData() != nil ? $0 : nil } ?? srgb
            let w = image.width, h = image.height
            var data = Data(count: 4 * w * h)
            try data.withUnsafeMutableBytes { raw in
                let info = CGBitmapInfo.byteOrder32Big.rawValue | CGImageAlphaInfo.noneSkipLast.rawValue
                guard let context = CGContext(data: raw.baseAddress, width: w, height: h,
                                              bitsPerComponent: 8, bytesPerRow: 4*w, space: rgb, bitmapInfo: info)
                else { throw Problem.unreadable }
                context.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
            }
            return Pixels(width: w, height: h, rgba: data, profile: (rgb.copyICCData() as Data?) ?? Data())
        }
    }

    func writer(_ url: URL, size: Dimensions, fps: Int, orientation: Int) throws -> any Movie {
        try VideoWriter(url, size: size, fps: fps, orientation: orientation)
    }
}

public extension Library {
    static var local: Library {
        let base = URL.applicationSupportDirectory.appendingPathComponent("Timestack")
        return Library(root: base)
    }

    func setUp() throws {
        var url = root
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try url.setResourceValues(values)
        try? FileManager.default.removeItem(at: incoming)
        if unfinished == nil { try discard() }
    }

    func run(_ plan: Plan, control: Control, report: @escaping @Sendable (Update) -> Void) async throws -> Entry {
        try await withCheckedThrowingContinuation { continuation in
            // AVAssetWriter waits for space on this queue, off the cooperative thread pool.
            DispatchQueue.global(qos: .userInitiated).async {
                let job = Job(library: self, plan: plan, device: AppleDevice(), control: control,
                              automatic: { PhotoSaver.automatic }, update: report)
                continuation.resume(with: Result { try job.run() })
            }
        }
    }
}
#endif
