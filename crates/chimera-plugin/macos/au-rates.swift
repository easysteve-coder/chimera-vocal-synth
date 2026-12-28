// The AU as a host that follows its sound device uses it, without a DAW and without installing it:
// the component is registered in this process only. A held note must have the same pitch and colour
// at 44.1, 48, 88.2, 96 and 192 kHz: from a fresh instance, after Uninitialize, a new output format
// and Initialize (AVAudioEngine on a device-rate change), and after the format changes under an
// initialized unit. The editor opened before must stay drawn and working through all of it (the
// throat dial turned on the page moves the host parameter and the voice), and open again after.
//
//   crates/chimera-plugin/macos/build.sh
//   swiftc -O crates/chimera-plugin/macos/au-rates.swift -o target/au-rates
//   target/au-rates target/bundled/CHIMERA.component
//
// It opens a small window for the editor for about half a minute (WebKit stops an occluded page's
// frames, and with them its polls). Exits 1 on any failure.
import AppKit
import AudioToolbox
import CoreAudioKit
import WebKit

setvbuf(stdout, nil, _IOLBF, 0)
var failures = 0
func check(_ name: String, _ ok: Bool, _ detail: String = "") {
    print("\(ok ? "  ok  " : " FAIL ") \(name)\(detail.isEmpty ? "" : ": \(detail)")")
    if !ok { failures += 1 }
}
func fourcc(_ s: String) -> UInt32 { s.utf8.reduce(0) { $0 << 8 | UInt32($1) } }
func pump(_ seconds: Double) { RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds)) }

guard CommandLine.arguments.count > 1 else {
    print("usage: au-rates path/to/CHIMERA.component")
    exit(2)
}
let bundleURL = URL(fileURLWithPath: CommandLine.arguments[1])
guard let cfBundle = CFBundleCreate(nil, bundleURL as CFURL), CFBundleLoadExecutable(cfBundle),
      let sym = CFBundleGetFunctionPointerForName(cfBundle, "GetPluginFactoryAUV2" as CFString) else {
    print("can't load \(bundleURL.path)")
    exit(2)
}
let factory = unsafeBitCast(sym, to: AudioComponentFactoryFunction.self)
var desc = AudioComponentDescription(componentType: kAudioUnitType_MusicDevice, componentSubType: fourcc("Voic"), componentManufacturer: fourcc("Chma"), componentFlags: 0, componentFlagsMask: 0)
let component = AudioComponentRegister(&desc, "Chma: CHIMERA (au-rates)" as CFString, 0x10000, factory)

// ---- the host's side of the AU

let rates: [Double] = [44100, 48000, 88200, 96000, 192000]

func newUnit() -> AudioUnit {
    var unit: AudioUnit?
    precondition(AudioComponentInstanceNew(component, &unit) == noErr && unit != nil, "no instance")
    var frames: UInt32 = 1024
    AudioUnitSetProperty(unit!, kAudioUnitProperty_MaximumFramesPerSlice, kAudioUnitScope_Global, 0, &frames, 4)
    return unit!
}

@discardableResult
func setRate(_ u: AudioUnit, _ rate: Double) -> OSStatus {
    var f = AudioStreamBasicDescription(mSampleRate: rate, mFormatID: kAudioFormatLinearPCM, mFormatFlags: kAudioFormatFlagsNativeFloatPacked | kAudioFormatFlagIsNonInterleaved, mBytesPerPacket: 4, mFramesPerPacket: 1, mBytesPerFrame: 4, mChannelsPerFrame: 2, mBitsPerChannel: 32, mReserved: 0)
    return AudioUnitSetProperty(u, kAudioUnitProperty_StreamFormat, kAudioUnitScope_Output, 0, &f, UInt32(MemoryLayout<AudioStreamBasicDescription>.size))
}

