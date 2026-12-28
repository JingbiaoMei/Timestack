import UIKit
import XCTest

final class Pictures: XCTestCase {
    @MainActor
    func testEveryPicture() {
        continueAfterFailure = false
        let app = launch()
        // The format is remembered, so make the TIFF last.
        for mode in ["lighten", "comet", "median", "hdr", "darken", "mean"] {
            choose(app, make: "stack", mode: mode)
            if mode == "mean" { tap(app, "tiff", aboveBar: true) }
            tap(app, "make")
            require(app, "result")
            capture(mode)
            checkNames(app, picture: mode, tiff: mode == "mean")
            back(app)
        }
    }

    @MainActor
    func testEveryTimeLapse() {
        continueAfterFailure = false
        let app = launch()
        for mode in ["latest", "comet", "lighten", "mean", "darken"] {
            choose(app, make: "timeLapse", mode: mode)
            tap(app, "make")
            require(app, "play")
            capture("movie-" + mode)
            checkNames(app, movie: mode)
            back(app)
        }
    }

    @MainActor func testLightEnglish() {
        if UIDevice.current.userInterfaceIdiom == .pad {
            // Check the wider layout using both outputs in one pass. The phone
            // already covers interrupting and restarting, zoom and every style.
            continueAfterFailure = false
            let app = launch()
            require(app, "settings")
            capture("en-light-home")
            choose(app, make: "both", mode: "lighten", prefix: "en-light-")
            tap(app, "make")
            require(app, "result")
            require(app, "play")
            capture("en-light-result")
            checkNames(app, picture: "lighten", movie: "latest", shot: "en-light-details")
            tap(app, "play")
            require(app, "close-player")
            capture("en-light-player")
        } else {
            tour("en", "light", large: false)
        }
    }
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
        require(app, "automatic", scroll: true)
        capture(prefix + "settings")
        tap(app, "licences")
        require(app, "notices")
        capture(prefix + "licences")
        back(app)
        require(app, "licences")
        back(app)
        require(app, "settings")

