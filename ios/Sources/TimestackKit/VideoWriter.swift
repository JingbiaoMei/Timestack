#if os(iOS)
import AVFoundation
import CoreVideo
import Foundation

// The engine supplies limited-range BT.709. Write into the encoder's two planes
// directly, respecting Core Video's alignment, with one timestamp per photo.
final class VideoWriter: Movie {
    private let writer: AVAssetWriter
    private let input: AVAssetWriterInput
    private let adaptor: AVAssetWriterInputPixelBufferAdaptor
    private let fps: Int
    private let failure: Problem
    private var frame: Int64 = 0

    init(_ url: URL, size: Dimensions, fps: Int, orientation: Int) throws {
        self.fps = fps
        let w = size.width, h = size.height
        failure = .video(w, h, fps)
        let colours = [
            AVVideoColorPrimariesKey: AVVideoColorPrimaries_ITU_R_709_2,
            AVVideoTransferFunctionKey: AVVideoTransferFunction_ITU_R_709_2,
            AVVideoYCbCrMatrixKey: AVVideoYCbCrMatrix_ITU_R_709_2
        ]
        let compression: [String: Any] = [
            AVVideoAverageBitRateKey: w * h * fps / 5,
            AVVideoExpectedSourceFrameRateKey: fps,
            AVVideoMaxKeyFrameIntervalKey: fps,
            AVVideoProfileLevelKey: AVVideoProfileLevelH264HighAutoLevel
        ]
        let settings: [String: Any] = [
            AVVideoCodecKey: AVVideoCodecType.h264, AVVideoWidthKey: w, AVVideoHeightKey: h,
            AVVideoColorPropertiesKey: colours, AVVideoCompressionPropertiesKey: compression
        ]
        writer = try AVAssetWriter(outputURL: url, fileType: .mp4)
        guard writer.canApply(outputSettings: settings, forMediaType: .video) else { throw failure }
        input = AVAssetWriterInput(mediaType: .video, outputSettings: settings)
        input.transform = orientationTransform(orientation, size)
        let attributes: [String: Any] = [
            kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
            kCVPixelBufferWidthKey as String: w, kCVPixelBufferHeightKey as String: h,
            kCVPixelBufferIOSurfacePropertiesKey as String: [String: Any]()
        ]
        adaptor = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: input, sourcePixelBufferAttributes: attributes)
        guard writer.canAdd(input) else { throw failure }
        writer.add(input)
        guard writer.startWriting() else { throw failure }
        writer.startSession(atSourceTime: .zero)
    }

    private var time: CMTime { CMTime(value: frame, timescale: Int32(fps)) }

    func append(_ engine: Engine) throws {
        try autoreleasepool {
            let deadline = Date().addingTimeInterval(10)
            while !input.isReadyForMoreMediaData {
                guard writer.status == .writing, Date() < deadline else { throw failure }
                Thread.sleep(forTimeInterval: 0.003)
            }
            var buffer: CVPixelBuffer?
            guard let pool = adaptor.pixelBufferPool,
                  CVPixelBufferPoolCreatePixelBuffer(nil, pool, &buffer) == kCVReturnSuccess, let buffer
            else { throw failure }
            try fill(buffer, engine)
            guard adaptor.append(buffer, withPresentationTime: time) else { throw failure }
            frame += 1
        }
    }

    private func fill(_ buffer: CVPixelBuffer, _ engine: Engine) throws {
        guard CVPixelBufferLockBaseAddress(buffer, []) == kCVReturnSuccess else { throw failure }
        defer { CVPixelBufferUnlockBaseAddress(buffer, []) }
        guard CVPixelBufferGetPlaneCount(buffer) == 2,
              let y = CVPixelBufferGetBaseAddressOfPlane(buffer, 0),
              let uv = CVPixelBufferGetBaseAddressOfPlane(buffer, 1) else { throw failure }
        let ys = CVPixelBufferGetBytesPerRowOfPlane(buffer, 0)
        let uvs = CVPixelBufferGetBytesPerRowOfPlane(buffer, 1)
        try engine.fill(y: y.assumingMemoryBound(to: UInt8.self), stride: ys,
                        bytes: ys * CVPixelBufferGetHeightOfPlane(buffer, 0),
                        uv: uv.assumingMemoryBound(to: UInt8.self), uvStride: uvs,
                        uvBytes: uvs * CVPixelBufferGetHeightOfPlane(buffer, 1))
    }

    func finish() throws {
        writer.endSession(atSourceTime: time)
        input.markAsFinished()
        let done = DispatchSemaphore(value: 0)
        writer.finishWriting { done.signal() }
        guard done.wait(timeout: .now() + 30) == .success, writer.status == .completed else { throw failure }
    }

    func cancel() {
        if writer.status == .writing { writer.cancelWriting() }
    }
}

public func orientationTransform(_ orientation: Int, _ size: Dimensions) -> CGAffineTransform {
    let w = CGFloat(size.width), h = CGFloat(size.height)
    return switch orientation {
    case 2: CGAffineTransform(a: -1, b: 0, c: 0, d: 1, tx: w, ty: 0)
    case 3: CGAffineTransform(a: -1, b: 0, c: 0, d: -1, tx: w, ty: h)
    case 4: CGAffineTransform(a: 1, b: 0, c: 0, d: -1, tx: 0, ty: h)
    case 5: CGAffineTransform(a: 0, b: 1, c: 1, d: 0, tx: 0, ty: 0)
    case 6: CGAffineTransform(a: 0, b: 1, c: -1, d: 0, tx: h, ty: 0)
    case 7: CGAffineTransform(a: 0, b: -1, c: -1, d: 0, tx: h, ty: w)
    case 8: CGAffineTransform(a: 0, b: -1, c: 1, d: 0, tx: 0, ty: w)
    default: .identity
    }
}
#endif
