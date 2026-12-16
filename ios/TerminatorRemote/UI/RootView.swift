import SwiftUI

struct RootView: View {
    @EnvironmentObject private var client: RemoteClient

    var body: some View {
        Group {
            if client.pairing == nil {
                PairView()
            } else if let block = client.pairing?.blocked {
                BlockedView(block: block)
            } else {
                NoticesView()
            }
        }
        .animation(.default, value: client.pairing == nil)
    }
}
