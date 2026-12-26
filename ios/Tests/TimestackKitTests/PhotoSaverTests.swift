import Foundation
import XCTest
@testable import TimestackKit

@MainActor private final class Album: PhotoDestination {
    var grant = true
    var fail = false
    var checks = 0
    var submissions = [[URL]]()
    var duringSave: (() async throws -> Void)?

    func allowed() async -> Bool {
        checks += 1
        return grant
    }

    func add(_ files: [URL]) async throws {
        submissions.append(files)
        try await duringSave?()
        if fail { throw Problem.unreadable }
    }
}

final class PhotoSaverTests: XCTestCase {
    private let library = Library(root: FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString))

    override func tearDownWithError() throws {
        try FileManager.default.removeItem(at: library.root)
    }

    private func publish(automatic: Bool = true, picture: String? = "stack.tif", movie: String? = "video.mp4") throws -> Entry {
        try library.reset(library.output)
        let entry = Entry(id: UUID(), date: Date(), choices: Choices(.both), frames: 12, size: Dimensions(32, 24),
                          orientation: 1, picture: picture, movie: movie, videoSize: nil, requestedSize: nil,
                          videoError: nil, skipped: [], blurred: [], seconds: 1)
        try library.publish(entry, automatic: automatic)
        return entry
    }

    @MainActor func testOneTransactionEvenAcrossRestartAndManualTap() async throws {
        let album = Album()
        let saver = PhotoSaver(library: library, destination: album)
        await saver.process(library.history(), automatic: true)
        XCTAssertEqual(album.checks, 0)
        let entry = try publish()
        XCTAssertEqual(saver.state(entry), .pending)
        let library = self.library
        album.duringSave = {
            XCTAssertTrue(saver.busy(entry))
            XCTAssertEqual(library.photoState(entry), .sending)
            try await saver.save(entry)
            // Relaunch after handoff but before the success receipt.
            let restarted = PhotoSaver(library: library, destination: album)
            await restarted.process(library.history(), automatic: true)
            try await restarted.save(entry)
            XCTAssertEqual(restarted.state(entry), .sending)
        }
        defer { album.duringSave = nil }
        await saver.process(library.history(), automatic: true)
        XCTAssertEqual(saver.state(entry), .saved)
        let restarted = PhotoSaver(library: library, destination: album)
        await restarted.process(library.history(), automatic: true)
        try await restarted.save(entry)
        XCTAssertEqual(album.submissions.map { $0.map(\.lastPathComponent) }, [["stack.tif", "video.mp4"]])
        XCTAssertEqual(album.checks, 1)
    }

    @MainActor func testOffDoesNotBackfillAndManualSaveStillWorks() async throws {
        let album = Album()
        let saver = PhotoSaver(library: library, destination: album)
        let local = try publish(automatic: false, picture: nil)
        let pending = try publish(movie: nil)
        await saver.process(library.history(), automatic: false)
        await saver.process(library.history(), automatic: true)
        XCTAssertEqual(album.checks, 0)
        XCTAssertEqual(saver.state(local), .local)
        XCTAssertEqual(saver.state(pending), .local)
        try await saver.save(local)
        try await saver.save(local)
        XCTAssertEqual(album.submissions, [local.files(in: library)])
    }

    @MainActor func testDenialOnlyOnceAndExplicitFailureCanRetry() async throws {
        let album = Album()
        let saver = PhotoSaver(library: library, destination: album)
        album.grant = false
        let first = try publish()
        await saver.process([first], automatic: true)
        XCTAssertTrue(saver.takeDenial(first))
        XCTAssertFalse(saver.takeDenial(first))
        let second = try publish(movie: nil)
        let restarted = PhotoSaver(library: library, destination: album)
        await restarted.process(library.history(), automatic: true)
        XCTAssertFalse(restarted.takeDenial(second))
        XCTAssertEqual(library.history().count, 2)
        XCTAssertTrue(album.submissions.isEmpty)
        album.grant = true
        album.fail = true
        let third = try publish()
        await restarted.process(library.history(), automatic: true)
        await restarted.process(library.history(), automatic: true)
        XCTAssertEqual(album.submissions.count, 1)
        XCTAssertEqual(restarted.state(third), .failed)
        album.fail = false
        try await restarted.save(second)
        try await restarted.save(third)
        XCTAssertEqual(restarted.state(third), .saved)
        XCTAssertEqual(album.submissions[1].map(\.lastPathComponent), ["stack.tif"])
    }
}
