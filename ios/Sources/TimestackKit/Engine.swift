import CTimestack
import Foundation

private extension Data {
    func borrowed<T>(_ body: (TSBytes) throws -> T) rethrows -> T {
        try withUnsafeBytes { raw in
            try body(TSBytes(data: raw.bindMemory(to: UInt8.self).baseAddress, len: raw.count))
        }
    }
}

private func take(_ string: UnsafeMutablePointer<CChar>) -> String {
    defer { ts_free(string) }
    return String(cString: string)
}

private func check(_ error: UnsafeMutablePointer<CChar>?) throws {
    if let error { throw Problem.engine(take(error)) }
}

public struct Pixels: Sendable {
    public let width, height: Int
    public let rgba, profile: Data

    public init(width: Int, height: Int, rgba: Data, profile: Data) {
        self.width = width
        self.height = height
        self.rgba = rgba
        self.profile = profile
    }
}

public struct Dimensions: Codable, Equatable, Sendable {
    public let width, height: Int
    public init(_ width: Int, _ height: Int) {
        self.width = width
        self.height = height
    }
    fileprivate init(_ size: TSSize) {
        self.init(size.width, size.height)
    }
}

// Owns immutable RGB and profile buffers. No stack pointer crosses queues.
final class Decoded: @unchecked Sendable {
    fileprivate let handle: OpaquePointer

    init(jpeg: Data) throws {
        var out: OpaquePointer?
        try jpeg.borrowed { try check(ts_jpeg(&out, $0)) }
        guard let out else { throw Problem.unreadable }
        handle = out
    }

    init(pixels: Pixels) throws {
        var out: OpaquePointer?
        let size = TSSize(width: pixels.width, height: pixels.height)
        try pixels.rgba.borrowed { rgba in
            try pixels.profile.borrowed { try check(ts_rgba(&out, size, rgba, $0)) }
        }
        guard let out else { throw Problem.unreadable }
        handle = out
    }

    deinit { ts_release(handle) }
}

// Confined to the job's worker. Swift never owns the engine's frame allocations.
final class Engine {
    private let handle: OpaquePointer
    let choices: Choices

    init(_ choices: Choices, at dir: URL, memory: Int, resume: Bool = false) throws {
        var out: OpaquePointer?
        try check(ts_open(&out, choices.mode.rawValue, Float(choices.length), choices.aligned,
                          dir.path, resume, memory))
        guard let out else { throw Problem.invalid }
        handle = out
        self.choices = choices
    }

    deinit { ts_close(handle) }

    var size: Dimensions { Dimensions(ts_info(handle).size) }
    var frames: Int { ts_info(handle).frames }
    var rows: Int { ts_info(handle).rows }
    var blurred: [Int] {
        (try? JSONDecoder().decode([Int].self, from: Data(take(ts_blurred(handle)).utf8))) ?? []
    }

    static func exposure(_ header: Data) -> Double { header.borrowed(ts_exposure) }
    static func orientation(_ header: Data) -> Int { Int(header.borrowed(ts_orientation)) }
    static func middle(_ values: [Double]) -> Int { ts_middle(values, values.count) }

    func add(_ photo: Decoded) throws {
        try check(ts_add(handle, photo.handle))
    }

    func checkpoint<T: Encodable>(_ note: T) throws {
        let data = try JSONEncoder().encode(note)
        try check(ts_checkpoint(handle, String(decoding: data, as: UTF8.self)))
    }

    func note<T: Decodable>() throws -> T {
        try JSONDecoder().decode(T.self, from: Data(take(ts_note(handle)).utf8))
    }

    func finishStep(memory: Int) throws {
        ts_memory(handle, memory)
        try check(ts_finish_step(handle))
    }

    func preview(at url: URL, header: Data) throws {
        try header.borrowed { try check(ts_preview(handle, url.path, $0)) }
    }

    func write(to dir: URL, filename: String, header: Data, tiff: Bool, description: String) throws {
        try header.borrowed { try check(ts_write(handle, dir.path, filename, tiff, $0, description)) }
    }

    func videoSize(_ side: Int) -> Dimensions { Dimensions(ts_video_size(handle, side)) }

    func startVideo(_ size: Dimensions) throws {
        try check(ts_start_video(handle, TSSize(width: size.width, height: size.height), choices.plainVideo))
    }

    func stopVideo() { ts_stop_video(handle) }

    func fill(y: UnsafeMutablePointer<UInt8>, stride: Int, bytes: Int,
              uv: UnsafeMutablePointer<UInt8>, uvStride: Int, uvBytes: Int) throws {
        try check(ts_nv12(handle, y, stride, bytes, uv, uvStride, uvBytes))
    }
}
