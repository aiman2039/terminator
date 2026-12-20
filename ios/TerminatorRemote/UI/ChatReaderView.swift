import SwiftUI

/// Reader for an agent session: the chat transcript as clean, scrolling,
/// searchable text. It keeps full history even when the terminal app uses
/// the alternate screen.
struct ChatReaderView: View {
    @ObservedObject var model: ChatModel
    let project: String
    let room: String
    @Binding var style: ReaderStyle
    let controller: ReaderController

    var body: some View {
        TerminalReaderView(
            content: ReaderContent(text: ChatReaderText.text(model.store.visible(showThinking: false))),
            project: project,
            room: room,
            ended: model.store.ended,
            markdown: true,
            style: $style,
            controller: controller
        )
    }
}