var sampleTime = 0.0
/// `seconds` of output (left channel) in blocks of 512, the run loop turning between blocks.
func render(_ u: AudioUnit, _ rate: Double, _ seconds: Double, pumping: Bool = false) -> [Float] {
    let total = Int(seconds * rate), block = 512
    var out = [Float]()
    out.reserveCapacity(total)
    let l = UnsafeMutablePointer<Float>.allocate(capacity: block), r = UnsafeMutablePointer<Float>.allocate(capacity: block)
    defer { l.deallocate(); r.deallocate() }
    let abl = AudioBufferList.allocate(maximumBuffers: 2)
    defer { free(abl.unsafeMutablePointer) }
    var done = 0
    while done < total {
        let n = min(block, total - done)
        abl[0] = AudioBuffer(mNumberChannels: 1, mDataByteSize: UInt32(n * 4), mData: l)
        abl[1] = AudioBuffer(mNumberChannels: 1, mDataByteSize: UInt32(n * 4), mData: r)
        var flags = AudioUnitRenderActionFlags()
        var ts = AudioTimeStamp()
        ts.mSampleTime = sampleTime
        ts.mFlags = .sampleTimeValid
        let status = AudioUnitRender(u, &flags, &ts, 0, UInt32(n), abl.unsafeMutablePointer)
        if status != noErr {
            out.append(contentsOf: [Float](repeating: .nan, count: n))
        } else {
            out.append(contentsOf: UnsafeBufferPointer(start: l, count: n))
        }
        sampleTime += Double(n)
        done += n
        if pumping { pump(0.0005) }
    }
    return out
}

func note(_ u: AudioUnit, on: Bool) {
    MusicDeviceMIDIEvent(u, on ? 0x90 : 0x80, 48, on ? 100 : 0, 0)
}

// ---- measuring

struct Measure { var f0: Double; var centroid: Double; var rms: Double }

/// F0 (median of 50 ms autocorrelation frames) and the spectral centroid of the harmonics below
/// 4 kHz, over the last 0.8 s.
func measure(_ x: [Float], _ rate: Double) -> Measure {
    let tail = x.suffix(Int(0.8 * rate)).map(Double.init)
    let rms = (tail.reduce(0) { $0 + $1 * $1 } / Double(tail.count)).squareRoot()
    let frame = Int(0.05 * rate), lo = Int(rate / 400), hi = Int(rate / 70)
    var f0s = [Double]()
    var start = 0
    while start + frame + hi < tail.count {
        var best = 0.0, bestLag = 0
        var acf = [Double](repeating: 0, count: hi + 2)
        var e0 = 0.0
        for i in 0..<frame { e0 += tail[start + i] * tail[start + i] }
        for lag in lo...(hi + 1) {
            var s = 0.0, e1 = 0.0
            for i in 0..<frame {
                s += tail[start + i] * tail[start + i + lag]
                e1 += tail[start + i + lag] * tail[start + i + lag]
            }
            acf[lag] = s / max((e0 * e1).squareRoot(), 1e-30)
        }
        for lag in (lo + 1)...hi where acf[lag] > best && acf[lag] >= acf[lag - 1] && acf[lag] >= acf[lag + 1] {
            best = acf[lag]
            bestLag = lag
        }
        if best > 0.5 {
            let (a, b, c) = (acf[bestLag - 1], acf[bestLag], acf[bestLag + 1])
            let shift = 0.5 * (a - c) / (a - 2 * b + c)
            f0s.append(rate / (Double(bestLag) + shift))
        }
        start += frame / 2
    }
    guard !f0s.isEmpty else { return Measure(f0: 0, centroid: 0, rms: rms) }
    let f0 = f0s.sorted()[f0s.count / 2]
    // harmonic amplitudes by Goertzel over a Hann window
    let n = min(tail.count, Int(0.5 * rate))
    let w = (0..<n).map { tail[tail.count - n + $0] * (0.5 - 0.5 * cos(2 * Double.pi * Double($0) / Double(n - 1))) }
    var num = 0.0, den = 0.0
    var k = 1.0
    while k * f0 < 4000 {
        let omega = 2 * Double.pi * k * f0 / rate, coeff = 2 * cos(omega)
        var s1 = 0.0, s2 = 0.0
        for v in w {
            let s0 = v + coeff * s1 - s2
            s2 = s1
            s1 = s0
        }
        let amp = (s1 * s1 + s2 * s2 - coeff * s1 * s2).squareRoot()
        num += k * f0 * amp
        den += amp
        k += 1
    }
    return Measure(f0: f0, centroid: num / max(den, 1e-30), rms: rms)
}

func held(_ u: AudioUnit, _ rate: Double, pumping: Bool = false) -> Measure {
    note(u, on: true)
    let out = render(u, rate, 2.0, pumping: pumping)
    note(u, on: false)
    _ = render(u, rate, 0.6, pumping: pumping)
    return measure(out, rate)
}

