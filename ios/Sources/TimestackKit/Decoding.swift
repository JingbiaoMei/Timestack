import Foundation

private struct Cost {
    let decode, work, accumulator: Int

    func scratch(first: Bool) -> Int { work + (first ? accumulator : 0) }
}

// Only the producer writes the result. The job waits for it before reading or
// deleting the input files. Even a failed decode occupies its place in line.
private final class Read: @unchecked Sendable {
    let cost: Cost
    private let ready = DispatchGroup()
    private var result: Result<Decoded, Error>?

    init(cost: Cost, decode: @escaping @Sendable () throws -> Decoded) {
        self.cost = cost
        DispatchQueue.global(qos: .userInitiated).async(group: ready) {
            self.result = Result { try decode() }
        }
    }

    func wait() { ready.wait() }

    func take() throws -> Decoded {
        wait()
        guard let result else { throw Problem.unreadable }
        return try result.get()
    }
}

// Owned by the same serial worker as the engine. A slow photo at the front
// bounds both the number of running decoders and the number of buffered frames.
final class Decoding {
    private let device: any Device
    private let control: Control
    private let directory: URL
    private let choices: Choices
    private let limit: Int
    private var pending: [Read] = []

    init(device: any Device, control: Control, directory: URL, choices: Choices) {
        self.device = device
        self.control = control
        self.directory = directory
        self.choices = choices
        limit = max(1, device.fastCores)
    }

    func drain() {
        for read in pending { read.wait() }
        pending.removeAll()
    }

    private func estimate(_ url: URL, jpeg: Bool) throws -> Cost {
        let size = try device.dimensions(url)
        guard (1...65535).contains(size.width), (1...65535).contains(size.height) else {
            throw Problem.unreadable
        }
        let pixels = size.width * size.height
        let accumulator = switch choices.mode {
        case .mean: 12
        case .median, .comet: 6
        case .hdr: 14
        default: 3
        }
        let work = (choices.aligned ? 4 : 0) + (choices.mode == .hdr ? 10 : 0)
        // HEIC can briefly need two RGBA copies beside the RGB frame.
        return Cost(decode: pixels * (jpeg ? 4 : 11), work: pixels * work, accumulator: pixels * accumulator)
    }

    func next(_ photos: [Photo], at index: Int, first: Bool) throws -> Decoded {
        let available = device.available - (96 << 20)
        var reserved = pending.reduce(0) { $0 + $1.cost.decode }
        var scratch = pending.reduce(0) { max($0, $1.cost.scratch(first: first)) }
        while pending.count < limit && index + pending.count < photos.count {
            if !pending.isEmpty && (control.conserveMemory || control.stopping) { break }
            let photo = photos[index + pending.count]
            let url = directory.appendingPathComponent(photo.id)
            do {
                let cost = try estimate(url, jpeg: photo.jpeg)
                scratch = max(scratch, cost.scratch(first: first))
                guard cost.decode + scratch < available - reserved else {
                    if pending.isEmpty { throw Problem.memory }
                    break
                }
                reserved += cost.decode
                pending.append(Read(cost: cost) { [device, control] in
                    guard !control.stopping else { throw Problem.stopped }
                    if photo.jpeg { return try Decoded(jpeg: Data(contentsOf: url, options: .mappedIfSafe)) }
                    return try Decoded(pixels: device.pixels(url))
                })
            } catch {
                // A later file's bad header must not skip the current photo.
                if pending.isEmpty { throw error }
                break
            }
        }
        let head = pending.removeFirst()
        let photo = try head.take()
        // Available memory may have changed while ImageIO was running. Give up
        // read-ahead first. Only the consumed index advances the job's cursor.
        // A prefetched photo can become the first if earlier reads failed.
        // Once the stack exists its accumulator is already charged to the process.
        let needed = head.cost.scratch(first: first) + (96 << 20)
        if control.conserveMemory || device.available <= needed {
            drain()
            guard device.available > needed else { throw Problem.memory }
        }
        return photo
    }
}
