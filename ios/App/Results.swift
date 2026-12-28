import AVKit
import SwiftUI
import UIKit
import TimestackKit

struct Working: View {
    @Environment(Workshop.self) private var flow
    @State private var stop = false

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            if let image = flow.preview {
                Zoom(image: image)
                    .accessibilityLabel(word(flow.running?.choices.picture == false ? "video_so_far" : "stack_so_far"))
                    .accessibilityIdentifier("preview")
            } else {
                ProgressView(word("reading_first_photos")).tint(.white).foregroundStyle(.white)
            }
        }
        .safeAreaInset(edge: .bottom) {
            VStack(spacing: 10) {
                if let update = flow.progress {
                    ProgressView(value: update.fraction).tint(.white)
                    if update.saving { Text(word("saving_result")) }
                    else if let fraction = update.comparing { Text(word("comparing_percent", Int(fraction*100))) }
                    else {
                        Text(word("notify_done_of", update.done, update.total)).monospacedDigit()
                        if let left = update.remaining, left > 1 { Text(word("about_left", duration(left))) }
                    }
                    if update.skipped > 0 { Text(countWord("skipped", update.skipped)) }
                }
                Text(word("stay_open")).font(.footnote).foregroundStyle(.white.opacity(0.8))
                Button(word("cancel"), role: .destructive) { stop = true }
                    .buttonStyle(.bordered).accessibilityIdentifier("stop")
            }.foregroundStyle(.white).padding().background(.black)
        }
        .navigationTitle(flow.running?.choices.title ?? "")
        .navigationBarTitleDisplayMode(.inline)
        .environment(\.colorScheme, .dark)
        .toolbarColorScheme(.dark, for: .navigationBar)
        .confirmationDialog(word(flow.running?.choices.picture == false ? "stop_time_lapse" : "stop_stacking"),
                            isPresented: $stop, titleVisibility: .visible) {
            Button(word("stop"), role: .destructive) { flow.control?.cancel() }
            Button(word("keep_going"), role: .cancel) {}
        } message: { Text(word("stop_text")) }
    }
}

struct ResultView: View {
    let entry: Entry
    @Environment(Workshop.self) private var flow
    @State private var hidden = false
    @State private var exporting = false
    @State private var playing = false
    @State private var details = false
    @State private var deleting = false
    @State private var denied = false
    private var photoState: PhotoState { flow.photos.state(entry) }
    @State private var preview: UIImage?
    private var folder: URL { flow.library.folder(entry.id) }
    private var urls: [URL] { entry.files(in: flow.library) }

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            if let preview {
                Zoom(image: preview, source: entry.picture == nil ? nil : TileSource(size: entry.size, folder: folder),
                     orientation: entry.orientation) { withAnimation { hidden.toggle() } }
                    .accessibilityIdentifier("result")
            }
            if entry.picture == nil && !hidden {
                Button { playing = true } label: {
                    Image(systemName: "play.circle.fill").font(.system(size: 66)).foregroundStyle(.white)
                }.accessibilityLabel(word("play")).accessibilityIdentifier("play")
            }
        }
        .task {
            preview = UIImage(contentsOfFile: folder.appendingPathComponent("preview.jpg").path)
            if preview == nil { flow.message = word("cannot_show") }
        }
        .onChange(of: photoState, initial: true) {
            if photoState == .denied { denied = flow.photos.takeDenial(entry) }
            else { denied = false }
        }
        .navigationTitle(entry.choices.title)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(hidden ? .hidden : .visible, for: .navigationBar)
        .toolbarColorScheme(.dark, for: .navigationBar)
        .toolbar {
            if !hidden {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { details = true } label: { Label(word("about"), systemImage: "info.circle") }
                        .accessibilityIdentifier("details")
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button(role: .destructive) { deleting = true } label: { Label(word("delete"), systemImage: "trash") }
                        .accessibilityIdentifier("delete")
                        .disabled(flow.photos.busy(entry))
                        .confirmationDialog(word("delete_copy"), isPresented: $deleting, titleVisibility: .visible) {
                            Button(word("delete"), role: .destructive) {
                                do {
                                    try flow.library.remove(entry)
                                    flow.refresh()
                                    flow.path = []
                                } catch { flow.message = explain(error) }
                            }
                        }
                }
            }
        }
        .safeAreaInset(edge: .bottom) {
            if !hidden {
                VStack(spacing: 12) {
                    Text(entry.choices.summary(entry.frames)).font(.subheadline).foregroundStyle(.white)
                    if denied || photoState == .failed {
                        Text(word("kept_here")).font(.footnote).foregroundStyle(.white)
                    } else if photoState == .sending {
                        Text(word("check_photos")).font(.footnote).foregroundStyle(.white)
                    }
                    if entry.videoError != nil || entry.videoSize != entry.requestedSize || !entry.skipped.isEmpty || !entry.blurred.isEmpty {
                        Button { details = true } label: {
                            Label(entry.skipped.isEmpty ? word("about") : countWord("photos_skipped", entry.skipped.count),
                                  systemImage: "exclamationmark.triangle")
                        }.foregroundStyle(.orange)
                    }
                    actions
                }.padding().background(.black)
            }
        }
        .environment(\.colorScheme, .dark)
        .sheet(isPresented: $exporting) { ExportPicker(files: urls) }
        .sheet(isPresented: $details) { Details(entry: entry) }
        .sheet(isPresented: $playing) {
            if let movie = entry.movie { Player(url: folder.appendingPathComponent(movie)) }
        }
    }

    private var actions: some View {
        HStack(spacing: 30) {
            if entry.picture != nil, entry.movie != nil {
                Button { playing = true } label: { Label(word("play"), systemImage: "play.fill").foregroundStyle(.white) }
                    .accessibilityIdentifier("play")
            }
            Menu {
                if photoState == .saved {
                    Label(word("saved"), systemImage: "checkmark")
                } else if photoState != .sending {
                    Button(word("save_photos")) {
                        Task {
                            do { try await flow.photos.save(entry) }
                            catch { flow.message = explain(error) }
                        }
                    }
                    .disabled(photoState == .pending)
                }
                Button(word("save_files")) { exporting = true }
            } label: { Label(word("step_save"), systemImage: "square.and.arrow.down").foregroundStyle(.white) }
            .accessibilityIdentifier("export")
            if let first = urls.first, urls.count == 1 {
                ShareLink(item: first) { Label(word("share"), systemImage: "square.and.arrow.up").foregroundStyle(.white) }
            } else {
                Menu {
                    ForEach(urls, id: \.self) { url in ShareLink(item: url) { Text(url.lastPathComponent) } }
                } label: { Label(word("share"), systemImage: "square.and.arrow.up").foregroundStyle(.white) }
            }
        }
        .buttonStyle(.bordered).labelStyle(.iconOnly).controlSize(.large)
    }
}

