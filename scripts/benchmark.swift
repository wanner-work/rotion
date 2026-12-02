// Launch benchmark for macOS app bundles: time to first window, time until the
// process tree goes idle, memory footprint, processes and threads once idle.
// Usage: bench <runs> <out.json> <label>=<bundle path> [<label>=<bundle path> ...]
import AppKit
import CoreGraphics
import Darwin

setvbuf(stdout, nil, _IONBF, 0)

var timebase = mach_timebase_info_data_t()
mach_timebase_info(&timebase)
func now() -> Double { Double(DispatchTime.now().uptimeNanoseconds) / 1e6 }   // ms

func pids(under bundle: String) -> [pid_t] {
    let n = proc_listallpids(nil, 0)
    var buf = [pid_t](repeating: 0, count: Int(n) * 2)
    let got = proc_listallpids(&buf, Int32(buf.count * MemoryLayout<pid_t>.size))
    var out: [pid_t] = []
    var path = [CChar](repeating: 0, count: 4096)
    for pid in buf.prefix(Int(got)) where pid > 0 {
        if proc_pidpath(pid, &path, UInt32(path.count)) > 0, String(cString: path).hasPrefix(bundle + "/") {
            out.append(pid)
        }
    }
    return out
}

struct Sample { var cpuNs: Double = 0; var footprint: UInt64 = 0; var threads: Int = 0; var procs: Int = 0 }

func sample(_ bundle: String) -> Sample {
    var s = Sample()
    for pid in pids(under: bundle) {
        var ti = proc_taskinfo()
        if proc_pidinfo(pid, PROC_PIDTASKINFO, 0, &ti, Int32(MemoryLayout<proc_taskinfo>.size)) > 0 {
            let ticks = Double(ti.pti_total_user + ti.pti_total_system)
            s.cpuNs += ticks * Double(timebase.numer) / Double(timebase.denom)
            s.threads += Int(ti.pti_threadnum)
        }
        var ru = rusage_info_v4()
        let ok = withUnsafeMutablePointer(to: &ru) {
            $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { proc_pid_rusage(pid, RUSAGE_INFO_V4, $0) }
        }
        if ok == 0 { s.footprint += ru.ri_phys_footprint }
        s.procs += 1
    }
    return s
}

func hasWindow(_ pid: pid_t) -> Bool {
    guard let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] else { return false }
    return list.contains { w in
        guard (w[kCGWindowOwnerPID as String] as? pid_t) == pid, (w[kCGWindowLayer as String] as? Int) == 0,
              let b = w[kCGWindowBounds as String] as? [String: Double] else { return false }
        return (b["Width"] ?? 0) > 300 && (b["Height"] ?? 0) > 200
    }
}

func spin(_ ms: Double) { Thread.sleep(forTimeInterval: ms / 1000) }

func quit(_ bundle: String) {
    for app in NSWorkspace.shared.runningApplications where app.bundleURL?.path == bundle { app.terminate() }
    let deadline = now() + 10_000
    while !pids(under: bundle).isEmpty && now() < deadline { spin(100) }
    for pid in pids(under: bundle) { kill(pid, SIGKILL) }
    spin(1500)
}

struct Run: Codable { var windowMs: Double; var readyMs: Double; var memoryMB: Double; var processes: Int; var threads: Int; var idleCpuPercent: Double }

