// PPM pictures from standard input, recorded larger, to one H.264 film of 1920x1080: encode file fps
import AVFoundation
import Accelerate
let args = CommandLine.arguments, fps = Int32(args[2])!
let input = FileHandle.standardInput.fileDescriptor
func read(_ p: UnsafeMutableRawPointer, _ n: Int) -> Bool {
    var got = 0
    while got < n { let k = Foundation.read(input, p + got, n - got); if k <= 0 { return false }; got += k }
    return true
}
func word() -> String? {
    var s = "", c: UInt8 = 0
    while true { guard read(&c, 1) else { return s.isEmpty ? nil : s }
        if c == 10 || c == 32 { if s.isEmpty { continue }; return s }; s.append(Character(UnicodeScalar(c))) }
}
final class Film {
    let w: AVAssetWriter, i: AVAssetWriterInput, a: AVAssetWriterInputPixelBufferAdaptor
    init(_ path: String, _ codec: AVVideoCodecType, _ size: (Int, Int), _ from: (Int, Int), _ rate: Int) throws {
        let url = URL(fileURLWithPath: path); try? FileManager.default.removeItem(at: url)
        w = try AVAssetWriter(outputURL: url, fileType: .mp4); w.shouldOptimizeForNetworkUse = true
        var c: [String: Any] = [AVVideoAverageBitRateKey: rate, AVVideoExpectedSourceFrameRateKey: Int(fps), AVVideoMaxKeyFrameIntervalKey: Int(fps) * 2]
        if codec == .h264 { c[AVVideoProfileLevelKey] = AVVideoProfileLevelH264HighAutoLevel }
        i = AVAssetWriterInput(mediaType: .video, outputSettings: [AVVideoCodecKey: codec, AVVideoWidthKey: size.0, AVVideoHeightKey: size.1, AVVideoScalingModeKey: AVVideoScalingModeResizeAspect, AVVideoCompressionPropertiesKey: c,
            AVVideoColorPropertiesKey: [AVVideoColorPrimariesKey: AVVideoColorPrimaries_ITU_R_709_2, AVVideoTransferFunctionKey: AVVideoTransferFunction_ITU_R_709_2, AVVideoYCbCrMatrixKey: AVVideoYCbCrMatrix_ITU_R_709_2]])
        i.expectsMediaDataInRealTime = false
        a = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: i, sourcePixelBufferAttributes: [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA, kCVPixelBufferWidthKey as String: from.0, kCVPixelBufferHeightKey as String: from.1, kCVPixelBufferIOSurfacePropertiesKey as String: [:]])
        w.add(i); guard w.startWriting() else { throw w.error! }; w.startSession(atSourceTime: .zero)
    }
    func put(_ b: CVPixelBuffer, _ n: Int) { while !i.isReadyForMoreMediaData { usleep(500); if w.status == .failed { print("failed", w.error!); exit(1) } }; if !a.append(b, withPresentationTime: CMTime(value: Int64(n), timescale: fps)) { print("append", w.error as Any); exit(1) } }
    func end() { i.markAsFinished(); let s = DispatchSemaphore(value: 0); w.finishWriting { s.signal() }; s.wait(); if w.status != .completed { print("end", w.error as Any); exit(1) } }
}
var out = (1920, 1080), films = [Film](), n = 0, rgb = [UInt8](), big = [UInt8]()
while let p6 = word(), p6 == "P6", let w = word().flatMap({ Int($0) }), let h = word().flatMap({ Int($0) }), word() != nil {
    if films.isEmpty {
        rgb = [UInt8](repeating: 0, count: w * h * 3); big = [UInt8](repeating: 0, count: w * h * 4)
        let o = w > 1920 ? (1920, 1080) : (w, h); out = o; films = [try Film(args[1], .h264, o, o, max(6_000_000, 45_000_000 * o.0 * o.1 / (1920 * 1080)))]
    }
    guard rgb.withUnsafeMutableBytes({ read($0.baseAddress!, w * h * 3) }) else { break }
    var b: CVPixelBuffer?; CVPixelBufferPoolCreatePixelBuffer(nil, films[0].a.pixelBufferPool!, &b); let px = b!
    CVPixelBufferLockBaseAddress(px, [])
    rgb.withUnsafeMutableBytes { r in big.withUnsafeMutableBytes { m in
        var s = vImage_Buffer(data: r.baseAddress!, height: vImagePixelCount(h), width: vImagePixelCount(w), rowBytes: w * 3)
        var l = vImage_Buffer(data: m.baseAddress!, height: vImagePixelCount(h), width: vImagePixelCount(w), rowBytes: w * 4)
        var d = vImage_Buffer(data: CVPixelBufferGetBaseAddress(px)!, height: vImagePixelCount(out.1), width: vImagePixelCount(out.0), rowBytes: CVPixelBufferGetBytesPerRow(px))
        vImageConvert_RGB888toBGRA8888(&s, nil, 255, &l, false, vImage_Flags(kvImageNoFlags))
        vImageScale_ARGB8888(&l, &d, nil, vImage_Flags(kvImageHighQualityResampling))
    } }
    CVPixelBufferUnlockBaseAddress(px, [])
    for f in films { f.put(px, n) }
    n += 1
}
films.forEach { $0.end() }
print("film of \(n) frames")
