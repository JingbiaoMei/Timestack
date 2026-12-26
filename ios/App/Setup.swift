import PhotosUI
import SwiftUI
import UIKit
import UniformTypeIdentifiers
import TimestackKit

struct Setup: View {
    let flow: Workshop
    @AppStorage("automatic") private var automatic = true
    @State private var choices: Choices
    @State private var step = 0
    @State private var selection: Selection?
    @State private var excluded = Set<String>()
    @State private var picking = false
    @State private var files = false
    @State private var directory = false
    @State private var importing = false

    init(flow: Workshop, make: Make) {
        self.flow = flow
        _choices = State(initialValue: flow.library.preferences.choices(make))
    }

    private var count: Int { (selection?.photos.count ?? 0) - excluded.count }
    private var tooMany: Bool { step > 0 && choices.mode == .median && count > Choices.maxMedian }
    private var title: String {
        if step == 0 { return word("new_" + choices.make.key) }
        if step == 1 { return word(choices.picture ? "what_to_make" : "style") }
        return word(choices.picture ? "step_save" : "step_video")
    }
    private var next: String {
        if tooMany { return word("up_to_photos_for_this", Choices.maxMedian) }
        if step != 2 { return word("next") }
        switch choices.make {
        case .both: return word("make_both")
        case .stack: return countWord("stack_photos", count)
        case .timeLapse: return word("make_time_lapse")
        }
    }