func same(_ label: String, _ m: Measure, _ reference: Measure) {
    let cents = m.f0 > 0 ? 1200 * log2(m.f0 / reference.f0) : .infinity
    let colour = m.centroid / reference.centroid
    let level = m.rms / reference.rms
    check(label, abs(cents) < 15 && abs(colour - 1) < 0.08 && level > 0.6 && level < 1.6,
          String(format: "F0 %.1f Hz (%+.1f c), centroid %.0f Hz (x%.3f), RMS %.4f (x%.2f)", m.f0, cents, m.centroid, colour, m.rms, level))
}

/// The throat's parameter, and how far one 0.1 cm step of its dial moves it (clap-wrapper may give
/// the AU a 0…1 range for the -3…8 cm).
func throatParameter(_ u: AudioUnit) -> (AudioUnitParameterID, Float)? {
    var size: UInt32 = 0
    var writable: DarwinBoolean = false
    guard AudioUnitGetPropertyInfo(u, kAudioUnitProperty_ParameterList, kAudioUnitScope_Global, 0, &size, &writable) == noErr else { return nil }
    var ids = [AudioUnitParameterID](repeating: 0, count: Int(size) / 4)
    AudioUnitGetProperty(u, kAudioUnitProperty_ParameterList, kAudioUnitScope_Global, 0, &ids, &size)
    for id in ids {
        var info = AudioUnitParameterInfo()
        var infoSize = UInt32(MemoryLayout<AudioUnitParameterInfo>.size)
        guard AudioUnitGetProperty(u, kAudioUnitProperty_ParameterInfo, kAudioUnitScope_Global, id, &info, &infoSize) == noErr else { continue }
        let name = info.cfNameString.map { $0.takeUnretainedValue() as String } ?? ""
        if name.lowercased().hasPrefix("throat") { return (id, info.maxValue - info.minValue <= 1.0001 ? 0.1 / 11 : 0.1) }
    }
    return nil
}

func parameter(_ u: AudioUnit, _ id: AudioUnitParameterID) -> Float {
    var v: AudioUnitParameterValue = .nan
    AudioUnitGetParameter(u, id, kAudioUnitScope_Global, 0, &v)
    return v
}

// ---- the editor

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let window = NSWindow(contentRect: NSRect(x: 40, y: 40, width: 900, height: 640), styleMask: [.titled], backing: .buffered, defer: false)
window.title = "CHIMERA au-rates"
window.isReleasedWhenClosed = false
// above the other windows: WebKit stops an occluded page's animation frames, and the page polls on them
window.level = .floating
app.finishLaunching()

func editorView(_ u: AudioUnit) -> NSView? {
    var size: UInt32 = 0
    var writable: DarwinBoolean = false
    guard AudioUnitGetPropertyInfo(u, kAudioUnitProperty_CocoaUI, kAudioUnitScope_Global, 0, &size, &writable) == noErr else { return nil }
    let raw = UnsafeMutableRawPointer.allocate(byteCount: Int(size), alignment: 16)
    defer { raw.deallocate() }
    guard AudioUnitGetProperty(u, kAudioUnitProperty_CocoaUI, kAudioUnitScope_Global, 0, raw, &size) == noErr else { return nil }
    let info = raw.load(as: AudioUnitCocoaViewInfo.self)
    let url = info.mCocoaAUViewBundleLocation.takeUnretainedValue() as URL
    let className = info.mCocoaAUViewClass.takeUnretainedValue() as String
    // AUCocoaUIBase's one method, called as the host's AppKit would
    let sel = NSSelectorFromString("uiViewForAudioUnit:withSize:")
    guard let cls = Bundle(url: url)?.classNamed(className) as? NSObject.Type else { return nil }
    let made = cls.init()
    guard made.responds(to: sel) else { return nil }
    typealias UIView = @convention(c) (AnyObject, Selector, AudioUnit, NSSize) -> Unmanaged<NSView>?
    let call = unsafeBitCast(made.method(for: sel), to: UIView.self)
    return call(made, sel, u, NSSize(width: 900, height: 640))?.takeUnretainedValue()
}

func open(_ u: AudioUnit) -> NSView? {
    guard let view = editorView(u) else { return nil }
    view.frame = window.contentView!.bounds
    window.contentView!.addSubview(view)
    window.orderFrontRegardless()
    return view
}

