import Foundation
import Testing
@testable import TerminatorRemote

struct ChatTextSizeTests {
    @Test func defaultsToTheIPhoneSettingAndPersists() {
        let suite = "ChatTextSizeTests." + UUID().uuidString
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        #expect(ChatTextSize.load(defaults: defaults) == .system)
        ChatTextSize.xxLarge.save(defaults: defaults)
        #expect(ChatTextSize.load(defaults: defaults) == .xxLarge)
        defaults.set("bogus", forKey: "chat-text-size")
        #expect(ChatTextSize.load(defaults: defaults) == .system)
    }
}
