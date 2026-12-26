import XCTest

final class Pictures: XCTestCase {
    @MainActor
    func testEveryPicture() {
        continueAfterFailure = false
        for mode in ["lighten", "comet", "mean", "median", "hdr", "darken"] {
            let app = launch()
            choose(app, make: "stack", mode: mode)
            if mode == "mean" { tap(app, "tiff") }
            tap(app, "advance")
            require(app, "result")
            capture(mode)
            tap(app, "details")
            let name = require(app, "picture-name").label
            let suffix = ["lighten":"trails", "mean":"average", "median":"clean", "darken":"darkest"][mode] ?? mode
            XCTAssertTrue(name.hasSuffix("_\(suffix)_12." + (mode == "mean" ? "tif" : "jpg")), name)
            app.terminate()
        }
    }

    @MainActor
    func testEveryTimeLapse() {
        continueAfterFailure = false
        for mode in ["latest", "comet", "lighten", "mean", "darken"] {
            let app = launch()
            choose(app, make: "timeLapse", mode: mode)
            tap(app, "advance")
            require(app, "play")
            capture("movie-" + mode)
            tap(app, "details")
            XCTAssertTrue(require(app, "movie-name").label.hasSuffix("_12.mp4"))
            app.terminate()
        }
    }

    @MainActor func testLightEnglish() { tour("en", "light", large: false) }
    @MainActor func testDarkEnglishLarge() { tour("en", "dark", large: true) }
    @MainActor func testDarkChinese() { tour("zh-Hans", "dark", large: false) }
    @MainActor func testLightChineseLarge() { tour("zh-Hans", "light", large: true) }

    @MainActor
    private func tour(_ language: String, _ theme: String, large: Bool) {
        continueAfterFailure = false
        let prefix = language + "-" + theme + (large ? "-large-" : "-")
        let app = launch(language, theme, large, capture: true)
        require(app, "settings")
        capture(prefix + "home")
        tap(app, "settings")
        capture(prefix + "settings")
        tap(app, "licences")
        capture(prefix + "licences")
        app.terminate()
        let both = launch(language, theme, large, capture: true)
        choose(both, make: "both", mode: "lighten", prefix: prefix)
        tap(both, "advance")
        require(both, "preview")
        capture(prefix + "working")
        tap(both, "stop")
        capture(prefix + "confirm-stop")
        // A stopped job with video must offer to start again.
        both.terminate()
        let resumed = launch(language, theme, large, fresh: false)
        require(resumed, "resume")
        capture(prefix + "unfinished")
        tap(resumed, "resume")
        require(resumed, "result")
        require(resumed, "play")
        capture(prefix + "result")
        tap(resumed, "details")
        require(resumed, "close-details")
        capture(prefix + "details")
        tap(resumed, "close-details")
        tap(resumed, "play")
        require(resumed, "close-player")
        capture(prefix + "player")
        tap(resumed, "close-player")
        tap(resumed, "export")
        capture(prefix + "export")
        resumed.terminate()
        let recent = launch(language, theme, large, fresh: false)
        require(recent, "settings")
        capture(prefix + "history")
        recent.terminate()

        for make in ["stack", "timeLapse"] {
            let other = launch(language, theme, large)
            choose(other, make: make, mode: make == "stack" ? "mean" : "comet", prefix: prefix)
            tap(other, "advance")
            require(other, make == "stack" ? "result" : "play")
            capture(prefix + make + "-result")
            if make == "stack" {
                let picture = require(other, "result")
                picture.doubleTap()
                capture(prefix + "zoom")
                picture.doubleTap()
            }
            tap(other, "delete")
            capture(prefix + make + "-delete")
            other.terminate()
        }
    }

    @MainActor
    private func launch(_ lang: String = "en", _ theme: String = "light", _ large: Bool = false,
                        capture: Bool = false, fresh: Bool = true) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-Samples", "-AppleLanguages", "(\(lang))", "-AppleLocale",
                               lang == "en" ? "en_US" : "zh_CN", "-appearance", theme]
        if fresh { app.launchArguments.append("-Fresh") }
        if capture { app.launchArguments.append("-Capture") }
        if large { app.launchArguments.append("-Large") }
        app.launch()
        return app
    }

    @MainActor
    private func choose(_ app: XCUIApplication, make: String, mode: String, prefix: String? = nil) {
        tap(app, "new-" + make)
        if let prefix { capture(prefix + make + "-input") }
        tap(app, "sample")
        if let prefix { capture(prefix + make + "-photos") }
        tap(app, "advance")
        tap(app, "mode-" + mode)
        if let prefix { capture(prefix + make + "-kind") }
        tap(app, "advance")
        if let prefix { capture(prefix + make + "-save") }
    }

    @MainActor
    private func tap(_ app: XCUIApplication, _ id: String) {
        let target = app.descendants(matching: .any)[id].firstMatch
        for _ in 0..<10 {
            if target.waitForExistence(timeout: 1), target.isHittable, target.isEnabled {
                target.tap()
                return
            }
            if target.exists && !target.isEnabled { continue }
            app.swipeUp()
        }
        XCTFail("Could not tap \(id)\n\(app.debugDescription)")
    }

    @discardableResult @MainActor
    private func require(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        let target = app.descendants(matching: .any)[id].firstMatch
        XCTAssertTrue(target.waitForExistence(timeout: 30), "Missing \(id)\n\(app.debugDescription)")
        return target
    }

    @MainActor
    private func capture(_ name: String) {
        let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }
}
