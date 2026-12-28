#if os(iOS)
import Photos
import PhotosUI
import UniformTypeIdentifiers

public extension Selection {
    static func files(_ urls: [URL], directory: Bool, into folder: URL) async throws -> Selection {
        try await Task.detached(priority: .userInitiated) {
            var batch = try Selection(folder: folder)
            for url in urls {
                let access = url.startAccessingSecurityScopedResource()
                defer { if access { url.stopAccessingSecurityScopedResource() } }
                var error: NSError?
                var failure: Error?
                NSFileCoordinator().coordinate(readingItemAt: url, options: [], error: &error) { path in
                    do {
                        if directory {
                            let children = try FileManager.default.contentsOfDirectory(
                                at: path, includingPropertiesForKeys: [.isRegularFileKey], options: .skipsHiddenFiles)
                            for child in children where try child.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile == true {
                                if ["jpeg", "jpg", "heic", "heif"].contains(child.pathExtension.lowercased()) {
                                    try batch.copy(child)
                                } else { batch.ignored += 1 }
                            }
                        } else { try batch.copy(path) }
                    } catch { failure = error }
                }
                if let error { throw error }
                if let failure { throw failure }
            }
            batch.sort()
            return batch
        }.value
    }

    @MainActor
    static func photos(_ results: [PHPickerResult], into folder: URL) async throws -> Selection {
        var selection = try Selection(folder: folder)
        for (index, result) in results.enumerated() {
            let provider = result.itemProvider
            let types: [UTType] = [.heic, .heif, .jpeg]
            guard let type = types.first(where: { provider.hasItemConformingToTypeIdentifier($0.identifier) }) else {
                selection.ignored += 1
                continue
            }
            let name = provider.suggestedName ?? String(format: "IMG_%06d", index + 1)
            let previous = selection
            selection = try await withCheckedThrowingContinuation { continuation in
                // The URL expires as soon as the provider's callback returns.
                provider.loadFileRepresentation(forTypeIdentifier: type.identifier) { url, error in
                    do {
                        if let error { throw error }
                        guard let url else { throw Problem.unreadable }
                        var next = previous
                        try next.copy(url, name: name)
                        continuation.resume(returning: next)
                    } catch { continuation.resume(throwing: error) }
                }
            }
        }
        selection.sort()
        return selection
    }
}

public extension PhotoSaver {
    convenience init(library: Library) {
        self.init(library: library, destination: ApplePhotos())
    }

    nonisolated static var automatic: Bool {
        let defaults = UserDefaults.standard
        return defaults.object(forKey: "automatic") == nil || defaults.bool(forKey: "automatic")
    }
}

private struct ApplePhotos: PhotoDestination {
    func allowed() async -> Bool {
        let status = PHPhotoLibrary.authorizationStatus(for: .addOnly)
        if status != .notDetermined { return status == .authorized }
        return await PHPhotoLibrary.requestAuthorization(for: .addOnly) == .authorized
    }

    nonisolated func add(_ files: [URL]) async throws {
        try await PHPhotoLibrary.shared().performChanges {
            for url in files {
                let kind: PHAssetResourceType = url.pathExtension == "mp4" ? .video : .photo
                PHAssetCreationRequest.forAsset().addResource(with: kind, fileURL: url, options: nil)
            }
        }
    }
}
#endif