func launch(_ bundle: String) -> Run? {
    let config = NSWorkspace.OpenConfiguration()
    config.activates = true
    config.createsNewApplicationInstance = false
    let t0 = now()
    var launched: NSRunningApplication?
    let sem = DispatchSemaphore(value: 0)
    NSWorkspace.shared.openApplication(at: URL(fileURLWithPath: bundle), configuration: config) { app, err in
        if let err { print("  launch failed: \(err.localizedDescription)") }
        launched = app; sem.signal()
    }
    sem.wait()
    guard let app = launched else { return nil }
    let pid = app.processIdentifier
    // Activating an instance that was already running (an updater restart, say) is not a launch.
    if app.launchDate.map({ $0.timeIntervalSinceNow < -5 }) ?? false { print("  app was already running"); return nil }

    var windowMs = -1.0
    while now() - t0 < 30_000 {
        if hasWindow(pid) { windowMs = now() - t0; break }
        spin(4)
    }
    // Ready: the whole process tree stays under 5 % of one core for 1 s.
    var readyMs = -1.0, quiet = 0
    var prev = sample(bundle), prevT = now()
    while now() - t0 < 60_000 {
        spin(250)
        let cur = sample(bundle), t = now()
        let pct = (cur.cpuNs - prev.cpuNs) / ((t - prevT) * 1e6) * 100
        prev = cur; prevT = t
        if pct < 5 { quiet += 1; if quiet == 4 { readyMs = t - t0 - 1000; break } } else { quiet = 0 }
    }
    spin(5000)
    let a = sample(bundle), ta = now()
    spin(5000)
    let b = sample(bundle), tb = now()
    // The run only counts if the same process lived through all of it (no crash, no self-update restart).
    guard !app.isTerminated, kill(pid, 0) == 0, a.procs > 0, b.procs > 0, windowMs >= 0, readyMs >= 0 else {
        print("  run discarded: the app quit, restarted or never settled"); return nil
    }
    let idle = (b.cpuNs - a.cpuNs) / ((tb - ta) * 1e6) * 100
    return Run(windowMs: windowMs, readyMs: readyMs, memoryMB: Double(b.footprint) / 1_048_576,
               processes: b.procs, threads: b.threads, idleCpuPercent: idle)
}

func median(_ xs: [Double]) -> Double {
    let s = xs.sorted(); guard !s.isEmpty else { return 0 }
    return s.count % 2 == 1 ? s[s.count / 2] : (s[s.count / 2 - 1] + s[s.count / 2]) / 2
}

let args = CommandLine.arguments
guard args.count >= 4, let runs = Int(args[1]) else {
    print("usage: bench <runs> <out.json> <label>=<bundle> ..."); exit(2)
}
var result: [String: Any] = [:]
for spec in args.dropFirst(3) {
    let parts = spec.split(separator: "=", maxSplits: 1).map(String.init)
    let (label, bundle) = (parts[0], parts[1])
    print("\(label): \(bundle)")
    quit(bundle)
    print("  warm-up run (discarded)")
    _ = launch(bundle); quit(bundle)
    let version = { Bundle(url: URL(fileURLWithPath: bundle))?.infoDictionary?["CFBundleShortVersionString"] as? String ?? "" }
    let startVersion = version()
    var all: [Run] = []
    var attempts = 0
    while all.count < runs && attempts < runs * 3 {
        attempts += 1
        let i = all.count + 1
        let r = launch(bundle)
        if version() != startVersion {
            print("  \(label) updated itself from \(startVersion) to \(version()) during the benchmark; run it again"); exit(1)
        }
        guard let r else { quit(bundle); continue }
        print(String(format: "  run %d: window %.0f ms, ready %.0f ms, %.0f MB, %d processes, %d threads, idle CPU %.1f %%",
                     i, r.windowMs, r.readyMs, r.memoryMB, r.processes, r.threads, r.idleCpuPercent))
        all.append(r); quit(bundle)
    }
    guard all.count == runs else { print("  only \(all.count) of \(runs) runs succeeded"); exit(1) }
    let info = Bundle(path: bundle)?.infoDictionary
    result[label] = [
        "bundle": bundle,
        "version": info?["CFBundleShortVersionString"] as? String ?? "",
        "runs": all.count,
        "windowMs": median(all.map(\.windowMs)).rounded(),
        "readyMs": median(all.map(\.readyMs)).rounded(),
        "memoryMB": median(all.map(\.memoryMB)).rounded(),
        "processes": Int(median(all.map { Double($0.processes) })),
        "threads": Int(median(all.map { Double($0.threads) })),
        "idleCpuPercent": (median(all.map(\.idleCpuPercent)) * 10).rounded() / 10,
        "samples": all.map { ["windowMs": $0.windowMs.rounded(), "readyMs": $0.readyMs.rounded(), "memoryMB": $0.memoryMB.rounded(),
                              "processes": $0.processes, "threads": $0.threads, "idleCpuPercent": ($0.idleCpuPercent * 10).rounded() / 10] },
    ]
}
let data = try JSONSerialization.data(withJSONObject: result, options: [.prettyPrinted, .sortedKeys])
try data.write(to: URL(fileURLWithPath: args[2]))
print("wrote \(args[2])")