private struct ExportPicker: UIViewControllerRepresentable {
    let files: [URL]
    func makeUIViewController(context: Context) -> UIDocumentPickerViewController {
        UIDocumentPickerViewController(forExporting: files, asCopy: true)
    }
    func updateUIViewController(_ controller: UIDocumentPickerViewController, context: Context) {}
}

private struct Player: View {
    @State private var player: AVPlayer
    @Environment(\.dismiss) private var dismiss
    init(url: URL) { _player = State(initialValue: AVPlayer(url: url)) }

    var body: some View {
        NavigationStack {
            VideoPlayer(player: player)
                .onAppear { player.play() }.onDisappear { player.pause() }
                .toolbar { Button(word("close")) { dismiss() }.accessibilityIdentifier("close-player") }
        }
    }
}

private struct Details: View {
    let entry: Entry
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        NavigationStack {
            List {
                Section(entry.choices.title) {
                    Text(entry.choices.summary(entry.frames))
                    if entry.choices.mode == .comet { Text(countWord("trails_fade_over", entry.choices.length)) }
                    if entry.choices.aligned { Text(word("line_up")) }
                    Text(word("made_in", duration(entry.seconds)))
                    if let picture = entry.picture {
                        Text(picture).accessibilityIdentifier("picture-name")
                        Text(verbatim: "\(entry.size.width) × \(entry.size.height)")
                    }
                    if let movie = entry.movie { Text(movie).accessibilityIdentifier("movie-name") }
                    if let requested = entry.requestedSize {
                        let rate = entry.choices.fps
                        if let error = entry.videoError {
                            Text(word("no_video", error.isEmpty ? word("cannot_encode", requested.width, requested.height, rate) : error))
                        } else if let size = entry.videoSize, requested != size {
                            Text(word("video_smaller", size.width, size.height, requested.width, requested.height, rate))
                        }
                    }
                }
                if !entry.blurred.isEmpty { Text(word("blurred_photos", entry.blurred.joined(separator: ", "))) }
                if !entry.skipped.isEmpty {
                    Section(countWord("photos_skipped", entry.skipped.count)) {
                        ForEach(entry.skipped, id: \.index) { file in
                            VStack(alignment: .leading) {
                                Text(file.name)
                                Text(reason(file.reason)).foregroundStyle(.secondary)
                            }
                        }
                    }
                }
            }
            .toolbar { Button(word("close")) { dismiss() }.accessibilityIdentifier("close-details") }
        }
    }
}
