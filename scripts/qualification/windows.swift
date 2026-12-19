import CoreGraphics
import Foundation
let pids = Set(CommandLine.arguments.dropFirst())
let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly,.excludeDesktopElements],kCGNullWindowID) as! [[String:Any]]
for w in list {
 let pid=String(w["kCGWindowOwnerPID"] as! Int)
 if pids.contains(pid),w["kCGWindowLayer"] as? Int == 0,let r=w["kCGWindowBounds"] as? [String:Double]{print(pid,Int(r["Width"]!),Int(r["Height"]!),Int(r["X"]!),Int(r["Y"]!))}
}
