import SwiftUI

/// Find in the chat: a search field with the match count and Previous/Next.
/// Return goes to the next older match, like reading up from the newest.
struct ChatFindBar: View {
    @Binding var query: String
    let label: String
    let hasMatches: Bool
    let previous: () -> Void
    let next: () -> Void
    let close: () -> Void
    @FocusState private var focused: Bool

    var body: some View {
        HStack(spacing: 6) {
            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass")
                    .foregroundStyle(Theme.textSecondary)
                    .accessibilityHidden(true)
                TextField("Find in chat", text: $query)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .submitLabel(.search)
                    .focused($focused)
                    .onSubmit {
                        previous()
                        focused = true
                    }
                if !label.isEmpty {
                    Text(label)
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(Theme.textSecondary)
                        .lineLimit(1)
                        .accessibilityLabel(label)
                }
            }
            .padding(.horizontal, 10)
            .frame(minHeight: 36)
            .background(Theme.surfaceSecondary, in: RoundedRectangle(cornerRadius: Theme.Radius.small, style: .continuous))

            Button(action: previous) {
                Image(systemName: "chevron.up")
                    .frame(minWidth: Theme.tapTarget, minHeight: Theme.tapTarget)
            }
            .disabled(!hasMatches)
            .accessibilityLabel("Previous match")
            .accessibilityHint("Goes to the older match.")
            Button(action: next) {
                Image(systemName: "chevron.down")
                    .frame(minWidth: Theme.tapTarget, minHeight: Theme.tapTarget)
            }
            .disabled(!hasMatches)
            .accessibilityLabel("Next match")
            .accessibilityHint("Goes to the newer match.")
            Button("Done", action: close)
                .font(.body.weight(.semibold))
                .frame(minHeight: Theme.tapTarget)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 4)
        .background(.bar)
        .onAppear { focused = true }
    }
}