    var body: some View {
        // Keep the entire scroll viewport above the controls, even when Next wraps.
        VStack(spacing: 0) {
            Group {
                switch step {
                case 0: photos
                case 1: modes
                default: save
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .clipped()
            VStack(spacing: 10) {
                ProgressView(value: Double(step + 1), total: 3)
                    .accessibilityIdentifier("steps")
                    .accessibilityLabel(word(["step_photos", choices.picture ? "step_stack" : "step_style",
                                              choices.picture ? "step_save" : "step_video"][step]))
                Button { advance() } label: { Text(next).frame(maxWidth: .infinity) }
                    .buttonStyle(.borderedProminent).controlSize(.large)
                    .disabled(importing || count < 2 || tooMany).accessibilityIdentifier(step == 2 ? "make" : "advance")
            }
            .padding().background(.bar)
        }
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(.inline)
        .navigationBarBackButtonHidden(step > 0 || importing)
        .toolbar {
            if step > 0 {
                ToolbarItem(placement: .topBarLeading) {
                    Button { step -= 1 } label: { Label(word("back"), systemImage: "chevron.left") }
                }
            }
        }
        .sheet(isPresented: $picking) {
            PhotoPicker { results in
                picking = false
                guard !results.isEmpty else { return }
                load { try await Selection.photos(results, into: $0) }
            }
        }
        .fileImporter(isPresented: $files, allowedContentTypes: directory ? [.folder] : [.jpeg, .heic, .heif],
                      allowsMultipleSelection: !directory) { result in
            do {
                let urls = try result.get()
                guard !urls.isEmpty else { return }
                load { try await Selection.files(urls, directory: directory, into: $0) }
            } catch { flow.message = explain(error) }
        }
        .onDisappear {
            if flow.running == nil && !picking && !files && !importing && flow.path.isEmpty {
                try? FileManager.default.removeItem(at: flow.library.incoming)
            }
        }
    }

    private func advance() {
        guard step == 2, var batch = selection else { step += 1; return }
        batch.photos.removeAll { excluded.contains($0.id) }
        do { flow.start(try flow.library.prepare(batch, choices: choices)) }
        catch { flow.message = explain(error); flow.refresh() }
    }

    private func load(_ operation: @escaping @MainActor (URL) async throws -> Selection) {
        importing = true
        Task {
            defer { importing = false }
            let folder = flow.library.incoming.appendingPathComponent(UUID().uuidString)
            do {
                let batch = try await operation(folder)
                guard !batch.photos.isEmpty else {
                    try? FileManager.default.removeItem(at: folder)
                    flow.message = word("empty")
                    return
                }
                if let selection { try? FileManager.default.removeItem(at: selection.folder) }
                selection = batch
                excluded = []
            } catch {
                try? FileManager.default.removeItem(at: folder)
                flow.message = explain(error)
            }
        }
    }

    private var photos: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                Text(word("choose_photos")).font(.title2.bold())
                Text(word("sequence")).foregroundStyle(.secondary)
                if importing { ProgressView() }
                else if selection != nil {
                    Menu(word("choose_again")) { sources }
                } else {
                    VStack(alignment: .leading) { sources }.buttonStyle(.bordered).controlSize(.large)
                }
                if let batch = selection {
                    selectionInfo(batch)
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 84), spacing: 6)], spacing: 6) {
                        ForEach(batch.photos) { photo in
                            let left = excluded.contains(photo.id)
                            Button {
                                if left { excluded.remove(photo.id) } else { excluded.insert(photo.id) }
                            } label: {
                                Thumbnail(url: batch.url(photo)).aspectRatio(1, contentMode: .fit)
                                    .opacity(left ? 0.3 : 1)
                                    .overlay(alignment: .bottomTrailing) {
                                        Image(systemName: left ? "minus.circle.fill" : "checkmark.circle.fill")
                                            .symbolRenderingMode(.palette).foregroundStyle(.white, left ? Color.gray : Color.accentColor)
                                            .padding(5)
                                    }
                            }
                            .accessibilityLabel(photo.name)
                            .accessibilityValue(word(left ? "left_out_mark" : "chosen"))
                            .accessibilityHint(word(left ? "keep_this_photo" : "leave_this_photo_out"))
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading).padding()
        }
    }

    @ViewBuilder private var sources: some View {
        Button { picking = true } label: { Label(word("photos_app"), systemImage: "photo.on.rectangle") }
        Button { directory = false; files = true } label: { Label(word("files"), systemImage: "doc.on.doc") }
        Button { directory = true; files = true } label: { Label(word("a_folder"), systemImage: "folder") }
        #if DEBUG
        if ProcessInfo.processInfo.arguments.contains("-Samples") {
            Button(word("photos_app") + " · 12") { load { try Examples.make(in: $0) } }.accessibilityIdentifier("sample")
        }
        #endif
    }

    @ViewBuilder private func selectionInfo(_ batch: Selection) -> some View {
        let bytes = batch.photos.reduce(Int64(0)) { $0 + (excluded.contains($1.id) ? 0 : $1.bytes) }
        Text(countWord("photos", count) + " · " + ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file))
            .font(.headline)
            .accessibilityIdentifier(flow.thumbnailsReady ? "photos-ready" : "loading")
        if let first = batch.photos.first, let last = batch.photos.last {
            Text(word("first_to_last", first.name, last.name)).font(.caption)
        }
        if count < 2 { Text(word("keep_at_least_2")).foregroundStyle(.red) }
        if batch.ignored > 0 { Text(word("ignored", batch.ignored)) }
        if excluded.isEmpty { Text(word("tap_to_leave_out")).font(.footnote).foregroundStyle(.secondary) }
        else {
            Text(countWord("left_out", excluded.count))
            Button(word("keep_all")) { excluded.removeAll() }
        }
    }

    private var modes: some View {
        List {
            ForEach(choices.make.modes, id: \.self) { mode in
                let selected = mode == choices.mode
                let key = choices.picture ? mode.titleKey : mode.styleKey
                let detail = choices.picture ? mode.titleKey : mode == .comet ? "style_comet" : mode.styleKey
                Section {
                    Button { choices.mode = mode } label: {
                        HStack(alignment: .top) {
                            Illustrated(title: word(key), detail: word(detail + "_text", Choices.maxMedian),
                                        mode: mode)
                            Spacer(minLength: 0)
                            if selected { Image(systemName: "checkmark.circle.fill").foregroundStyle(Color.accentColor) }
                        }.contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityElement(children: .combine)
                    .accessibilityAddTraits(selected ? .isSelected : [])
                    .accessibilityIdentifier("mode-" + mode.rawValue)
                    if selected && choices.canLineUp {
                        Toggle(word("line_up"), isOn: $choices.lineUp)
                        Text(word("line_up_text")).font(.footnote).foregroundStyle(.secondary)
                    }
                    if selected && mode == .comet {
                        Text(countWord("trails_fade_over", choices.length))
                        Slider(value: Binding(get: { Double(choices.length) }, set: { choices.length = Int($0) }),
                               in: 5...200, step: 1) { Text(word("kind_comet")) }
                        Text(countWord("longer_trails", count)).font(.footnote)
                    }
                    if selected && tooMany { Text(countWord("median_too_many", count)).foregroundStyle(.red) }
                }
            }
        }
    }

    private var save: some View {
        Form {
            if choices.picture {
                Section(word("save_as")) {
                    Picker(word("picture"), selection: $choices.tiff) {
                        Text(word("jpeg")).tag(false)
                        Text(word("tiff")).tag(true).accessibilityIdentifier("tiff")
                    }
                    .pickerStyle(.inline).labelsHidden()
                    if choices.tiff && (choices.mode == .mean || choices.mode == .median) {
                        Text(word("best_for_average")).font(.subheadline.bold())
                    }
                    Text(word(choices.tiff ? "tiff_text" : "jpeg_text")).font(.footnote)
                }
            }
            if choices.video {
                Section(word("video")) {
                    if choices.make == .both {
                        if choices.mode == .median {
                            Text(word("plain_time_lapse"))
                            Text(word("plain_only")).font(.footnote)
                        }
                        else {
                            Picker(word("style"), selection: $choices.plain) {
                                Text(word("plain_time_lapse")).tag(true)
                                Text(word(choices.mode.styleKey)).tag(false)
                            }
                        }
                    }
                    Picker(word("size"), selection: $choices.side) {
                        Text(word("size_4k")).tag(2160)
                        Text(word("size_hd")).tag(1080)
                    }
                    Picker(word("frames_per_second"), selection: $choices.fps) {
                        ForEach(Choices.rates, id: \.self) { Text(word("fps", $0)).tag($0) }
                    }
                }
            }
            Section(choices.title) {
                Text(choices.summary(count))
                Text(word(automatic ? "automatic_results" : "local_results")).font(.footnote)
                Text(word("stay_open")).font(.footnote)
            }
        }
    }
}

