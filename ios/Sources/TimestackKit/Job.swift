import Foundation

public struct Update: Sendable {
    public let done, total, skipped: Int
    public let preview: Data?
    public let comparing: Double?
    public let saving: Bool
    public let remaining: Double?

    public var fraction: Double { comparing ?? Double(done) / Double(total) }
}

// Background expiry asks for a checkpoint. Only an explicit discard removes the job.
public final class Control: @unchecked Sendable {
    private let lock = NSLock()
    private var stop: Problem?
    private var save = false
    public init() {}

    public func cancel() { lock.withLock { stop = .stopped } }
    public func pause() { lock.withLock { if stop == nil { stop = .paused } } }
    public func checkpoint() { lock.withLock { save = true } }

    func poll() -> (Problem?, Bool) {
        lock.withLock {
            defer { save = false }
            return (stop, save)
        }
    }
}

protocol Movie: AnyObject {
    func append(_ engine: Engine) throws
    func finish() throws
    func cancel()
}

protocol Device {
    var available: Int { get }
    func diskSpace(at url: URL) throws -> Int64
    func dimensions(_ url: URL) throws -> Dimensions
    func heicHeader(_ url: URL) throws -> Data
    func pixels(_ url: URL) throws -> Pixels
    func writer(_ url: URL, size: Dimensions, fps: Int, orientation: Int) throws -> any Movie
}

extension Device {
    func diskSpace(at url: URL) throws -> Int64 {
        let volume = try FileManager.default.attributesOfFileSystem(forPath: url.path)
        guard let bytes = volume[.systemFreeSize] as? NSNumber else { throw Problem.unreadable }
        return bytes.int64Value
    }
}

struct Cursor: Codable {
    var done = 0
    var skipped = [Skipped]()
    var first: Int?
}

struct Job {
    let library: Library
    let plan: Plan
    let device: any Device
    let control: Control
    var update: (Update) -> Void
    private var choices: Choices { plan.choices }
    private var memory: Int { min(256 << 20, max(0, device.available / 6)) }

    private func url(_ photo: Photo) -> URL { library.inputs.appendingPathComponent(photo.id) }

    private func header(_ photo: Photo) throws -> Data {
        if !photo.jpeg { return try device.heicHeader(url(photo)) }
        let file = try FileHandle(forReadingFrom: url(photo))
        defer { try? file.close() }
        return try file.read(upToCount: 256 << 10) ?? Data()
    }

    private func load(_ photo: Photo, into stack: Engine) throws {
        let path = url(photo)
        let size = try device.dimensions(path)
        guard size.width > 0, size.height > 0, size.width <= 65535, size.height <= 65535 else {
            throw Problem.unreadable
        }
        // Leave headroom for the aligner, codec and UI. Only the first add also
        // needs space for the accumulator. HEIC can briefly need two RGBA copies.
        let accumulator = switch choices.mode {
        case .mean: 12
        case .median, .comet: 6
        case .hdr: 14
        default: 3
        }
        let work = (photo.jpeg ? 4 : 11) + (choices.aligned ? 4 : 0) + (choices.mode == .hdr ? 10 : 0)
        let required = (work + (stack.frames == 0 ? accumulator : 0)) * size.width * size.height
        guard device.available > required + (96 << 20) else { throw Problem.memory }
        if photo.jpeg {
            try stack.add(Decoded(jpeg: Data(contentsOf: path, options: .mappedIfSafe)))
        } else {
            try stack.add(Decoded(pixels: device.pixels(path)))
        }
    }

    private func open() throws -> (Engine, Cursor) {
        let dir = library.engine
        let checkpoint = dir.appendingPathComponent("stack.checkpoint")
        if !choices.video, let bytes = try? checkpoint.resourceValues(forKeys: [.fileSizeKey]).fileSize {
            // Restoring a sum can briefly need both its serialized and native arrays.
            guard device.available > bytes * 2 + (96 << 20) else { throw Problem.memory }
            if let saved = try? Engine(choices, at: dir, memory: memory, resume: true),
               let cursor: Cursor = try? saved.note(), cursor.done <= plan.photos.count,
               let first = cursor.first, (0..<cursor.done).contains(first),
               cursor.done == saved.frames + cursor.skipped.count {
                return (saved, cursor)
            }
        }
        try library.reset(dir)
        return (try Engine(choices, at: dir, memory: memory), Cursor())
    }

    func run() throws -> Entry {
        do { return try process() }
        catch Problem.stopped {
            try library.discard()
            throw Problem.stopped
        } catch {
            // A partial video or export cannot be resumed and could fill the disk.
            try? FileManager.default.removeItem(at: library.output)
            throw error
        }
    }

