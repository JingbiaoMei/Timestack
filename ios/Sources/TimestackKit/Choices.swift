import CTimestack
import Foundation

public enum Make: String, Codable, CaseIterable, Sendable {
    case stack, timeLapse, both

    public var modes: [Mode] {
        switch self {
        case .stack: [.lighten, .comet, .mean, .median, .hdr, .darken]
        case .timeLapse: [.latest, .comet, .lighten, .mean, .darken]
        case .both: [.lighten, .comet, .mean, .median, .darken]
        }
    }

    public var key: String { self == .timeLapse ? "time_lapse" : rawValue }
}

public enum Mode: String, Codable, Sendable {
    case lighten, comet, mean, median, hdr, darken, latest

    public var canLineUp: Bool { self == .mean || self == .median || self == .hdr }

    public var suffix: String {
        switch self {
        case .lighten: "trails"
        case .mean: "average"
        case .median: "clean"
        case .darken: "darkest"
        case .latest: "timelapse"
        default: rawValue
        }
    }

    public var titleKey: String { self == .median ? "kind_median" : "kind_" + suffix }

    public var styleKey: String {
        switch self {
        case .latest: "style_plain"
        case .comet: "kind_comet"
        default: "style_" + suffix
        }
    }

    // EXIF descriptions are ASCII, independent of the display language.
    var english: String {
        switch self {
        case .lighten: "Trails"
        case .comet: "Comet trails"
        case .mean: "Average"
        case .median: "Without passers-by"
        case .hdr: "HDR"
        case .darken: "Darkest"
        case .latest: "Plain"
        }
    }
}

public struct Choices: Codable, Equatable, Sendable {
    public static let maxMedian = ts_max_median()
    public static let rates = [24, 30, 60]
    public static let lengths = 5...200

    public var make: Make
    public var mode: Mode
    public var length = 30
    public var lineUp = true
    public var tiff = false
    public var side = 2160
    public var fps = 30
    public var plain = true

    public init(_ make: Make, mode: Mode? = nil) {
        self.make = make
        self.mode = mode.flatMap { make.modes.contains($0) ? $0 : nil } ?? make.modes[0]
    }

    public var picture: Bool { make != .timeLapse }
    public var video: Bool { make != .stack }
    public var canLineUp: Bool { picture && mode.canLineUp }
    public var aligned: Bool { canLineUp && lineUp }
    public var plainVideo: Bool { mode == .latest || (make == .both && (plain || mode == .median)) }
    public var hold: Int { video && mode == .lighten && !plainVideo ? 2 : 0 }

    public func validate(count: Int) throws {
        guard count >= 2 else { throw Problem.tooFew }
        guard make.modes.contains(mode), Self.lengths.contains(length),
              [1080, 2160].contains(side), Self.rates.contains(fps) else { throw Problem.invalid }
        if mode == .median && count > Self.maxMedian { throw Problem.tooMany(count) }
    }

    public func filename(first: String, frames: Int, movie: Bool) -> String {
        var stem = (first as NSString).lastPathComponent as NSString
        stem = stem.deletingPathExtension as NSString
        let kind = movie && plainVideo ? "timelapse" : mode.suffix
        let ext = movie ? "mp4" : tiff ? "tif" : "jpg"
        var base = stem as String
        while base.utf8.count > 220 { base.removeLast() }
        return "\(base)_\(kind)_\(frames).\(ext)"
    }
}

public struct Preferences: Codable, Sendable {
    private var last = Choices(.stack)
    private var stack: Mode = .lighten
    private var lapse: Mode = .latest
    public init() {}

    public mutating func remember(_ choices: Choices) {
        if choices.picture { stack = choices.mode } else { lapse = choices.mode }
        last = choices
    }

    public func choices(_ make: Make) -> Choices {
        var copy = last
        copy.make = make
        let mode = make == .timeLapse ? lapse : stack
        copy.mode = make.modes.contains(mode) ? mode : make.modes[0]
        return copy
    }
}

public enum Problem: Error, Equatable, Sendable {
    case tooFew, tooMany(Int), invalid, memory, stopped, paused, unreadable, photosDenied
    case noRoom(Int64, Int64)
    case video(Int, Int, Int)
    case engine(String)
    case none(String, String)
}