var unoccluded = Set<ObjectIdentifier>()
func webView(in view: NSView) -> WKWebView? {
    if let wk = view as? WKWebView {
        // a window behind others, or on a sleeping display, counts as hidden, and a hidden page gets
        // no animation frames: this is a test of the plugin, not of the window server
        let sel = NSSelectorFromString("_setWindowOcclusionDetectionEnabled:")
        if wk.responds(to: sel) && !unoccluded.contains(ObjectIdentifier(wk)) {
            unoccluded.insert(ObjectIdentifier(wk))
            typealias SetBool = @convention(c) (AnyObject, Selector, Bool) -> Void
            unsafeBitCast(wk.method(for: sel), to: SetBool.self)(wk, sel, false)
            // WebKit looks again when the window comes forward
            window.orderOut(nil)
            window.orderFrontRegardless()
        }
        return wk
    }
    for sub in view.subviews { if let wk = webView(in: sub) { return wk } }
    return nil
}

/// The page's answer to `body` (an async function body), or nil after 5 s.
func page(_ wk: WKWebView, _ body: String) -> Any? {
    var result: Any?, done = false
    wk.callAsyncJavaScript(body, arguments: [:], in: nil, in: .page) { r in
        if case let .success(v) = r { result = v }
        done = true
    }
    let t0 = Date()
    while !done && Date().timeIntervalSince(t0) < 5 { pump(0.01) }
    return result
}

/// Waits (rendering, so the page's polls see a live plugin) until `cond`, up to `seconds`.
func until(_ u: AudioUnit, _ rate: Double, _ seconds: Double, _ cond: () -> Bool) -> Bool {
    let t0 = Date()
    while Date().timeIntervalSince(t0) < seconds {
        if cond() { return true }
        _ = render(u, rate, 0.05, pumping: true)
        pump(0.02)
    }
    return cond()
}

/// The editor is drawn: a webview with the page's controls in it, and the page has taken the
/// plugin's state at this rate.
func editorAlive(_ label: String, _ u: AudioUnit, _ view: NSView, _ rate: Double) {
    guard let wk = webView(in: view) else {
        _ = until(u, rate, 3) { webView(in: view) != nil }
        guard webView(in: view) != nil else { return check("\(label): the editor has its webview", false, "the view is empty") }
        return editorAlive(label, u, view, rate)
    }
    let drawn = until(u, rate, 8) { (page(wk, "return document.querySelectorAll('*').length > 200 && !!document.querySelector('.workshop-toggle') && document.body.innerText.includes('SING')") as? Bool) == true }
    let seen = page(wk, "const frame = await Promise.race([new Promise((r) => requestAnimationFrame(() => r('frames run'))), new Promise((r) => setTimeout(() => r('no frames'), 1000))]); return `${document.visibilityState}, ${frame}, ${document.querySelectorAll('[role=slider]').length} sliders, ${document.querySelectorAll('*').length} elements: ${document.body.innerText.slice(0, 120).replace(/\\s+/g, ' ')}`") as? String ?? "no answer"
    check("\(label): the editor shows its controls", drawn, seen)
    let voiceRate = rate > 100_000 ? rate / 2 : rate  // above 100 kHz the voice runs at half the rate
    let adopted = until(u, rate, 8) { (page(wk, "return window.__chimeraEngine.sampleRate") as? Double) == voiceRate }
    check("\(label): the page has the voice at \(Int(voiceRate)) Hz", adopted, "\(page(wk, "return window.__chimeraEngine.sampleRate") ?? "nil")")
}

