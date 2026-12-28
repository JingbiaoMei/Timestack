import Foundation

public struct Photo: Identifiable, Codable, Hashable, Sendable {
    public let id: String
    public let name: String
    public let bytes: Int64
    var jpeg: Bool { id.hasSuffix(".jpg") }
}

public struct Selection: Sendable {
    public let folder: URL
    public var photos: [Photo] = []
    public var ignored = 0

    public init(folder: URL) throws {
        self.folder = folder
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    // A provider can give two photos the same name. Keep the display name but
    // assign each file its own relative path, valid even after the app moves.
    public mutating func copy(_ url: URL, name: String? = nil) throws {
        let handle = try FileHandle(forReadingFrom: url)
        defer { try? handle.close() }
        let prefix = try handle.read(upToCount: 12) ?? Data()
        let jpeg = prefix.starts(with: [255, 216, 255])
        let heic = prefix.count >= 12 && prefix[4..<8] == Data("ftyp".utf8)
        let ext = url.pathExtension.lowercased()
        guard jpeg || heic || ["jpg", "jpeg", "heic", "heif"].contains(ext) else {
            ignored += 1
            return
        }
        let id = UUID().uuidString + (jpeg || (!heic && ["jpg", "jpeg"].contains(ext)) ? ".jpg" : ".heic")
        let path = folder.appendingPathComponent(id)
        try FileManager.default.copyItem(at: url, to: path)
        let count = try handle.seekToEnd()
        photos.append(Photo(id: id, name: name ?? url.lastPathComponent, bytes: Int64(count)))
    }

    public mutating func sort() {
        photos.sort { $0.name.caseInsensitiveCompare($1.name) == .orderedAscending }
    }

    public func url(_ photo: Photo) -> URL { folder.appendingPathComponent(photo.id) }
}

public struct Plan: Codable, Sendable {
    public let id: UUID
    public let photos: [Photo]
    public let choices: Choices
}

public struct Skipped: Codable, Sendable {
    public let index: Int
    public let name: String
    public let reason: String
}

public struct Entry: Identifiable, Codable, Sendable {
    public let id: UUID
    public let date: Date
    public let choices: Choices
    public let frames: Int
    public let size: Dimensions
    public let orientation: Int
    public let picture, movie: String?
    public let videoSize, requestedSize: Dimensions?
    public let videoError: String?
    public let skipped: [Skipped]
    public let blurred: [String]
    public let seconds: Double
}

public struct Library: Sendable {
    public let root: URL
    private var files: FileManager { .default }
    private var results: URL { root.appendingPathComponent("results") }
    private var work: URL { root.appendingPathComponent("work") }
    private var planFile: URL { work.appendingPathComponent("job.json") }
    private var settings: URL { root.appendingPathComponent("choices.json") }
    var inputs: URL { work.appendingPathComponent("photos") }
    var engine: URL { work.appendingPathComponent("engine") }
    var output: URL { work.appendingPathComponent("output") }
    public var incoming: URL { root.appendingPathComponent("incoming") }

    public init(root: URL) { self.root = root }

    public func folder(_ id: UUID) -> URL { results.appendingPathComponent(id.uuidString) }

    public func history() -> [Entry] {
        let dirs = (try? files.contentsOfDirectory(at: results, includingPropertiesForKeys: nil)) ?? []
        return dirs.compactMap { dir -> Entry? in
            guard let entry = try? read(Entry.self, dir.appendingPathComponent("entry.json")),
                  dir.lastPathComponent == entry.id.uuidString else { return nil }
            return entry
        }.sorted { $0.date > $1.date }
    }

    public func remove(_ entry: Entry) throws { try files.removeItem(at: folder(entry.id)) }

    public var preferences: Preferences { (try? read(Preferences.self, settings)) ?? Preferences() }

    public var unfinished: Plan? {
        guard let plan = try? read(Plan.self, planFile),
              !files.fileExists(atPath: folder(plan.id).path) else { return nil }
        return plan
    }

    // The second line of a checkpoint is its JSON header. Looking up the
    // completed count on the home screen must not restore a frame-sized sum.
    public var completedPhotos: Int? {
        struct Header: Decodable {
            struct Note: Decodable { let done: Int }
            let note: Note
        }
        let url = engine.appendingPathComponent("stack.checkpoint")
        guard let file = try? FileHandle(forReadingFrom: url) else { return nil }
        defer { try? file.close() }
        var bytes = Data()
        while bytes.count < 1 << 20 {
            guard let block = try? file.read(upToCount: 4096), !block.isEmpty else { return nil }
            bytes.append(block)
            if let start = bytes.firstIndex(of: 10), let end = bytes[(start+1)...].firstIndex(of: 10) {
                return try? JSONDecoder().decode(Header.self, from: bytes[(start+1)..<end]).note.done
            }
        }
        return nil
    }

    public func discard() throws {
        if files.fileExists(atPath: work.path) { try files.removeItem(at: work) }
    }

    public func prepare(_ selection: Selection, choices: Choices) throws -> Plan {
        try choices.validate(count: selection.photos.count)
        guard unfinished == nil else { throw Problem.invalid }
        let plan = Plan(id: UUID(), photos: selection.photos, choices: choices)
        try discard()
        try files.createDirectory(at: work, withIntermediateDirectories: true)
        var prefs = preferences
        prefs.remember(choices)
        try JSONEncoder().encode(prefs).write(to: settings, options: .atomic)
        try files.moveItem(at: selection.folder, to: inputs)
        do {
            try JSONEncoder().encode(plan).write(to: planFile, options: .atomic)
        } catch {
            try? files.moveItem(at: inputs, to: selection.folder)
            throw error
        }
        return plan
    }

    func reset(_ dir: URL) throws {
        if files.fileExists(atPath: dir.path) { try files.removeItem(at: dir) }
        try files.createDirectory(at: dir, withIntermediateDirectories: true)
    }

    func publish(_ entry: Entry, automatic: Bool) throws {
        // A crash cannot leave a published result without its pending Photos request.
        if automatic { try record(.pending, in: output) }
        try JSONEncoder().encode(entry).write(to: output.appendingPathComponent("entry.json"), options: .atomic)
        try files.createDirectory(at: results, withIntermediateDirectories: true)
        // The rename publishes the picture, video, preview and history together.
        try files.moveItem(at: output, to: folder(entry.id))
        try? discard()
    }

    private func read<T: Decodable>(_ type: T.Type, _ url: URL) throws -> T {
        try JSONDecoder().decode(type, from: Data(contentsOf: url))
    }
}

public struct TileSource: Sendable {
    public static let side = 512
    public let size: Dimensions
    public let folder: URL

    public init(size: Dimensions, folder: URL) {
        self.size = size
        self.folder = folder
    }

    public func read(x: Int, y: Int) throws -> Data {
        guard x >= 0, y >= 0, x < size.width, y < size.height,
              x % Self.side == 0, y % Self.side == 0 else { throw Problem.invalid }
        let w = min(Self.side, size.width - x)
        let h = min(Self.side, size.height - y)
        let offset = 3 * (y * size.width + x * h)
        let file = try FileHandle(forReadingFrom: folder.appendingPathComponent("tiles.rgb"))
        defer { try? file.close() }
        try file.seek(toOffset: UInt64(offset))
        guard let bytes = try file.read(upToCount: w*h*3), bytes.count == w*h*3 else { throw Problem.unreadable }
        return bytes
    }
}