        choose(app, make: "both", mode: "lighten", prefix: prefix)
        tap(app, "make")
        require(app, "preview")
        capture(prefix + "working")
        tap(app, "stop")
        require(app, language == "en" ? "Stop" : "停止")
        capture(prefix + "confirm-stop")
        // A stopped job with video must offer to start again.
        app.terminate()
        let resumed = launch(language, theme, large, fresh: false)
        require(resumed, "resume")
        capture(prefix + "unfinished")
        tap(resumed, "resume")
        require(resumed, "result")
        require(resumed, "play")
        capture(prefix + "result")
        checkNames(resumed, picture: "lighten", movie: "latest", shot: prefix + "details")
        tap(resumed, "play")
        require(resumed, "close-player")
        capture(prefix + "player")
        tap(resumed, "close-player")
        waitForDismissal(resumed, "close-player")
        tap(resumed, "export")
        let files = language == "en" ? "Save to Files" : "存储到“文件”"
        require(resumed, files)
        capture(prefix + "export")
        resumed.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.2)).tap()
        waitForDismissal(resumed, files)
        back(resumed)
        let history = require(resumed, "recent", scroll: true)
        capture(prefix + "history", ready: history)
        resumed.swipeDown()

        for make in ["stack", "timeLapse"] {
            let stack = make == "stack"
            choose(resumed, make: make, mode: stack ? "mean" : "comet", prefix: prefix)
            tap(resumed, "make")
            let picture = require(resumed, "result")
            if !stack { require(resumed, "play") }
            capture(prefix + make + "-result")
            if stack {
                picture.doubleTap()
                capture(prefix + "zoom")
                picture.doubleTap()
            }
            checkNames(resumed, picture: stack ? "mean" : nil, movie: stack ? nil : "comet")
            tap(resumed, "delete")
            // The confirmation may be a sheet or a popover. Exclude the toolbar button.
            let actions = resumed.buttons.matching(identifier: language == "en" ? "Delete" : "删除")
            var confirmation: XCUIElement?
            for _ in 0..<20 {
                confirmation = actions.allElementsBoundByIndex.first { $0.identifier != "delete" && $0.isHittable }
                if confirmation != nil { break }
                Thread.sleep(forTimeInterval: 0.1)
            }
            XCTAssertNotNil(confirmation)
            capture(prefix + make + "-delete")
            if stack { confirmation?.tap() }
        }
    }

    @MainActor
    private func checkNames(_ app: XCUIApplication, picture: String? = nil, movie: String? = nil,
                            tiff: Bool = false, shot: String? = nil) {
        let kinds = ["lighten":"trails", "mean":"average", "median":"clean", "darken":"darkest", "latest":"timelapse"]
        tap(app, "details")
        require(app, "close-details")
        if let shot { capture(shot) }
        if let picture {
            let name = require(app, "picture-name", scroll: true).label
            XCTAssertEqual(name, "Night_00_\(kinds[picture] ?? picture)_12." + (tiff ? "tif" : "jpg"))
        }
        if let movie {
            let name = require(app, "movie-name", scroll: true).label
            XCTAssertEqual(name, "Night_00_\(kinds[movie] ?? movie)_12.mp4")
        }
        tap(app, "close-details")
        waitForDismissal(app, "close-details")
    }

    @MainActor private func waitForDismissal(_ app: XCUIApplication, _ id: String) {
        let target = app.descendants(matching: .any)[id].firstMatch
        for _ in 0..<30 {
            if !target.exists { return }
            Thread.sleep(forTimeInterval: 0.1)
        }
        XCTFail("Still showing \(id)")
    }

    @MainActor
    private func launch(_ lang: String = "en", _ theme: String = "light", _ large: Bool = false,
                        capture: Bool = false, fresh: Bool = true) -> XCUIApplication {
        let app = XCUIApplication()
        // Keep the simulator library untouched. Photo authorization and crash
        // recovery use an injected destination in the package tests.
        app.launchArguments = ["-Samples", "-automatic", "NO", "-AppleLanguages", "(\(lang))", "-AppleLocale",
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
        if let prefix {
            require(app, "advance")
            capture(prefix + make + "-input")
        }
        tap(app, "sample", aboveBar: true)
        let photos = require(app, "photos-ready")
        if let prefix { capture(prefix + make + "-photos", ready: photos) }
        tap(app, "advance")
        let kind = "mode-" + mode
        tap(app, kind, aboveBar: true)
        let card = require(app, kind)
        for _ in 0..<20 {
            if card.isSelected { break }
            Thread.sleep(forTimeInterval: 0.1)
        }
        XCTAssertTrue(card.isSelected, "Did not select \(kind)")
        if let prefix { capture(prefix + make + "-kind") }
        tap(app, "advance")
        require(app, "make")
        if let prefix { capture(prefix + make + "-save") }
    }

    @MainActor private func back(_ app: XCUIApplication) {
        app.navigationBars.buttons.firstMatch.tap()
    }

    @MainActor
    private func tap(_ app: XCUIApplication, _ id: String, aboveBar: Bool = false) {
        let target = app.descendants(matching: .any)[id].firstMatch
        for _ in 0..<12 {
            guard target.exists || target.waitForExistence(timeout: 1) else {
                if id == "new-stack" { app.swipeDown(velocity: .slow) }
                else { app.swipeUp(velocity: .slow) }
                continue
            }
            guard target.isEnabled else { Thread.sleep(forTimeInterval: 0.1); continue }
            if aboveBar {
                // isHittable can mean just one corner. Never send a tap into the
                // navigation bar or the footer, even on a card taller than the viewport.
                let top = app.navigationBars.firstMatch.frame.maxY + 4
                let bottom = require(app, "steps").frame.minY - 16
                let box = target.frame
                let visible = min(bottom, box.maxY) - max(top, box.minY)
                let clear = box.maxY <= bottom + 2 || box.height > bottom - top
                if clear, visible >= min(64, box.height) - 2, visible > 0, target.isHittable {
                    let center = max(top, box.minY) + visible / 2
                    app.coordinate(withNormalizedOffset: .zero)
                        .withOffset(CGVector(dx: box.midX, dy: center)).tap()
                    return
                }
                // Short drags avoid jumping over tall cards with accessibility text.
                let middle = (top + bottom) / 2
                let delta = min(110, (bottom - top) / 5) * (box.midY < middle && !box.isEmpty ? -1 : 1)
                let origin = app.coordinate(withNormalizedOffset: .zero)
                origin.withOffset(CGVector(dx: app.frame.midX, dy: middle + delta))
                    .press(forDuration: 0.05, thenDragTo: origin.withOffset(CGVector(dx: app.frame.midX, dy: middle - delta)))
            } else if target.isHittable {
                target.tap()
                return
            } else if target.frame.midY < app.frame.midY {
                app.swipeDown(velocity: .slow)
            } else {
                app.swipeUp(velocity: .slow)
            }
        }
        XCTFail("Could not tap \(id)\n\(app.debugDescription)")
    }

    @discardableResult @MainActor
    private func require(_ app: XCUIApplication, _ id: String, scroll: Bool = false) -> XCUIElement {
        let target = app.descendants(matching: .any)[id].firstMatch
        if scroll {
            for _ in 0..<5 {
                if target.exists || target.waitForExistence(timeout: 1) { return target }
                app.swipeUp(velocity: .slow)
            }
        }
        XCTAssertTrue(target.exists || target.waitForExistence(timeout: 30), "Missing \(id)\n\(app.debugDescription)")
        return target
    }

    @MainActor
    private func capture(_ name: String, ready: XCUIElement? = nil) {
        // The accessibility tree can switch before the push, sheet or zoom finishes.
        Thread.sleep(forTimeInterval: 0.6)
        // The lazy grid can start another row during the transition.
        if let ready, !ready.exists {
            XCTAssertTrue(ready.waitForExistence(timeout: 10), "Thumbnails missing in \(name)")
            Thread.sleep(forTimeInterval: 0.1)
        }
        let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }
}