/// The throat dial, turned on the page by keys, moves the host parameter and the sounding voice.
func throatTurns(_ label: String, _ u: AudioUnit, _ view: NSView, _ rate: Double, by steps: Int) {
    guard let wk = webView(in: view), let (id, step) = throatParameter(u) else { return check("\(label): a throat dial and parameter", false) }
    let before = parameter(u, id)
    let opened = page(wk, """
        if (!document.querySelector('.throat-dial input[type=range]')) document.querySelector('.workshop-toggle')?.click();
        await new Promise((r) => setTimeout(r, 300));
        const dial = document.querySelector('.throat-dial input[type=range]');
        if (!dial) return false;
        // as a drag or the arrow keys move it: one step at a time, each an input event React sees
        const setValue = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
        for (let i = 0; i < \(abs(steps)); i++) {
          setValue.call(dial, String(Math.round((Number(dial.value) + \(steps > 0 ? 0.1 : -0.1)) * 10) / 10));
          dial.dispatchEvent(new Event('input', { bubbles: true }));
          await new Promise((r) => setTimeout(r, 20));
        }
        return true;
        """) as? Bool ?? false
    check("\(label): the page has the throat dial", opened)
    let target = before + Float(steps) * step
    let throatCm = Double(before / step * 0.1 - (step < 0.1 ? 3 : 0)) + Double(steps) * 0.1
    note(u, on: true)
    let moved = until(u, rate, 6) { abs(parameter(u, id) - target) < 1e-3 }
    check("\(label): the dial moves the host parameter", moved, "\(before) -> \(parameter(u, id)), wanted \(target)")
    let heard = until(u, rate, 6) { abs(((page(wk, "return window.__chimeraEngine.latest?.body?.throat ?? null") as? Double) ?? .nan) - throatCm) < 1e-3 }
    check("\(label): and the voice", heard, "\(page(wk, "return window.__chimeraEngine.latest?.body?.throat ?? null") ?? "nil")")
    note(u, on: false)
    _ = render(u, rate, 0.5, pumping: true)
}

// ---- 1. a fresh instance at each rate

print("a fresh instance at each rate")
var reference: Measure!
let skipFresh = ProcessInfo.processInfo.environment["AU_RATES_SKIP_FRESH"] != nil
do {
    let u = newUnit()
    setRate(u, 48000)
    precondition(AudioUnitInitialize(u) == noErr)
    reference = held(u, 48000)
    AudioUnitUninitialize(u)
    AudioComponentInstanceDispose(u)
}
for rate in skipFresh ? [] : rates {
    let u = newUnit()
    setRate(u, rate)
    check("initializes at \(Int(rate)) Hz", AudioUnitInitialize(u) == noErr)
    same("fresh at \(Int(rate)) Hz", held(u, rate), reference)
    AudioUnitUninitialize(u)
    AudioComponentInstanceDispose(u)
}

// ---- 2. one instance, its editor open, through device-rate changes

print("one instance with its editor open: Uninitialize, a new rate, Initialize")
let unit = newUnit()
setRate(unit, 48000)
precondition(AudioUnitInitialize(unit) == noErr)
guard let view = open(unit) else {
    check("the editor opens", false)
    exit(1)
}
editorAlive("at first", unit, view, 48000)
var current = 48000.0
for rate in [96000.0, 44100, 192000, 88200, 48000] {
    AudioUnitUninitialize(unit)
    pump(0.2)
    check("the format goes to \(Int(rate)) Hz", setRate(unit, rate) == noErr)
    check("initializes again", AudioUnitInitialize(unit) == noErr)
    current = rate
    editorAlive("re-initialized at \(Int(rate)) Hz", unit, view, rate)
    same("re-initialized at \(Int(rate)) Hz", held(unit, rate, pumping: true), reference)
}
throatTurns("after the rate changes", unit, view, current, by: 10)
throatTurns("and back", unit, view, current, by: -10)

// ---- 3. the format changed under an initialized unit (no Uninitialize)

print("the format changed while initialized")
for rate in [96000.0, 44100, 48000] {
    let status = setRate(unit, rate)
    if status == noErr {
        current = rate
        same("format set to \(Int(rate)) Hz while initialized", held(unit, rate, pumping: true), reference)
        editorAlive("after it", unit, view, rate)
    } else {
        check("format change while initialized refused (\(status)): the host must uninitialize first", true)
    }
}

// ---- 4. the editor closed and opened again, as a host's window would

print("the editor closed and opened again")
view.removeFromSuperview()
pump(0.3)
AudioUnitUninitialize(unit)
setRate(unit, 96000)
AudioUnitInitialize(unit)
current = 96000
if let again = open(unit) {
    editorAlive("reopened", unit, again, current)
    throatTurns("reopened", unit, again, current, by: 5)
    again.removeFromSuperview()
    pump(0.3)
} else {
    check("the editor opens again", false)
}

AudioUnitUninitialize(unit)
AudioComponentInstanceDispose(unit)
window.close()
print(failures == 0 ? "all passed" : "\(failures) failed")
exit(failures == 0 ? 0 : 1)
