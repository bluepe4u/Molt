// Only observe and close the smoke driver's own child. No global input or AX permission.
import AppKit

let pid = pid_t(CommandLine.arguments[1])!
let deadline = Date().addingTimeInterval(15)
while Date() < deadline {
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    if windows.contains(where: {
        guard $0[kCGWindowOwnerPID as String] as? pid_t == pid,
              $0[kCGWindowLayer as String] as? Int == 0,
              let bounds = $0[kCGWindowBounds as String] as? [String: Any] else { return false }
        return (bounds["Width"] as? Int ?? 0) >= 810 && (bounds["Height"] as? Int ?? 0) >= 580
    }), let app = NSRunningApplication(processIdentifier: pid), app.isFinishedLaunching {
        guard app.terminate() else { fatalError("Molt rejected normal quit") }
        exit(0)
    }
    Thread.sleep(forTimeInterval: 0.2)
}
fatalError("No visible Molt window")