private struct PhotoPicker: UIViewControllerRepresentable {
    let complete: @MainActor ([PHPickerResult]) -> Void
    func makeCoordinator() -> Coordinator { Coordinator(complete: complete) }
    func makeUIViewController(context: Context) -> PHPickerViewController {
        var config = PHPickerConfiguration()
        config.filter = .images
        config.selectionLimit = 0
        config.preferredAssetRepresentationMode = .current
        let picker = PHPickerViewController(configuration: config)
        picker.delegate = context.coordinator
        return picker
    }
    func updateUIViewController(_ controller: PHPickerViewController, context: Context) {}

    @MainActor final class Coordinator: NSObject, PHPickerViewControllerDelegate {
        let complete: @MainActor ([PHPickerResult]) -> Void
        init(complete: @escaping @MainActor ([PHPickerResult]) -> Void) { self.complete = complete }
        func picker(_ picker: PHPickerViewController, didFinishPicking results: [PHPickerResult]) { complete(results) }
    }
}

#if DEBUG
@MainActor
private enum Examples {
    static func make(in folder: URL) throws -> Selection {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let renderer = UIGraphicsImageRenderer(size: CGSize(width: 720, height: 480), format: format)
        var batch = try Selection(folder: folder)
        for i in 0..<12 {
            let bytes = renderer.jpegData(withCompressionQuality: 0.95) { context in
                let c = context.cgContext
                c.setFillColor(UIColor(red: 0.03, green: 0.05, blue: 0.18, alpha: 1).cgColor)
                c.fill(CGRect(x: 0, y: 0, width: 720, height: 480))
                for star in 0..<260 {
                    let x = Double((star*73) % 720), y = Double((star*star*31) % 350)
                    c.setFillColor((star % 3 == 0 ? UIColor.systemYellow : UIColor.white).cgColor)
                    c.fillEllipse(in: CGRect(x: x + Double(i) * y / 420, y: y, width: 3, height: 3))
                }
                c.setFillColor(UIColor.systemIndigo.cgColor)
                for x in stride(from: 0, to: 720, by: 22) {
                    c.fill(CGRect(x: x, y: 320 + (x*17)%90, width: 20, height: 180))
                }
                c.setFillColor(UIColor.orange.cgColor)
                c.fillEllipse(in: CGRect(x: 50 + 50*i, y: 408, width: 54, height: 10))
            }
            let file = folder.appendingPathComponent(String(format: "Night_%02d.jpg", i))
            try bytes.write(to: file)
            try batch.copy(file)
            try FileManager.default.removeItem(at: file)
        }
        batch.sort()
        return batch
    }
}
#endif
