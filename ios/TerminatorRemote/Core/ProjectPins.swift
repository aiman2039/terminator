import Foundation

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
