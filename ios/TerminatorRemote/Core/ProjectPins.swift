import Foundation

/// How the Projects tab orders one computer's projects.
enum ProjectSort: String, CaseIterable, Identifiable {
    /// The computer's own project order from `hosts_info`.
    case computerOrder = "computer"
    case name = "name"

    static let defaultsKey = "project-sort"

    var id: String { rawValue }

    var title: String {
        switch self {
        case .computerOrder: return "Computer order"
        case .name: return "Name (A–Z)"
        }
    }
}

enum ProjectSorting {
    /// Pinned projects first, then the selected sort. Equal names keep the
    /// computer's order.
    static func sort(_ projects: [ProjectInfo], pinned: Set<String>, by sort: ProjectSort) -> [ProjectInfo] {
        projects.enumerated()
            .sorted { left, right in
                let leftPinned = pinned.contains(left.element.id)
                let rightPinned = pinned.contains(right.element.id)
                if leftPinned != rightPinned { return leftPinned }
                if sort == .name {
                    let order = left.element.name.localizedCaseInsensitiveCompare(right.element.name)
                    if order != .orderedSame { return order == .orderedAscending }
                }
                return left.offset < right.offset
            }
            .map(\.element)
    }
}

/// Project ids pinned to the top on this iPhone, saved per computer.
struct ProjectPins {
    private let host: String
    private let defaults: UserDefaults

    init(host: String, defaults: UserDefaults = .standard) {
        self.host = host
        self.defaults = defaults
    }

    private var key: String { "pinned-projects." + host }

    func all() -> Set<String> {
        Set(defaults.stringArray(forKey: key) ?? [])
    }

    /// Adds or removes `project` and returns all pinned ids.
    @discardableResult
    func toggle(_ project: String) -> Set<String> {
        var ids = all()
        if ids.contains(project) {
            ids.remove(project)
        } else {
            ids.insert(project)
        }
        defaults.set(ids.sorted(), forKey: key)
        return ids
    }

    /// Removes every pinned project of this computer.
    func clear() {
        defaults.removeObject(forKey: key)
    }
}
