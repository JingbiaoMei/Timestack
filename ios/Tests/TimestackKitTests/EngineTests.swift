import Foundation
import XCTest
@testable import TimestackKit

private struct TestDevice: Device {
    var fastCores = 3
    var available = 2 << 30
    var movie: TestMovie?
    var space: Int64 = 10_000_000_000
    func diskSpace(at url: URL) throws -> Int64 { space }
    func dimensions(_ url: URL) throws -> Dimensions { Dimensions(531, 517) }
    func heicHeader(_ url: URL) throws -> Data { throw Problem.unreadable }
    func pixels(_ url: URL) throws -> Pixels { throw Problem.unreadable }
    func writer(_ url: URL, size: Dimensions, fps: Int, orientation: Int) throws -> any Movie {
        guard let movie else { throw Problem.invalid }
        try Data().write(to: url)
        return movie
    }
}

// Only the serial job calls the movie, never a decoding worker.
private final class TestMovie: Movie, @unchecked Sendable {
    var frames = 0
    var cancelled = false
    func append(_ engine: Engine) throws { frames += 1 }
    func finish() throws {}
    func cancel() { cancelled = true }
}

final class EngineTests: XCTestCase {
    private var root: URL!
    private var library: Library!
    private var reference: URL!

    override func setUpWithError() throws {
        root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        library = Library(root: root)
        reference = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["IOS_REFERENCE"],
                                                      "Run scripts/build_ios.sh --test to prepare core results"))
    }

    override func tearDownWithError() throws {
        try FileManager.default.removeItem(at: root)
    }

    func testEveryPixelAndVideoFrame() throws {
        let images = try (0..<4).map { try Data(contentsOf: reference.appendingPathComponent("\($0).jpg")) }
        for mode in Make.stack.modes + [.latest] {
            var choices = Choices(mode == .latest ? .timeLapse : .stack, mode: mode)
            choices.plain = false
            if mode == .median { choices.make = .both }
            let stack = try Engine(choices, at: root, memory: 300_000)
            let prefix = mode.rawValue
            func expected(_ ext: String) throws -> Data {
                try Data(contentsOf: reference.appendingPathComponent("\(prefix).\(ext)"))
            }
            var frames = Data()
            for image in images {
                try stack.add(Decoded(jpeg: image))
                if mode == .hdr { continue }
                let size = stack.videoSize(1080)
                if stack.frames == 1 { try stack.startVideo(size) }
                let n = size.width * size.height
                var frame = Data(count: n + n/2)
                try frame.withUnsafeMutableBytes { raw in
                    let p = raw.bindMemory(to: UInt8.self).baseAddress!
                    try stack.fill(y: p, stride: size.width, bytes: n, uv: p+n, uvStride: size.width, uvBytes: n/2)
                }
                frames.append(frame)
            }
            XCTAssertEqual(frames, try expected("nv12"), prefix)
            while stack.rows < stack.size.height { try stack.finishStep(memory: 300_000) }
            for ext in ["jpg", "tif"] {
                try stack.write(to: root, filename: "result", header: images[0], tiff: ext == "tif", description: prefix)
                XCTAssertEqual(try Data(contentsOf: root.appendingPathComponent("result")), try expected(ext), prefix)
                if ext == "jpg" {
                    let source = TileSource(size: stack.size, folder: root)
                    let rgb = try expected("rgb")
                    let width = stack.size.width
                    for y in [0, 512] {
                        for x in [0, 512] {
                            let tile = try source.read(x: x, y: y)
                            var pixels = Data()
                            for row in y..<min(y+512, stack.size.height) {
                                let start = (row * width + x) * 3
                                pixels.append(rgb[start..<(start + 3 * min(512, width-x))])
                            }
                            XCTAssertEqual(tile, pixels, prefix)
                        }
                    }
                }
            }
        }
    }

    func testPixelInputKeepsColourAndOrientation() throws {
        // A little-endian EXIF directory with just orientation 6, like a portrait
        // HEIC's metadata carrier. The actual ImageIO decode needs an Apple SDK.
        let header = Data([255, 216, 255, 225, 0, 34, 69, 120, 105, 102, 0, 0,
                           73, 73, 42, 0, 8, 0, 0, 0, 1, 0, 18, 1, 3, 0, 1, 0, 0, 0,
                           6, 0, 0, 0, 0, 0, 0, 0, 255, 217])
        XCTAssertEqual(Engine.orientation(header), 6)
        let profile = try Data(contentsOf: reference.appendingPathComponent("colour.icc"))
        let stack = try Engine(Choices(.stack), at: root, memory: 1024)
        let red = Data(Array(repeating: [UInt8(255), 0, 0, 255], count: 32*24).joined())
        let pixels = Pixels(width: 32, height: 24, rgba: red, profile: profile)
        try stack.add(Decoded(pixels: pixels))
        try stack.add(Decoded(pixels: pixels))
        try stack.write(to: root, filename: "portrait.jpg", header: header, tiff: false, description: "Trails")
        let bytes = try Data(contentsOf: root.appendingPathComponent("portrait.jpg"))
        XCTAssertEqual(Engine.orientation(bytes), 6)
        XCTAssertNotNil(bytes.range(of: profile))
        XCTAssertEqual(try Data(contentsOf: root.appendingPathComponent("colour.icc")), profile)
        try stack.write(to: root, filename: "portrait.tif", header: header, tiff: true, description: "")
        let tile = try TileSource(size: stack.size, folder: root).read(x: 0, y: 0)
        XCTAssertEqual(tile, Data(Array(repeating: [UInt8(255), 0, 0], count: 32*24).joined()))
    }

    func testChoices() throws {
        XCTAssertEqual(Make.both.modes, [.lighten, .comet, .mean, .median, .darken])
        var pair = Choices(.both)
        XCTAssertEqual(pair.hold, 0)
        pair.plain = false
        XCTAssertEqual(pair.hold, 2)
        pair.mode = .median
        XCTAssertTrue(pair.plainVideo)
        XCTAssertTrue(pair.aligned)
        XCTAssertEqual(pair.filename(first: "1.a.JPG", frames: 4, movie: false), "1.a_clean_4.jpg")
        XCTAssertEqual(pair.filename(first: "1.a.JPG", frames: 4, movie: true), "1.a_timelapse_4.mp4")
        XCTAssertThrowsError(try pair.validate(count: 1))
        try pair.validate(count: 256)
        XCTAssertThrowsError(try pair.validate(count: 257))
        pair.mode = .hdr
        XCTAssertThrowsError(try pair.validate(count: 5))
        XCTAssertFalse(Choices(.timeLapse, mode: .mean).aligned)
        XCTAssertEqual(Engine.middle([-1, 1, 3, 0]), 1)
        XCTAssertEqual(Engine.middle([-1, 0, .nan]), 0)
    }

    private func prepare(_ choices: Choices) throws -> Plan {
        var selection = try Selection(folder: library.incoming)
        for i in [3, 2, 1, 0] {
            try selection.copy(reference.appendingPathComponent("\(i).jpg"))
        }
        let broken = root.appendingPathComponent("bad.jpg")
        try Data([0, 1]).write(to: broken)
        try selection.copy(broken)
        selection.sort()
        XCTAssertEqual(selection.photos.first?.name, "0.jpg")
        return try library.prepare(selection, choices: choices)
    }

    func testResumeDuringComparisonAndDelete() throws {
        let choices = Choices(.stack, mode: .median)
        let plan = try prepare(choices)
        let stop = Control()
        let job = Job(library: library, plan: plan, device: TestDevice(), control: stop) {
            if ($0.comparing ?? 0) > 0.1 { stop.pause() }
        }
        XCTAssertThrowsError(try job.run()) { XCTAssertEqual($0 as? Problem, .paused) }
        XCTAssertTrue(library.history().isEmpty)
        let remaining = try XCTUnwrap(library.unfinished)
        var firstStep: Double?
        let result = try Job(library: library, plan: remaining, device: TestDevice(), control: Control()) {
            if firstStep == nil { firstStep = $0.comparing }
        }.run()
        XCTAssertGreaterThan(try XCTUnwrap(firstStep), 0.1)
        XCTAssertEqual(result.frames, 4)
        XCTAssertEqual(result.skipped.map(\.name), ["bad.jpg"])
        XCTAssertNil(library.unfinished)
        XCTAssertEqual(library.history().map(\.id), [result.id])
        XCTAssertEqual(library.preferences.choices(.stack), choices)
        try library.remove(result)
        XCTAssertTrue(library.history().isEmpty)
    }

    func testMovieRestartHoldAndFailure() throws {
        var choices = Choices(.both)
        choices.plain = false
        let plan = try prepare(choices)
        let pause = Control()
        let movie = TestMovie()
        let job = Job(library: library, plan: plan, device: TestDevice(movie: movie), control: pause) {
            if $0.done == 2 { pause.pause() }
        }
        XCTAssertThrowsError(try job.run())
        XCTAssertTrue(movie.cancelled)
        XCTAssertEqual(movie.frames, 2)
        let second = TestMovie()
        let done = try Job(library: library, plan: plan, device: TestDevice(movie: second),
                           control: Control(), automatic: { true }) { _ in }.run()
        XCTAssertEqual(library.photoState(done), .pending)
        XCTAssertEqual(second.frames, 64)
        XCTAssertEqual(done.movie, "0_trails_4.mp4")
        let next = try prepare(choices)
        let picture = try Job(library: library, plan: next, device: TestDevice(), control: Control()) { _ in }.run()
        XCTAssertNil(picture.movie)
        XCTAssertNotNil(picture.videoError)
        XCTAssertEqual(picture.picture, "0_trails_4.jpg")
        XCTAssertEqual(library.history().map(\.id), [next.id, plan.id])
    }

    func testDiskRefusalKeepsInputs() throws {
        let plan = try prepare(Choices(.stack, mode: .median))
        let job = Job(library: library, plan: plan, device: TestDevice(space: 123), control: Control()) { _ in }
        XCTAssertThrowsError(try job.run()) {
            XCTAssertEqual($0 as? Problem, .noRoom(531 * 517 * 3 * 4 + (256 << 20), 123))
        }
        XCTAssertNotNil(library.unfinished)
        XCTAssertFalse(FileManager.default.fileExists(atPath: library.output.path))
    }

    func testCornerOfSixtyMegapixelFile() throws {
        let size = Dimensions(10_000, 6_000)
        let source = TileSource(size: size, folder: root)
        let url = root.appendingPathComponent("tiles.rgb")
        try Data().write(to: url)
        let file = try FileHandle(forWritingTo: url)
        let bytes = size.width * size.height * 3
        try file.seek(toOffset: UInt64(bytes - 3))
        try file.write(contentsOf: Data([31, 12, 67]))
        try file.close()
        let bottom = try source.read(x: 9728, y: 5632)
        XCTAssertEqual(bottom.count, 272 * 368 * 3)
        XCTAssertEqual(bottom.suffix(3), Data([31, 12, 67]))
        XCTAssertEqual(try source.read(x: 512, y: 512).count, 512 * 512 * 3)
        XCTAssertThrowsError(try source.read(x: 1, y: 512))
        XCTAssertThrowsError(try source.read(x: 10240, y: 0))
    }

    func testPhotoCheckpointAndDamagedCheckpoint() throws {
        var resumed: Data?
        for damage in [false, true] {
            let plan = try prepare(Choices(.stack, mode: .comet))
            let control = Control()
            let job = Job(library: library, plan: plan, device: TestDevice(), control: control) {
                if $0.done == 2 { control.pause() }
            }
            XCTAssertThrowsError(try job.run()) { XCTAssertEqual($0 as? Problem, .paused) }
            XCTAssertEqual(library.completedPhotos, 2)
            if damage { try Data([1]).write(to: library.engine.appendingPathComponent("stack.checkpoint")) }
            var first: Int?
            let result = try Job(library: library, plan: plan, device: TestDevice(), control: Control()) {
                if first == nil { first = $0.done }
            }.run()
            XCTAssertEqual(first, damage ? 0 : 2)
            XCTAssertEqual(result.frames, 4)
            let tiles = try Data(contentsOf: library.folder(result.id).appendingPathComponent("tiles.rgb"))
            if damage { XCTAssertEqual(tiles, try XCTUnwrap(resumed)) }
            else { resumed = tiles }
        }
    }

    func testMemoryRefusalAndCancellation() throws {
        let plan = try prepare(Choices(.stack))
        let control = Control()
        let job = Job(library: library, plan: plan, device: TestDevice(available: 0), control: control) { _ in }
        XCTAssertThrowsError(try job.run()) { XCTAssertEqual($0 as? Problem, .memory) }
        XCTAssertNotNil(library.unfinished)
        control.cancel()
        XCTAssertThrowsError(try job.run()) { XCTAssertEqual($0 as? Problem, .stopped) }
        XCTAssertNil(library.unfinished)
    }
}
