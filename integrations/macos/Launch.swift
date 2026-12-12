import AppKit
import Foundation

// Launch Services opens documents through Apple events. Keep a small hidden
// listener so Finder can open archives even after the visible app has started.
final class Launcher: NSObject, NSApplicationDelegate {
    private var initialArguments = CommandLine.arguments.dropFirst().filter { !$0.hasPrefix("-psn_") }
    private var pending: [String] = []
    private var scheduled: DispatchWorkItem?
    private var children: [Process] = []

    func applicationDidFinishLaunching(_ notification: Notification) {
        if initialArguments.isEmpty {
            schedule()
        } else {
            launch(Array(initialArguments))
            initialArguments = []
        }
    }

    func application(_ sender: NSApplication, openFiles filenames: [String]) {
        pending.append(contentsOf: filenames)
        schedule()
        sender.reply(toOpenOrPrint: .success)
    }

    private func schedule() {
        scheduled?.cancel()
        let next = DispatchWorkItem { [weak self] in
            guard let self = self else { return }
            let paths = self.pending
            self.pending = []
            self.launch(paths.isEmpty ? [] : ["--extract", "--"] + paths)
        }
        scheduled = next
        // Launch Services sends the original open-document event near startup,
        // and a multiselection can arrive as more than one open callback.
        DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(200), execute: next)
    }

    private func launch(_ arguments: [String]) {
        let process = Process()
        process.executableURL = Bundle.main.bundleURL
            .appendingPathComponent("Contents/MacOS/zipwiz-desktop")
        process.arguments = arguments
        process.terminationHandler = { [weak self] child in
            DispatchQueue.main.async {
                guard let self = self else { return }
                self.children.removeAll { $0 === child }
                if self.children.isEmpty && self.pending.isEmpty {
                    NSApplication.shared.terminate(nil)
                }
            }
        }
        do {
            try process.run()
            children.append(process)
        } catch {
            NSLog("Could not start ZipWiz: \(error)")
            if children.isEmpty { NSApplication.shared.terminate(nil) }
        }
    }
}

let app = NSApplication.shared
let delegate = Launcher()
app.setActivationPolicy(.prohibited)
app.delegate = delegate
app.run()
