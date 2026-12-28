import SwiftUI
import UIKit
import TimestackKit

enum Screen: Hashable {
    case setup(Make), working, result(UUID), settings, licences
}

@MainActor @Observable
final class Workshop {
    let library: Library
    let photos: PhotoSaver
    let time = BackgroundTime()
    var path: [Screen] = []
    var entries: [Entry] = []
    var pending: Plan?
    var running: Plan?
    var control: Control?
    var progress: Update?
    var preview: UIImage?
    var message: String?
    #if DEBUG
    var loadingThumbnails = 0
    var thumbnailsReady: Bool { loadingThumbnails == 0 }
    #else
    var thumbnailsReady: Bool { true }
    #endif

    init() {
        #if DEBUG
        if ProcessInfo.processInfo.arguments.contains("-Samples") {
            library = Library(root: URL.applicationSupportDirectory.appendingPathComponent("Examples"))
            if ProcessInfo.processInfo.arguments.contains("-Fresh") {
                try? FileManager.default.removeItem(at: library.root)
            }
        } else { library = .local }
        #else
        library = .local
        #endif
        photos = PhotoSaver(library: library)
        do { try library.setUp() } catch { message = explain(error) }
        refresh()
    }

    func refresh() {
        entries = library.history()
        pending = library.unfinished
    }

    func savePending() {
        guard UIApplication.shared.applicationState == .active else { return }
        let results = entries
        Task { await photos.process(results, automatic: PhotoSaver.automatic) }
    }

    func discard() {
        do { try library.discard(); refresh() } catch { message = explain(error) }
    }

    func start(_ plan: Plan) {
        guard running == nil else { return }
        let ticket = Control()
        control = ticket
        pending = nil
        running = plan
        progress = nil
        preview = nil
        path = [.working]
        time.begin(ticket, title: plan.choices.title, subtitle: countWord("photos", plan.photos.count),
                   compares: plan.choices.mode == .median)
        Task {
            var success = false
            defer {
                time.end(success: success)
                running = nil
                control = nil
                preview = nil
                refresh()
                if success { savePending() }
            }
            do {
                let entry = try await library.run(plan, control: ticket) { [weak self] value in
                    Task { @MainActor in
                        guard let self, self.control === ticket else { return }
                        self.progress = value
                        if let data = value.preview { self.preview = UIImage(data: data) }
                        self.time.progress(value)
                    }
                    #if DEBUG
                    // Leave the first real preview visible long enough for an XCTest attachment.
                    if value.done == 1 && ProcessInfo.processInfo.arguments.contains("-Capture") {
                        Thread.sleep(forTimeInterval: 30)
                    }
                    #endif
                }
                success = true
                path = [.result(entry.id)]
            } catch {
                path = []
                if error as? Problem != .paused && error as? Problem != .stopped { message = explain(error) }
            }
        }
    }
}

@main
struct TimestackApp: App {
    @State private var flow = Workshop()
    @AppStorage("appearance") private var theme = "system"
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            NavigationStack(path: $flow.path) {
                Home()
                    .navigationDestination(for: Screen.self) { screen in
                        switch screen {
                        case .setup(let make): Setup(flow: flow, make: make)
                        case .working: Working()
                        case .result(let id):
                            if let entry = flow.entries.first(where: { $0.id == id }) {
                                ResultView(entry: entry)
                            }
                        case .settings: SettingsView()
                        case .licences: Licences()
                        }
                    }
            }
            .environment(flow)
            #if DEBUG
            .transformEnvironment(\.dynamicTypeSize) { size in
                if ProcessInfo.processInfo.arguments.contains("-Large") { size = .accessibility2 }
            }
            #endif
            .preferredColorScheme(theme == "light" ? .light : theme == "dark" ? .dark : nil)
            .onReceive(NotificationCenter.default.publisher(for: UIApplication.didReceiveMemoryWarningNotification)) { _ in
                flow.control?.memoryWarning()
            }
            .onChange(of: phase, initial: true) { _, value in
                if value == .active { flow.savePending() }
                if value == .background { flow.control?.checkpoint() }
            }
            .alert("Timestack", isPresented: Binding(get: { flow.message != nil },
                                                    set: { if !$0 { flow.message = nil } })) {
                Button(word("ok")) { flow.message = nil }
            } message: { Text(flow.message ?? "") }
        }
    }
}

