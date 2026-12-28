import Foundation
import Observation

@MainActor
protocol PhotoDestination {
    func allowed() async -> Bool
    func add(_ files: [URL]) async throws
}

public enum PhotoState: String, Sendable {
    case local, pending, sending, saved, denied, failed
}

extension Entry {
    public func files(in library: Library) -> [URL] {
        [picture, movie].compactMap { $0 }.map { library.folder(id).appendingPathComponent($0) }
    }
}

extension Library {
    func record(_ state: PhotoState, in folder: URL) throws {
        try Data(state.rawValue.utf8).write(to: folder.appendingPathComponent("photos"), options: .atomic)
    }

    func photoState(_ entry: Entry) -> PhotoState {
        let path = folder(entry.id).appendingPathComponent("photos")
        do {
            let bytes = try Data(contentsOf: path)
            // Treat a damaged receipt like a lost response. Retrying could add a duplicate.
            return PhotoState(rawValue: String(decoding: bytes, as: UTF8.self)) ?? .sending
        } catch CocoaError.fileReadNoSuchFile {
            // Older versions and jobs with automatic saving off have no receipt.
            return .local
        } catch { return .sending }
    }
}

// One owner per library. Automatic and explicit saves use the same receipt.
// Keep the request on the main actor so a second tap cannot race authorization.
@MainActor @Observable
public final class PhotoSaver {
    private let library: Library
    private let destination: any PhotoDestination
    private var active = Set<UUID>()

    init(library: Library, destination: any PhotoDestination) {
        self.library = library
        self.destination = destination
    }

    public func busy(_ entry: Entry) -> Bool { active.contains(entry.id) }

    public func state(_ entry: Entry) -> PhotoState {
        busy(entry) ? .pending : library.photoState(entry)
    }

    public func takeDenial(_ entry: Entry) -> Bool {
        guard state(entry) == .denied else { return false }
        let flag = library.root.appendingPathComponent("photos-denial-shown")
        guard !FileManager.default.fileExists(atPath: flag.path) else { return false }
        do {
            try Data().write(to: flag, options: .atomic)
            return true
        } catch { return false }
    }

    public func process(_ entries: [Entry], automatic: Bool) async {
        for entry in entries where !busy(entry) && library.photoState(entry) == .pending {
            if automatic {
                // Refusals and failures stay with the result, without an alert.
                try? await save(entry)
            } else {
                try? library.record(.local, in: library.folder(entry.id))
            }
        }
    }

    public func save(_ entry: Entry) async throws {
        let folder = library.folder(entry.id)
        let state = library.photoState(entry)
        guard state != .saved, state != .sending, active.insert(entry.id).inserted else { return }
        defer { active.remove(entry.id) }
        guard await destination.allowed() else {
            try library.record(.denied, in: folder)
            throw Problem.photosDenied
        }
        // Add-only authorization cannot verify which assets made it into Photos.
        // Leave this marker in place if killed, even before the transaction returns.
        try library.record(.sending, in: folder)
        do {
            try await destination.add(entry.files(in: library))
        } catch {
            // A definite failure permits a later manual retry.
            try library.record(.failed, in: folder)
            throw error
        }
        try library.record(.saved, in: folder)
    }
}
