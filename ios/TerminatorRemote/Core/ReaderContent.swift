import Foundation

/// How one terminal cell is drawn: colors, text style and an OSC 8 target.
struct ReaderCellStyle: Hashable {
    struct Flags: OptionSet, Hashable {
        let rawValue: UInt8
        static let bold = Flags(rawValue: 1)
        static let italic = Flags(rawValue: 2)
        static let underline = Flags(rawValue: 4)
        static let dim = Flags(rawValue: 8)
        static let inverse = Flags(rawValue: 16)
        static let strike = Flags(rawValue: 32)
    }

    var fg: TermColor?
    var bg: TermColor?
    var flags: Flags = []
    /// OSC 8 hyperlink target.
    var link: String?

    static let plain = ReaderCellStyle()

    var isPlain: Bool { self == .plain }

    /// True when a blank cell drawn in this style looks like one drawn in
    /// `other`: only the foreground (invisible on a space) differs.
    func blankLooksLike(_ other: ReaderCellStyle) -> Bool {
        let visible: Flags = [.underline, .inverse, .strike]
        return bg == other.bg && link == other.link
            && flags.intersection(visible) == other.flags.intersection(visible)
    }
}

/// A styled range of Reader text, in UTF-16 units.
struct ReaderRun: Equatable {
    var location: Int
    var length: Int
    var style: ReaderCellStyle

    var end: Int { location + length }
}

/// Reader text with the style runs of its non-plain parts, sorted.
struct ReaderContent: Equatable {
    var text: String
    var runs: [ReaderRun]

    init(text: String = "", runs: [ReaderRun] = []) {
        self.text = text
        self.runs = runs
    }

    static let empty = ReaderContent()

    var isEmpty: Bool { text.isEmpty }
}

enum ReaderRuns {
    /// The UTF-16 location in the new text where styles first differ from
    /// the old ones, when `removedHead` units left the start of the old text;
    /// nil when every style matches.
    static func firstChange(old: [ReaderRun], removedHead: Int, new: [ReaderRun]) -> Int? {
        var start = 0
        while start < old.count && old[start].location < removedHead { start += 1 }
        var index = 0
        while index < new.count {
            let oldIndex = start + index
            guard oldIndex < old.count else { return new[index].location }
            var shifted = old[oldIndex]
            shifted.location -= removedHead
            if shifted != new[index] { return min(shifted.location, new[index].location) }
            index += 1
        }
        let oldIndex = start + index
        return oldIndex < old.count ? old[oldIndex].location - removedHead : nil
    }

    /// The runs that overlap `location..<end`, moved so `location` is 0 and
    /// clipped to that range.
    static func slice(_ runs: [ReaderRun], from location: Int, to end: Int) -> [ReaderRun] {
        var low = 0
        var high = runs.count
        while low < high {
            let mid = (low + high) / 2
            if runs[mid].end <= location { low = mid + 1 } else { high = mid }
        }
        var out: [ReaderRun] = []
        var index = low
        while index < runs.count, runs[index].location < end {
            let run = runs[index]
            let start = max(run.location, location)
            let stop = min(run.end, end)
            if stop > start {
                out.append(ReaderRun(location: start - location, length: stop - start, style: run.style))
            }
            index += 1
        }
        return out
    }
}
