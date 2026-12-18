import Foundation
import Testing
@testable import TerminatorRemote

struct ControlFrameTests {
    @Test func decodesChallengeOkAndError() throws {
        let nonce = Base64URL.encode(Data(repeating: 7, count: 32))
        #expect(try ControlFrame.decode("{\"t\":\"challenge\",\"nonce\":\"\(nonce)\"}") == .challenge(nonce: Data(repeating: 7, count: 32)))
        #expect(try ControlFrame.decode("{\"t\":\"ok\",\"peer_online\":true}") == .ok(peerOnline: true))
        #expect(try ControlFrame.decode("{\"t\":\"error\",\"code\":\"bad_sig\"}") == .error(code: "bad_sig"))
    }

    @Test func refusesShortNonceAndUnknownType() {
        #expect(throws: ControlFrame.Failure.badFrame) { try ControlFrame.decode("{\"t\":\"challenge\",\"nonce\":\"AQID\"}") }
        #expect(throws: ControlFrame.Failure.badFrame) { try ControlFrame.decode("{\"t\":\"devices\"}") }
        #expect(throws: ControlFrame.Failure.badFrame) { try ControlFrame.decode("ping") }
    }

    @Test func helloCarriesRoleAndValues() throws {
        let text = try Hello.device(publicKey: Data([1, 2]), signature: Data([3]))
        let object = try JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: String]
        #expect(object == ["t": "hello", "role": "device", "pub": "AQI", "sig": "Aw"])
        let pairing = try JSONSerialization.jsonObject(with: Data(try Hello.pairing(token: Data([255])).utf8)) as? [String: String]
        #expect(pairing == ["t": "hello", "role": "pairing", "token": "_w"])
    }
}

struct DataFrameTests {
    @Test func encodesKindZeroPeerAndBody() throws {
        let frame = try DataFrame.encode(body: Data([5, 6]))
        #expect(frame == Data([1]) + Data(repeating: 0, count: 16) + Data([5, 6]))
        #expect(try DataFrame.decode(frame) == .data(peer: Data(repeating: 0, count: 16), body: Data([5, 6])))
    }

    @Test func decodesPeerState() throws {
        #expect(try DataFrame.decode(Data([2]) + Data(repeating: 0, count: 16) + Data([1])) == .peerState(online: true))
        #expect(try DataFrame.decode(Data([2]) + Data(repeating: 0, count: 16) + Data([0])) == .peerState(online: false))
    }

    @Test func acceptsDaemonDataAddressedToThisDevice() throws {
        let target = Data(repeating: 1, count: 16)
        #expect(try DataFrame.decode(Data([1]) + target + Data([7])) == .data(peer: target, body: Data([7])))
    }

    @Test func refusesPeerStateForAnotherPeerThanTheDaemon() {
        #expect(throws: DataFrame.Failure.badFrame) { try DataFrame.decode(Data([2]) + Data(repeating: 1, count: 16) + Data([1])) }
    }

    @Test func refusesBadAndLargeFrames() {
        #expect(throws: DataFrame.Failure.badFrame) { try DataFrame.decode(Data([1, 2, 3])) }
        #expect(throws: DataFrame.Failure.badFrame) { try DataFrame.decode(Data([3]) + Data(repeating: 0, count: 16)) }
        #expect(throws: DataFrame.Failure.tooLarge) { try DataFrame.encode(body: Data(count: DataFrame.maxFrame)) }
    }
}

struct AppMessageTests {
    @Test func replyIsBoundToNoticeAndStateAndSanitized() throws {
        let json = try AppRequest.reply(notice: "n1", state: "waiting_input", text: "yes\nplease\r").json(id: 4)
        let object = try JSONSerialization.jsonObject(with: json) as? [String: AnyHashable]
        #expect(object == ["id": 4, "op": "reply", "notice": "n1", "state": "waiting_input", "text": "yesplease"])
    }

    @Test func snoozeAndApnsShapes() throws {
        let snooze = try JSONSerialization.jsonObject(with: AppRequest.snooze(notice: "n", minutes: 15).json(id: 1)) as? [String: AnyHashable]
        #expect(snooze == ["id": 1, "op": "snooze", "notice": "n", "minutes": 15])
        let apns = try JSONSerialization.jsonObject(with: AppRequest.apns(token: "ab").json(id: 2)) as? [String: AnyHashable]
        #expect(apns == ["id": 2, "op": "apns", "token": "ab"])
    }

    @Test func decodesNoticesWithNumericIdsAndMissingText() throws {
        let data = Data("{\"op\":\"notices\",\"items\":[{\"id\":12,\"agent\":\"claude\",\"project\":\"p\",\"state\":\"waiting\",\"created_ms\":1000,\"text\":\"\"}]}".utf8)
        let message = try IncomingMessage.decode(data)
        let notice = try #require(message.items?.first)
        #expect(message.op == "notices")
        #expect(notice.id == "12")
        #expect(notice.text == nil)
        #expect(notice.created == Date(timeIntervalSince1970: 1))
    }

    @Test func decodesErrorsAndApproval() throws {
        let stale = try IncomingMessage.decode(Data("{\"id\":3,\"ok\":false,\"error\":\"stale\"}".utf8))
        #expect(stale.id == 3 && stale.ok == false && stale.error == "stale")
        let paired = try IncomingMessage.decode(Data("{\"op\":\"paired\",\"push_key\":\"AQ\"}".utf8))
        #expect(paired.pushKey == "AQ")
    }
}
