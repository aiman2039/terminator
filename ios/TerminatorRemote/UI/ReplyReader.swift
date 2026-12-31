import SwiftUI

struct ReplySnapshot: Identifiable {
    let id = UUID()
    let replies: [String]

    init(turns: [ChatTurn], running: Bool) {
        let end = running ? (turns.lastIndex { $0.role == "user" } ?? 0) : turns.count
        replies = turns[..<end].compactMap { turn in
            guard turn.role == "assistant", let text = turn.text,
                  !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return nil }
            return text
        }
    }
}

struct ReplyReader: View {
    let snapshot: ReplySnapshot
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    @AppStorage("replyReaderSpeed") private var speed = false
    @AppStorage("replyReaderWPM") private var wpm = 300.0
    @State private var index: Int
    @State private var words: [Substring] = []
    @State private var position = 0
    @State private var playing = false

    init(snapshot: ReplySnapshot) {
        self.snapshot = snapshot
        _index = State(initialValue: max(0, snapshot.replies.count - 1))
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 16) {
                if snapshot.replies.isEmpty {
                    ContentUnavailableView("No completed replies yet", systemImage: "book")
                } else {
                    HStack {
                        Button("Previous") { index -= 1 }.disabled(index == 0)
                        Spacer()
                        Text("\(index + 1) of \(snapshot.replies.count)").foregroundStyle(.secondary)
                        Spacer()
                        Button("Next") { index += 1 }.disabled(index + 1 >= snapshot.replies.count)
                    }
                    Picker("Reading mode", selection: $speed) {
                        Text("Full text").tag(false)
                        Text("Speed").tag(true)
                    }.pickerStyle(.segmented)
                    if speed {
                        playback
                    } else {
                        ScrollView {
                            Text(verbatim: snapshot.replies[index])
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .textSelection(.enabled)
                        }.id(index)
                    }
                }
            }
            .padding()
            .navigationTitle("Reader")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { Button("Done") { dismiss() } }
            .onChange(of: index, initial: true) { _, value in
                playing = false
                position = 0
                if snapshot.replies.indices.contains(value) {
                    words = snapshot.replies[value].split(whereSeparator: { $0.isWhitespace })
                }
            }
            .onChange(of: phase) { _, value in if value != .active { playing = false } }
            .onChange(of: speed) { _, _ in playing = false }
        }
    }

    private var playback: some View {
        VStack(spacing: 18) {
            Spacer()
            if words.indices.contains(position) {
                Text(verbatim: String(words[position]))
                    .font(.largeTitle.bold()).minimumScaleFactor(0.4).lineLimit(2)
                Text("Word \(position + 1) of \(words.count)").foregroundStyle(.secondary)
            }
            Spacer()
            HStack {
                Button("Rewind 10 words") { position = max(0, position - 10) }
                Button(playing ? "Pause" : "Play") {
                    if !playing && position + 1 >= words.count { position = 0 }
                    playing.toggle()
                }.buttonStyle(.borderedProminent)
            }
            Text("\(Int(wpm)) WPM").monospacedDigit()
            Slider(value: $wpm, in: 100...900, step: 25).accessibilityLabel("Words per minute")
        }
        .task(id: playing) {
            while playing && !Task.isCancelled {
                do { try await Task.sleep(for: .seconds(60.0 / wpm)) } catch { return }
                guard playing, !Task.isCancelled else { return }
                guard position + 1 < words.count else { playing = false; return }
                position += 1
            }
        }
    }
}
