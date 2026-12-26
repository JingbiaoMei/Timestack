#if os(iOS)
@preconcurrency import BackgroundTasks
import UIKit

@MainActor
public final class BackgroundTime {
    private var ordinary = UIBackgroundTaskIdentifier.invalid
    private var continued: BGTask?
    private var current: Control?
    private var identifier: String?
    private var comparing = false

    public init() {}

    public func begin(_ control: Control, title: String, subtitle: String, compares: Bool) {
        current = control
        comparing = compares
        UIApplication.shared.isIdleTimerDisabled = true
        ordinary = UIApplication.shared.beginBackgroundTask(withName: "Timestack") { [weak self] in
            guard let self, self.current === control else { return }
            if self.continued == nil { control.pause() }
            self.endOrdinary()
        }
        if #available(iOS 26, *) {
            let id = (Bundle.main.bundleIdentifier ?? "") + ".stack." + UUID().uuidString
            let scheduler = BGTaskScheduler.shared
            let registered = scheduler.register(forTaskWithIdentifier: id, using: .main) { [weak self] task in
                guard let self, let work = task as? BGContinuedProcessingTask, self.current === control else {
                    task.setTaskCompleted(success: false)
                    return
                }
                self.continued = work
                work.progress.totalUnitCount = 1000
                work.expirationHandler = { @Sendable [weak self] in
                    control.pause()
                    Task { @MainActor in
                        if self?.current === control { self?.endContinued(false) }
                    }
                }
                self.endOrdinary()
            }
            guard registered else { return }
            let request = BGContinuedProcessingTaskRequest(identifier: id, title: title, subtitle: subtitle)
            request.strategy = .fail
            do {
                try scheduler.submit(request)
                identifier = id
            } catch {
                // A busy system can decline. Ordinary background time is still active.
            }
        }
    }

    public func progress(_ update: Update) {
        guard #available(iOS 26, *), let task = continued as? BGContinuedProcessingTask else { return }
        let fraction = comparing ? (update.comparing.map { 0.5 + $0/2 } ?? update.fraction/2) : update.fraction
        task.progress.completedUnitCount = update.saving ? 990 : Int64(980 * fraction)
    }

    public func end(success: Bool) {
        current = nil
        UIApplication.shared.isIdleTimerDisabled = false
        endOrdinary()
        endContinued(success)
        if let identifier { BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: identifier) }
        identifier = nil
    }

    private func endOrdinary() {
        if ordinary != .invalid { UIApplication.shared.endBackgroundTask(ordinary) }
        ordinary = .invalid
    }

    private func endContinued(_ success: Bool) {
        if #available(iOS 26, *), let task = continued as? BGContinuedProcessingTask, success {
            task.progress.completedUnitCount = task.progress.totalUnitCount
        }
        continued?.setTaskCompleted(success: success)
        continued = nil
    }
}
#endif
