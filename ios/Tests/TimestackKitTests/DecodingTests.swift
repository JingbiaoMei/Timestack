import Foundation
import XCTest
@testable import TimestackKit

// The one-byte inputs identify simulated HEIC photos. Delays affect when they
// finish, not what the stack should see.
private final class Camera: Device, @unchecked Sendable {
    let fastCores: Int
    private var budget: Int
    var available: Int {
        get { lock.withLock { budget } }
        set { lock.withLock { budget = newValue } }
    }
    let size: Dimensions
    private let lock = NSCondition()
    private let waitForThree: Bool
    private var active = 0
    private var peak = 0
    private var order = [Int]()
    var counts: (active: Int, peak: Int, order: [Int]) { lock.withLock { (active, peak, order) } }

    init(_ cores: Int, available: Int = 1 << 30, size: Dimensions = Dimensions(64, 48),
         waitForThree: Bool = false) {
        fastCores = cores
        self.budget = available
        self.waitForThree = waitForThree
        self.size = size
    }

    func dimensions(_ url: URL) throws -> Dimensions { size }
    func heicHeader(_ url: URL) throws -> Data { Data() }
    func pixels(_ url: URL) throws -> Pixels {
        let i = Int(try Data(contentsOf: url)[0])
        lock.withLock {
            active += 1
            peak = max(peak, active)
            if waitForThree {
                // Don't depend on all three workers being scheduled within 10 ms.
                lock.broadcast()
                let deadline = Date().addingTimeInterval(5)
                while peak < 3 && lock.wait(until: deadline) {}
            }
        }
        defer {
            lock.withLock {
                active -= 1
                order.append(i)
            }
        }
        Thread.sleep(forTimeInterval: i == 0 ? 0.1 : 0.01)
        if i == 1 { throw Problem.unreadable }
        let rgba = Data(repeating: UInt8(255 - i * 30), count: size.width * size.height * 4)
        return Pixels(width: size.width, height: size.height, rgba: rgba, profile: Data())
    }

    func writer(_ url: URL, size: Dimensions, fps: Int, orientation: Int) throws -> any Movie {
        throw Problem.invalid
    }
}

final class DecodingTests: XCTestCase {
    private let library = Library(root: FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString))

    override func tearDownWithError() throws {
        try FileManager.default.removeItem(at: library.root)
    }

    private func prepare() throws -> Plan {
        var selection = try Selection(folder: library.incoming)
        for i in 0..<7 {
            let path = library.root.appendingPathComponent("\(i).heic")
            try Data([UInt8(i)]).write(to: path)
            try selection.copy(path)
        }
        return try library.prepare(selection, choices: Choices(.stack, mode: .comet))
    }

    private func run(_ camera: Camera, _ plan: Plan, _ control: Control = Control(),
                     _ update: @escaping (Update) -> Void = { _ in }) throws -> Data {
        let entry = try Job(library: library, plan: plan, device: camera, control: control, update: update).run()
        XCTAssertEqual(entry.skipped.map(\.index), [1])
        XCTAssertEqual(entry.skipped.map(\.name), ["1.heic"])
        XCTAssertEqual(entry.frames, 6)
        return try Data(contentsOf: library.folder(entry.id).appendingPathComponent(XCTUnwrap(entry.picture)))
    }

    func testOutOfOrderFailureAndResume() throws {
        let one = Camera(1)
        let expected = try run(one, prepare())
        XCTAssertEqual(one.counts.order, Array(0..<7))
        let three = Camera(3, waitForThree: true)
        XCTAssertEqual(try run(three, prepare()), expected)
        XCTAssertNotEqual(three.counts.order.first, 0)
        XCTAssertEqual(three.counts.peak, 3)

        let plan = try prepare()
        let control = Control()
        XCTAssertThrowsError(try run(three, plan, control) {
            if $0.done == 3 { control.pause() }
        }) { XCTAssertEqual($0 as? Problem, .paused) }
        XCTAssertEqual(three.counts.active, 0)
        XCTAssertEqual(library.completedPhotos, 3)
        let resumed = Camera(2)
        XCTAssertEqual(try run(resumed, plan), expected)
        XCTAssertEqual(resumed.counts.order.sorted(), [3, 4, 5, 6])
    }

    func testBoundedByMemoryAndWarning() throws {
        let pixels = 64 * 48
        // Allow one HEIC decode and the initial comet accumulator. There is
        // room for a second RGB frame but not a second simultaneous decode.
        let small = Camera(4, available: (96 << 20) + 18 * pixels)
        let expected = try run(small, prepare())
        XCTAssertEqual(small.counts.peak, 1)
        let shrinking = Camera(3)
        XCTAssertEqual(try run(shrinking, prepare()) {
            // The first three are already decoded or in flight. Once the first
            // has been added there's no need to allocate the accumulator again.
            if $0.done == 1 { shrinking.available = (96 << 20) + 2 * pixels }
            if $0.done == 3 { shrinking.available = 1 << 30 }
        }, expected)
        let warned = Camera(3)
        let control = Control()
        XCTAssertEqual(try run(warned, prepare(), control) {
            if $0.done == 1 { control.memoryWarning() }
        }, expected)
        XCTAssertTrue(control.conserveMemory)
        XCTAssertEqual(warned.counts.order.suffix(4), [3, 4, 5, 6])
        XCTAssertEqual(warned.counts.active, 0)
    }

    func testCancelDrainsWorkersBeforeDiscard() throws {
        let control = Control()
        let camera = Camera(3)
        XCTAssertThrowsError(try run(camera, prepare(), control) {
            if $0.done == 1 { control.cancel() }
        }) { XCTAssertEqual($0 as? Problem, .stopped) }
        XCTAssertEqual(camera.counts.active, 0)
        XCTAssertNil(library.unfinished)
        XCTAssertTrue(library.history().isEmpty)
    }

    func testJPEGBytesAcrossWorkerCounts() throws {
        let directory = try XCTUnwrap(ProcessInfo.processInfo.environment["IOS_REFERENCE"])
        let benchmark = ProcessInfo.processInfo.environment["IOS_BENCH"] == "1"
        let size = benchmark ? Dimensions(3000, 2000) : Dimensions(531, 517)
        let count = benchmark ? 18 : 4
        var reference: Data?
        for cores in benchmark ? [1, 3, 3, 1, 1, 3] : [1, 3] {
            var selection = try Selection(folder: library.incoming)
            for i in 0..<count {
                let name = benchmark ? "large.jpg" : "\(i).jpg"
                try selection.copy(URL(fileURLWithPath: directory).appendingPathComponent(name))
            }
            let plan = try library.prepare(selection, choices: Choices(.stack))
            let camera = Camera(cores, size: size)
            let start = Date()
            var elapsed: Double?
            let entry = try Job(library: library, plan: plan, device: camera, control: Control()) { status in
                if status.done == count && elapsed == nil { elapsed = Date().timeIntervalSince(start) }
            }.run()
            if benchmark {
                print("18 × 6 MP JPEG, \(cores) decoder(s), through last add \(try XCTUnwrap(elapsed)) s, total \(Date().timeIntervalSince(start)) s")
            }
            XCTAssertEqual(entry.frames, count)
            let result = try Data(contentsOf: library.folder(entry.id).appendingPathComponent(XCTUnwrap(entry.picture)))
            if let reference { XCTAssertEqual(result, reference) } else { reference = result }
            try library.remove(entry)
        }
    }
}
