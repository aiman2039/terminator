import SwiftUI

struct RootView: View {
    @EnvironmentObject private var client: RemoteClient

    var body: some View {
        Group {
            if client.pairing == nil {
                PairView()
            } else {
                NoticesView()
            }
        }
        .animation(.default, value: client.pairing == nil)
    }
}