struct Home: View {
    @Environment(Workshop.self) private var flow
    @State private var discard = false

    var body: some View {
        List {
            if let plan = flow.pending {
                Section(word("unfinished_" + plan.choices.make.key)) {
                    let photos = countWord("photos", plan.photos.count)
                    if !plan.choices.video, let done = flow.library.completedPhotos {
                        Text(word("unfinished_done", plan.choices.title, photos, done))
                    } else {
                        Text(word(plan.choices.video ? "unfinished_stopped_video" : "unfinished_stopped",
                                  plan.choices.title, photos))
                    }
                    Button(word(plan.choices.video ? "start_again" : "carry_on")) { flow.start(plan) }
                        .accessibilityIdentifier("resume")
                    Button(word("discard"), role: .destructive) { discard = true }
                }
            } else if let plan = flow.running {
                NavigationLink(value: Screen.working) {
                    VStack(alignment: .leading) {
                        Text(plan.choices.title)
                        ProgressView(value: flow.progress?.fraction ?? 0)
                    }
                }
            } else {
                Section {
                    ForEach(Make.allCases, id: \.self) { make in
                        NavigationLink(value: Screen.setup(make)) {
                            Illustrated(title: word("home_" + make.key), detail: word("home_" + make.key + "_text"),
                                        mode: make == .timeLapse ? .latest : .lighten, film: make != .stack)
                        }.accessibilityIdentifier("new-" + make.rawValue)
                    }
                }
            }
            Section(word("home_recent")) {
                if flow.entries.isEmpty { Text(word("home_empty")).foregroundStyle(.secondary) }
                ForEach(flow.entries) { entry in
                    NavigationLink(value: Screen.result(entry.id)) {
                        HStack {
                            Thumbnail(url: flow.library.folder(entry.id).appendingPathComponent("preview.jpg"))
                                .frame(width: 76, height: 64)
                            VStack(alignment: .leading, spacing: 4) {
                                Text(entry.choices.title).font(.headline)
                                Text(entry.choices.summary(entry.frames)).font(.subheadline)
                                Text(entry.date, style: .date).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                    }
                    .accessibilityIdentifier(flow.thumbnailsReady ? "recent" : "loading")
                }
            }
        }
        .navigationTitle("Timestack")
        .toolbar {
            NavigationLink(value: Screen.settings) { Label(word("settings"), systemImage: "gearshape") }
                .accessibilityIdentifier("settings")
        }
        .confirmationDialog(word("stop_text"), isPresented: $discard, titleVisibility: .visible) {
            Button(word("discard"), role: .destructive) { flow.discard() }
        }
    }
}

struct SettingsView: View {
    @AppStorage("automatic") private var automatic = true
    @AppStorage("appearance") private var theme = "system"
    var body: some View {
        Form {
            Section {
                Picker(word("appearance"), selection: $theme) {
                    ForEach(["system", "light", "dark"], id: \.self) { Text(word("theme_" + $0)).tag($0) }
                }
            } footer: { Text(word("theme_text")) }
            Section {
                Button(word("language")) {
                    if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
                }
            } footer: { Text(word("language_text")) }
            Section(word("where_saved")) {
                Toggle(word("automatic"), isOn: $automatic)
                    .accessibilityIdentifier("automatic")
                Text(word(automatic ? "automatic_results" : "local_results")).font(.footnote)
            }
            Section(word("privacy")) { Text(word("privacy_text")) }
            Section(word("about")) {
                Text(word("about_version", Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? ""))
                Text(word("about_source"))
                NavigationLink(word("licenses"), value: Screen.licences).accessibilityIdentifier("licences")
            }
        }
        .navigationTitle(word("settings"))
    }
}

struct Licences: View {
    var body: some View {
        ScrollView {
            if let file = Bundle.main.url(forResource: "licenses", withExtension: "txt"),
               let source = try? String(contentsOf: file, encoding: .utf8) {
                Text(verbatim: source).font(.footnote).textSelection(.enabled).padding()
                    .accessibilityIdentifier("notices")
            }
        }.navigationTitle(word("licenses")).navigationBarTitleDisplayMode(.inline)
    }
}
