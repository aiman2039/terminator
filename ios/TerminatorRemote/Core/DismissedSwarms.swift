import Foundation

/// Stopped swarm boards the user dismissed on this iPhone, saved as
/// `host/board` ids so a refresh or relaunch does not show them again.
struct DismissedSwarms {
    static let key = "dismissed-swarms"
    private let defaults: UserDefaults

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
    }

    func all() -> Set<String> {
        Set(defaults.stringArray(forKey: Self.key) ?? [])
    }

    private func save(_ ids: Set<String>) {
        if ids.isEmpty {
            defaults.removeObject(forKey: Self.key)
        } else {
            defaults.set(ids.sorted(), forKey: Self.key)
        }
    }

    /// Hides one stopped board and returns all hidden ids.
    @discardableResult
    func hide(_ id: String) -> Set<String> {
        var ids = all()
        ids.insert(id)
        save(ids)
        return ids
    }

    /// Keeps only ids a loaded computer still lists, keeps ids of computers
    /// whose list is not loaded yet, and stops hiding any running board: an id
    /// reused by a new task must show its new run.
    @discardableResult
    func sync(listed: Set<String>, active: Set<String>, loadedHosts: Set<String>) -> Set<String> {
        let kept = all().filter { id in
            guard !active.contains(id) else { return false }
            if listed.contains(id) { return true }
            let host = id.split(separator: "/", maxSplits: 1).first.map(String.init) ?? ""
            return !loadedHosts.contains(host)
        }
        save(kept)
        return kept
    }

    /// Drops every dismissed board of one forgotten computer.
    @discardableResult
    func removeHost(_ host: String) -> Set<String> {
        let prefix = host + "/"
        let kept = all().filter { !$0.hasPrefix(prefix) }
        save(kept)
        return kept
    }

    func clear() {
        defaults.removeObject(forKey: Self.key)
    }
}

/// Which boards Now shows under Earlier.
enum NowBoardFilter {
    static func earlier(_ boards: [NowBoard], hidden: Set<String>) -> [NowBoard] {
        boards.filter { !$0.isActive && !hidden.contains($0.id) }
    }
}
