import AVFoundation
import Foundation
import Speech

/// On-device speech-to-text for the chat composer. Audio stays in memory and
/// is never sent to a server; the transcript only updates the draft, never
/// pastes or presses Enter.
@MainActor
final class DictationController: NSObject, ObservableObject {
    @Published private(set) var listening = false
    @Published private(set) var transcript = ""
    @Published var error: String?

    private var engine: AVAudioEngine?
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var task: SFSpeechRecognitionTask?
    private var timeoutTask: Task<Void, Never>?
    /// Bumped by start and stop; results of an older recognition are dropped.
    private var generation = 0

    func start() async {
        guard !listening else { return }
        error = nil
        transcript = ""
        let speech = await Self.requestSpeechAuthorization()
        guard speech == .authorized else {
            error = "Allow speech recognition in Settings to use dictation."
            return
        }
        let microphone = await Self.requestMicrophoneAccess()
        guard microphone else {
            error = "Allow microphone access in Settings to use dictation."
            return
        }
        guard let recognizer = SFSpeechRecognizer(locale: Locale.current),
              recognizer.supportsOnDeviceRecognition
        else {
            error = "On-device dictation is not available on this iPhone."
            return
        }
        let request = SFSpeechAudioBufferRecognitionRequest()
        request.shouldReportPartialResults = true
        request.requiresOnDeviceRecognition = true
        request.taskHint = .dictation
        let engine = AVAudioEngine()
        do {
            let session = AVAudioSession.sharedInstance()
            try session.setCategory(.record, mode: .measurement, options: [.duckOthers])
            try session.setActive(true)
            let input = engine.inputNode
            let format = input.outputFormat(forBus: 0)
            guard format.sampleRate > 0 else {
                throw NSError(domain: "Dictation", code: 1, userInfo: [NSLocalizedDescriptionKey: "No microphone input is available."])
            }
            input.removeTap(onBus: 0)
            input.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in
                request.append(buffer)
            }
            engine.prepare()
            try engine.start()
        } catch {
            try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
            self.error = error.localizedDescription
            return
        }
        self.engine = engine
        self.request = request
        listening = true
        generation &+= 1
        let current = generation
        task = recognizer.recognitionTask(with: request) { [weak self] result, error in
            Task { @MainActor [weak self] in
                guard let self, self.generation == current else { return }
                if let result {
                    // The final text is published before listening ends.
                    self.transcript = result.bestTranscription.formattedString
                    if result.isFinal { self.stop() }
                } else if error != nil, self.listening {
                    self.error = "Dictation stopped."
                    self.stop()
                }
            }
        }
        timeoutTask = Task { [weak self] in
            try? await Task.sleep(for: .seconds(120))
            guard !Task.isCancelled else { return }
            await MainActor.run { self?.stop() }
        }
    }

    func stop() {
        generation &+= 1
        timeoutTask?.cancel()
        timeoutTask = nil
        if let engine {
            engine.stop()
            engine.inputNode.removeTap(onBus: 0)
        }
        request?.endAudio()
        task?.cancel()
        engine = nil
        request = nil
        task = nil
        if listening {
            listening = false
            try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        }
    }

    private static func requestSpeechAuthorization() async -> SFSpeechRecognizerAuthorizationStatus {
        await withCheckedContinuation { continuation in
            SFSpeechRecognizer.requestAuthorization { status in
                continuation.resume(returning: status)
            }
        }
    }

    private static func requestMicrophoneAccess() async -> Bool {
        await withCheckedContinuation { continuation in
            AVAudioApplication.requestRecordPermission { granted in
                continuation.resume(returning: granted)
            }
        }
    }
}

/// Which draft edits came from dictation: typing takes over from it, and
/// results after a stop never refill the draft.
struct DictationDraft {
    private(set) var active = false
    private var base = ""
    private var lastSet: String?

    mutating func begin(draft: String) {
        active = true
        base = draft
        lastSet = draft
    }

    mutating func end() {
        active = false
        lastSet = nil
    }

    /// The draft for a new transcript, or nil once dictation no longer owns it.
    mutating func apply(_ transcript: String) -> String? {
        guard active else { return nil }
        let merged = DictationText.merge(base: base, transcript: transcript)
        lastSet = merged
        return merged
    }

    /// True when the draft changed by the user's hand while dictating.
    func isUserEdit(_ draft: String) -> Bool {
        active && draft != lastSet
    }
}

/// Cleans dictation into one composer line and merges it with the draft that
/// existed when recording started.
enum DictationText {
    static func clean(_ raw: String) -> String {
        var out = ""
        out.reserveCapacity(raw.count)
        for scalar in raw.unicodeScalars {
            if scalar == "\n" || scalar == "\r" || scalar == "\t" {
                out.append(" ")
            } else if !CharacterSet.controlCharacters.contains(scalar) {
                out.unicodeScalars.append(scalar)
            }
        }
        return out
    }

    static func merge(base: String, transcript: String) -> String {
        let clean = clean(transcript)
        guard !clean.isEmpty else { return base }
        if base.isEmpty { return clean }
        let separator = base.last?.isWhitespace == true ? "" : " "
        return base + separator + clean
    }
}