    private func process() throws -> Entry {
        let started = Date()
        try choices.validate(count: plan.photos.count)
        try library.reset(library.output)
        var photos = plan.photos
        if choices.mode == .hdr {
            let exposures = photos.map { (try? Engine.exposure(header($0))) ?? .nan }
            let middle = photos.remove(at: Engine.middle(exposures))
            photos.insert(middle, at: 0)
        }
        let (stack, saved) = try open()
        var cursor = saved
        var source = try saved.first.map { try header(photos[$0]) } ?? Data()
        var lastSave = started
        var lastPreview = Date.distantPast
        let preview = library.output.appendingPathComponent("preview.jpg")
        let temporary = library.output.appendingPathComponent("writing.mp4")
        var movie: (any Movie)?
        var videoError: String?
        var requested: Dimensions?
        var encoded: Dimensions?
        var finished = false
        defer { if !finished { movie?.cancel() } }

        func boundary() throws {
            let (stop, save) = control.poll()
            if !choices.video, stack.frames > 0, stop != .stopped,
               save || stop == .paused || Date().timeIntervalSince(lastSave) >= 30 {
                try stack.checkpoint(cursor)
                lastSave = Date()
            }
            if let stop { throw stop }
        }

        func report(comparing: Double? = nil, saving: Bool = false) throws {
            var data: Data?
            if stack.frames > 0 && (saving || Date().timeIntervalSince(lastPreview) >= 1.5) {
                try stack.preview(at: preview, header: source)
                data = try Data(contentsOf: preview)
                lastPreview = Date()
            }
            let count = cursor.done - saved.done
            let rate = count > 0 ? Date().timeIntervalSince(started) / Double(count) : nil
            update(Update(done: cursor.done, total: photos.count, skipped: cursor.skipped.count,
                          preview: data, comparing: comparing, saving: saving,
                          remaining: rate.map { $0 * Double(photos.count - cursor.done) }))
        }

        func videoFailed(_ error: Error) throws {
            movie?.cancel()
            movie = nil
            stack.stopVideo()
            try? FileManager.default.removeItem(at: temporary)
            if !choices.picture { throw error }
            videoError = error is Problem ? "" : error.localizedDescription
        }

        func appendFrame() throws {
            if let movie {
                try movie.append(stack)
                return
            }
            let wanted = stack.videoSize(choices.side)
            requested = wanted
            for side in choices.side == 2160 ? [2160, 1080] : [1080] {
                let size = stack.videoSize(side)
                if size.width == 0 { break }
                do {
                    try? FileManager.default.removeItem(at: temporary)
                    movie = try device.writer(temporary, size: size, fps: choices.fps,
                                              orientation: Engine.orientation(source))
                    try stack.startVideo(size)
                    try movie?.append(stack)
                    encoded = size
                    return
                } catch {
                    movie?.cancel()
                    movie = nil
                    stack.stopVideo()
                }
            }
            throw Problem.video(wanted.width, wanted.height, choices.fps)
        }

        var checkedSpace = false
        try report()
        while cursor.done < photos.count {
            try boundary()
            let index = cursor.done
            let photo = photos[index]
            do {
                let first = stack.frames == 0
                let metadata = first ? try header(photo) : Data()
                try load(photo, into: stack)
                if first {
                    cursor.first = index
                    source = metadata
                }
            } catch Problem.memory { throw Problem.memory }
            catch {
                let reason: String
                if case Problem.engine(let message) = error { reason = message }
                else { reason = error is Problem ? "" : error.localizedDescription }
                cursor.skipped.append(Skipped(index: index, name: photo.name, reason: reason))
                cursor.done += 1
                try report()
                continue
            }
            cursor.done += 1
            if !checkedSpace && choices.mode == .median {
                let have = try device.diskSpace(at: library.root)
                let bytes = Int64(stack.size.width * stack.size.height * 3)
                let needed = bytes * Int64(photos.count - cursor.done) + (256 << 20)
                if have < needed { throw Problem.noRoom(needed, have) }
                checkedSpace = true
            }
            if choices.video && videoError == nil {
                do { try appendFrame() } catch { try videoFailed(error) }
            }
            try report()
        }
        guard stack.frames > 0 else {
            throw Problem.none(cursor.skipped.first?.name ?? "", cursor.skipped.first?.reason ?? "")
        }
        while stack.rows < stack.size.height {
            try boundary()
            try stack.finishStep(memory: memory)
            try report(comparing: Double(stack.rows) / Double(stack.size.height))
        }
        try boundary()
        try report(saving: true)
        let first = photos.map(\.name).min()!
        var videoName, pictureName: String?
        if let writer = movie {
            do {
                for _ in 0..<(choices.hold * choices.fps) {
                    try boundary()
                    try writer.append(stack)
                }
                try writer.finish()
                let name = choices.filename(first: first, frames: stack.frames, movie: true)
                try FileManager.default.moveItem(at: temporary, to: library.output.appendingPathComponent(name))
                videoName = name
                finished = true
            } catch Problem.stopped { throw Problem.stopped }
            catch Problem.paused { throw Problem.paused }
            catch { try videoFailed(error) }
            stack.stopVideo()
        }
        if choices.picture {
            let pixels = stack.size.width * stack.size.height
            let bytes = choices.mode == .hdr ? 14 : 6
            guard device.available > pixels * bytes + (96 << 20) else { throw Problem.memory }
            let name = choices.filename(first: first, frames: stack.frames, movie: false)
            let description = "\(choices.mode.english): a stack of \(stack.frames) photos"
            try stack.write(to: library.output, filename: name, header: source, tiff: choices.tiff, description: description)
            pictureName = name
        }
        try boundary()
        let omitted = Set(cursor.skipped.map(\.index))
        let accepted = photos.indices.filter { !omitted.contains($0) }
        let blurred = stack.blurred.map { photos[accepted[$0]].name }
        var made = choices
        if videoError != nil { made.make = .stack }
        let entry = Entry(id: plan.id, date: Date(), choices: made, frames: stack.frames, size: stack.size,
                          orientation: Engine.orientation(source), picture: pictureName, movie: videoName,
                          videoSize: encoded, requestedSize: requested, videoError: videoError,
                          skipped: cursor.skipped, blurred: blurred, seconds: Date().timeIntervalSince(started))
        try library.publish(entry)
        return entry
    }
}
