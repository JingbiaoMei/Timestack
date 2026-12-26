import Foundation
import TimestackKit

func word(_ key: String, _ arguments: CVarArg...) -> String {
    let format = NSLocalizedString(key, comment: "")
    if arguments.isEmpty { return format }
    return String(format: format, locale: Locale.current, arguments: arguments)
}

func countWord(_ key: String, _ count: Int) -> String {
    String.localizedStringWithFormat(NSLocalizedString(key, comment: ""), Int32(count))
}

func duration(_ seconds: Double) -> String {
    let s = Int(seconds.rounded())
    if s < 60 { return word("duration_seconds", s) }
    if s % 60 == 0 { return word("duration_minutes", s / 60) }
    return word("duration_minutes_seconds", s / 60, s % 60)
}

extension Choices {
    var title: String {
        switch make {
        case .stack: word(mode.titleKey)
        case .both: word("title_both", word(mode.titleKey))
        case .timeLapse: word(mode == .latest ? "title_time_lapse" : "title_\(mode.suffix)_time_lapse")
        }
    }

    func summary(_ frames: Int) -> String {
        let photos = countWord("photos", frames)
        guard video else { return photos }
        return word(picture ? "summary_video_fps" : "summary_time_lapse_fps",
                    photos, Double(frames) / Double(fps) + Double(hold), fps)
    }
}

func reason(_ message: String) -> String {
    if message.hasPrefix("it does not fit") { return word("does_not_fit") }
    return message.isEmpty ? word("could_not_open") : message
}

func explain(_ error: Error) -> String {
    guard let problem = error as? Problem else { return error.localizedDescription }
    switch problem {
    case .tooFew: return word("keep_at_least_2")
    case .tooMany(let n): return countWord("median_too_many", n)
    case .noRoom(let need, let free): return word("no_room", word("kind_median"), Double(need)/1e9, Double(free)/1e9)
    case .memory: return word("memory")
    case .engine(let message): return reason(message)
    case .none(let file, let message): return word("none_stacked_because", file, reason(message))
    case .video(let w, let h, let fps): return word("video_failed", word("cannot_encode", w, h, fps))
    case .photosDenied: return word("allow_photos")
    case .stopped, .paused: return word("not_finished")
    case .invalid, .unreadable: return word("could_not_open")
    }
}
