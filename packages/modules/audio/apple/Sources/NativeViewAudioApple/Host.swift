@preconcurrency import AVFoundation
import CNvAbi
import Foundation
import MediaPlayer
import NativeViewHost
import NativeViewHostAbi
@preconcurrency import Speech

/// Apple AVAudioEngine, MPNowPlayingInfoCenter, and SFSpeechRecognizer provider.
public final class AppleAudioHost: AudioProvider, @unchecked Sendable {
    public typealias Done<T> = @Sendable (Result<T, DirectError>) -> Void
    private final class Clip {
        let buffer: AVAudioPCMBuffer; let player = AVAudioPlayerNode(); let timePitch = AVAudioUnitTimePitch(); let durationMs: UInt32
        var positionMs: UInt32 = 0; var rate: Float = 1; var volume: Float = 1; var looping = false
        var state: PlaybackState = .idle; var startTime: TimeInterval = 0; var startOffsetMs: UInt32 = 0
        init(buffer: AVAudioPCMBuffer, durationMs: UInt32) { self.buffer = buffer; self.durationMs = durationMs }
    }
    private let lock = NSLock(); private let capLock = NSLock(); private let engine = AVAudioEngine()
    private var clips: [UInt32: Clip] = [:]; private var nextId: UInt32 = 1
    private var capturing = false; private var capStarting = false; private var capActive = false
    private var capRate: UInt32 = 16_000; private var capPcm = Data(); private var lastMeter: TimeInterval = 0; private var meterSec: TimeInterval = 0.05
    private var speechEngine: AVAudioEngine?; private var speechReq: SFSpeechAudioBufferRecognitionRequest?; private var speechTask: SFSpeechRecognitionTask?
    private var remoteTargets: [(MPRemoteCommand, Any)] = []
    private let onRemote: @Sendable (RemoteCommandEvent) -> Void
    private let onMeter: @Sendable (MeterReading) -> Void
    private let onSpeech: @Sendable (SpeechResult) -> Void

    public init(onRemote: @escaping @Sendable (RemoteCommandEvent) -> Void = { _ in },
                onMeter: @escaping @Sendable (MeterReading) -> Void = { _ in },
                onSpeech: @escaping @Sendable (SpeechResult) -> Void = { _ in }) {
        self.onRemote = onRemote; self.onMeter = onMeter; self.onSpeech = onSpeech
        let c = MPRemoteCommandCenter.shared()
        let bind: (MPRemoteCommand, RemoteCommand) -> Void = { cmd, kind in
            self.remoteTargets.append((cmd, cmd.addTarget { _ in onRemote(RemoteCommandEvent(positionMs: 0, command: kind, hasPosition: false, reserved: 0)); return .success }))
        }
        bind(c.playCommand, .play); bind(c.pauseCommand, .pause); bind(c.togglePlayPauseCommand, .togglePlayPause)
        bind(c.stopCommand, .stop); bind(c.nextTrackCommand, .nextTrack); bind(c.previousTrackCommand, .previousTrack)
        remoteTargets.append((c.changePlaybackPositionCommand, c.changePlaybackPositionCommand.addTarget { ev in
            let ms = UInt32(max(0.0, ((ev as? MPChangePlaybackPositionCommandEvent)?.positionTime ?? 0.0) * 1000.0))
            onRemote(RemoteCommandEvent(positionMs: ms, command: .seekTo, hasPosition: true, reserved: 0)); return .success
        }))
    }

    deinit {
        for (cmd, tok) in remoteTargets { cmd.removeTarget(tok) }
        if capturing || capStarting { engine.inputNode.removeTap(onBus: 0) }
        speechEngine?.inputNode.removeTap(onBus: 0); speechReq?.endAudio(); speechTask?.cancel()
        engine.stop(); speechEngine?.stop()
    }

    public static func install() {
        let hub = NvLocalEventHub(); let z = NvSurfaceToken(surface_id: 0, reload_gen: 0)
        let host = AppleAudioHost(
            onRemote: { _ = AudioHostRegistration.emitRemoteCommand(sink: hub.directEventSink, target: z, event: $0) },
            onMeter: { _ = AudioHostRegistration.emitCaptureMeter(sink: hub.directEventSink, target: z, reading: $0) },
            onSpeech: { _ = AudioHostRegistration.emitSpeechResult(sink: hub.directEventSink, target: z, result: $0) }
        )
        NvServiceRegistry.shared.registerEventTransport(hub, for: AudioDirectConstants.serviceId)
        NvServiceRegistry.shared.registerProvider(host, for: AudioDirectConstants.serviceId)
    }

    private static func requestMicAccess(_ done: @escaping @Sendable (Bool) -> Void) {
        #if os(iOS) || os(visionOS)
        AVAudioSession.sharedInstance().requestRecordPermission { done($0) }
        #else
        let st = AVCaptureDevice.authorizationStatus(for: .audio)
        if st == .authorized { done(true) } else if st == .notDetermined { AVCaptureDevice.requestAccess(for: .audio) { done($0) } } else { done(false) }
        #endif
    }

    private static func activateSession(forCapture: Bool) throws {
        #if os(iOS) || os(visionOS)
        let s = AVAudioSession.sharedInstance()
        try s.setCategory(forCapture ? .playAndRecord : .playback, mode: .default, options: forCapture ? [.defaultToSpeaker] : []); try s.setActive(true)
        #else
        _ = forCapture
        #endif
    }

    public func capabilities(surface: NvSurfaceToken) throws -> AudioCapabilities {
        AudioCapabilities(playback: true, rateControl: true, nowPlaying: true, micCapture: true, speechToText: SFSpeechRecognizer()?.isAvailable ?? false)
    }

    private func decodeBuffer(data: [UInt8], format: AudioFormat) throws -> AVAudioPCMBuffer {
        guard !data.isEmpty else { throw DirectError.status(ModStatus.invalidArg.rawValue) }
        if format == .pcmI16 || format == .pcmF32 {
            let bps = format == .pcmI16 ? 2 : 4
            guard data.count % bps == 0, let fmt = AVAudioFormat(standardFormatWithSampleRate: 48_000, channels: 1),
                  let buf = AVAudioPCMBuffer(pcmFormat: fmt, frameCapacity: AVAudioFrameCount(data.count / bps)), let dst = buf.floatChannelData?[0]
            else { throw DirectError.status(ModStatus.codec.rawValue) }
            let frames = data.count / bps; buf.frameLength = AVAudioFrameCount(frames)
            data.withUnsafeBytes { raw in
                for i in 0..<frames {
                    if format == .pcmI16 {
                        dst[i] = max(-1.0, min(1.0, Float(Int16(bitPattern: UInt16(raw[i * 2]) | (UInt16(raw[i * 2 + 1]) << 8))) / 32768.0))
                    } else {
                        let bits = UInt32(raw[i * 4]) | (UInt32(raw[i * 4 + 1]) << 8) | (UInt32(raw[i * 4 + 2]) << 16) | (UInt32(raw[i * 4 + 3]) << 24)
                        let v = Float(bitPattern: bits); dst[i] = v.isFinite ? max(-1.0, min(1.0, v)) : 0.0
                    }
                }
            }
            return buf
        }
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("nv-audio-\(UUID().uuidString).dat")
        try Data(data).write(to: url); defer { try? FileManager.default.removeItem(at: url) }
        let file = try AVAudioFile(forReading: url)
        guard let buf = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: AVAudioFrameCount(file.length)) else { throw DirectError.status(ModStatus.codec.rawValue) }
        try file.read(into: buf); return buf
    }

    public func loadClip(surface: NvSurfaceToken, data: [UInt8], format: AudioFormat) throws -> UInt32 {
        let buf = try decodeBuffer(data: data, format: format)
        let durMs = UInt32((Double(buf.frameLength) / max(1.0, buf.format.sampleRate)) * 1000.0)
        return lock.withLock {
            let wasRunning = engine.isRunning; if wasRunning { engine.pause() }
            let clip = Clip(buffer: buf, durationMs: durMs)
            engine.attach(clip.player); engine.attach(clip.timePitch)
            engine.connect(clip.player, to: clip.timePitch, format: buf.format)
            engine.connect(clip.timePitch, to: engine.mainMixerNode, format: buf.format)
            if wasRunning { try? engine.start() }
            let id = nextId; nextId = nextId == UInt32.max ? 1 : nextId + 1; clips[id] = clip; return id
        }
    }

    public func unloadClip(surface: NvSurfaceToken, clipId: UInt32) throws {
        try lock.withLock {
            guard let c = clips.removeValue(forKey: clipId) else { throw DirectError.status(ModStatus.notFound.rawValue) }
            let wasRunning = engine.isRunning; if wasRunning { engine.pause() }
            c.player.stop(); engine.detach(c.player); engine.detach(c.timePitch)
            if wasRunning && (capturing || capStarting || !clips.isEmpty) { try? engine.start() }
        }
    }

    private func scheduleLocked(_ clip: Clip, fromMs: UInt32) throws {
        try Self.activateSession(forCapture: capturing || capStarting || speechEngine != nil)
        if !engine.isRunning { try engine.start() }
        clip.player.stop()
        let start = min(AVAudioFramePosition(Double(fromMs) * clip.buffer.format.sampleRate / 1000.0), AVAudioFramePosition(clip.buffer.frameLength))
        let rem = AVAudioFrameCount(max(0, AVAudioFramePosition(clip.buffer.frameLength) - start))
        if rem > 0, let slice = AVAudioPCMBuffer(pcmFormat: clip.buffer.format, frameCapacity: rem) {
            slice.frameLength = rem; let ch = Int(clip.buffer.format.channelCount)
            if let s = clip.buffer.floatChannelData, let d = slice.floatChannelData {
                for i in 0..<ch { memcpy(d[i], s[i].advanced(by: Int(start)), Int(rem) * MemoryLayout<Float>.size) }
            } else if let s = clip.buffer.int16ChannelData, let d = slice.int16ChannelData {
                for i in 0..<ch { memcpy(d[i], s[i].advanced(by: Int(start)), Int(rem) * MemoryLayout<Int16>.size) }
            } else {
                let bpf = Int(clip.buffer.format.streamDescription.pointee.mBytesPerFrame)
                let src = UnsafeMutableAudioBufferListPointer(clip.buffer.mutableAudioBufferList), dst = UnsafeMutableAudioBufferListPointer(slice.mutableAudioBufferList)
                for i in 0..<min(src.count, dst.count) { if let sp = src[i].mData, let dp = dst[i].mData { memcpy(dp, sp.advanced(by: Int(start) * bpf), Int(rem) * bpf) } }
            }
            clip.player.scheduleBuffer(slice, at: nil, options: clip.looping ? .loops : [])
        }
        clip.timePitch.rate = clip.rate; clip.player.volume = clip.volume; clip.startOffsetMs = fromMs
        clip.startTime = ProcessInfo.processInfo.systemUptime; clip.player.play(); clip.state = .playing
    }

    private func posLocked(_ clip: Clip) -> UInt32 {
        guard clip.state == .playing else { return clip.positionMs }
        let ms = UInt32(min(Double(UInt32.max), Double(clip.startOffsetMs) + max(0.0, (ProcessInfo.processInfo.systemUptime - clip.startTime) * Double(clip.rate) * 1000.0)))
        return clip.durationMs > 0 ? (clip.looping ? ms % clip.durationMs : min(ms, clip.durationMs)) : ms
    }

    public func play(surface: NvSurfaceToken, clipId: UInt32, volume: Float, rate: Float, looping: Bool) throws {
        guard volume.isFinite, volume >= 0, volume <= 1, rate.isFinite, rate >= 0.25, rate <= 4 else { throw DirectError.status(ModStatus.invalidArg.rawValue) }
        try lock.withLock { guard let c = clips[clipId] else { throw DirectError.status(ModStatus.notFound.rawValue) }; c.volume = volume; c.rate = rate; c.looping = looping; try scheduleLocked(c, fromMs: c.state == .ended ? 0 : c.positionMs) }
    }
    public func pause(surface: NvSurfaceToken, clipId: UInt32) throws {
        try lock.withLock { guard let c = clips[clipId] else { throw DirectError.status(ModStatus.notFound.rawValue) }; if c.state == .playing { c.positionMs = posLocked(c); c.player.pause(); c.state = .paused } }
    }
    public func stop(surface: NvSurfaceToken, clipId: UInt32) throws {
        try lock.withLock { guard let c = clips[clipId] else { throw DirectError.status(ModStatus.notFound.rawValue) }; c.player.stop(); c.positionMs = 0; c.state = .stopped }
    }
    public func seek(surface: NvSurfaceToken, clipId: UInt32, positionMs: UInt32) throws {
        try lock.withLock { guard let c = clips[clipId] else { throw DirectError.status(ModStatus.notFound.rawValue) }; c.positionMs = c.durationMs > 0 ? min(positionMs, c.durationMs) : positionMs; if c.state == .playing { try scheduleLocked(c, fromMs: c.positionMs) } }
    }
    public func setRate(surface: NvSurfaceToken, clipId: UInt32, rate: Float) throws {
        guard rate.isFinite, rate >= 0.25, rate <= 4 else { throw DirectError.status(ModStatus.invalidArg.rawValue) }
        try lock.withLock { guard let c = clips[clipId] else { throw DirectError.status(ModStatus.notFound.rawValue) }; if c.state == .playing { c.startOffsetMs = posLocked(c); c.startTime = ProcessInfo.processInfo.systemUptime }; c.rate = rate; c.timePitch.rate = rate }
    }
    public func setVolume(surface: NvSurfaceToken, clipId: UInt32, volume: Float) throws {
        guard volume.isFinite, volume >= 0, volume <= 1 else { throw DirectError.status(ModStatus.invalidArg.rawValue) }
        try lock.withLock { guard let c = clips[clipId] else { throw DirectError.status(ModStatus.notFound.rawValue) }; c.volume = volume; c.player.volume = volume }
    }
    public func playbackStatus(surface: NvSurfaceToken, clipId: UInt32) throws -> PlaybackStatus {
        try lock.withLock { guard let c = clips[clipId] else { throw DirectError.status(ModStatus.notFound.rawValue) }; return PlaybackStatus(clipId: clipId, positionMs: posLocked(c), durationMs: c.durationMs, rate: c.rate, volume: c.volume, state: c.state, looping: c.looping, reserved: 0) }
    }
    public func setNowPlaying(surface: NvSurfaceToken, metadata: NowPlayingMetadata) throws {
        guard !metadata.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { throw DirectError.status(ModStatus.invalidArg.rawValue) }
        MPNowPlayingInfoCenter.default().nowPlayingInfo = [MPMediaItemPropertyTitle: metadata.title, MPMediaItemPropertyArtist: metadata.artist, MPMediaItemPropertyAlbumTitle: metadata.album, MPMediaItemPropertyPlaybackDuration: Double(metadata.durationMs) / 1000, MPNowPlayingInfoPropertyPlaybackRate: metadata.playing ? Double(metadata.rate) : 0, MPNowPlayingInfoPropertyElapsedPlaybackTime: Double(metadata.elapsedMs) / 1000]
    }
    public func clearNowPlaying(surface: NvSurfaceToken) throws { MPNowPlayingInfoCenter.default().nowPlayingInfo = nil }

    public func startCapture(surface: NvSurfaceToken, requestId: UInt64, config: CaptureConfig, completion: @escaping Done<Void>) {
        guard config.channels >= 1 && config.channels <= 2 else { completion(.failure(.status(ModStatus.invalidArg.rawValue))); return }
        Self.requestMicAccess { [weak self] granted in
            guard let self else { completion(.failure(.status(ModStatus.cancelled.rawValue))); return }
            guard granted else { completion(.failure(.status(ModStatus.permissionDenied.rawValue))); return }
            let reserved = self.lock.withLock { guard !self.capturing && !self.capStarting else { return false }; self.capStarting = true; return true }
            guard reserved else { completion(.failure(.status(ModStatus.invalidArg.rawValue))); return }
            var tapInstalled = false; let input = self.engine.inputNode
            do {
                try Self.activateSession(forCapture: true)
                let fmt = input.outputFormat(forBus: 0)
                guard fmt.sampleRate > 0 && fmt.channelCount > 0 else { throw DirectError.status(ModStatus.ioError.rawValue) }
                self.capLock.withLock { self.capActive = true; self.capRate = UInt32(fmt.sampleRate); self.capPcm.removeAll(keepingCapacity: true); self.meterSec = max(0.016, Double(config.meterIntervalMs) / 1000.0); self.lastMeter = 0 }
                input.installTap(onBus: 0, bufferSize: 1024, format: fmt) { [weak self] buf, _ in
                    guard let self, let ch = buf.floatChannelData else { return }
                    let n = Int(buf.frameLength); var sum = 0.0; var peak: Float = 0; var clip = false; var chunk = Data(capacity: n * 2)
                    for i in 0..<n { let s = max(-1.0, min(1.0, ch[0][i])); let a = abs(s); if a >= 0.999 { clip = true }; if a > peak { peak = a }; sum += Double(s * s); var pcm = Int16(s * 32767.0).littleEndian; withUnsafeBytes(of: &pcm) { chunk.append(contentsOf: $0) } }
                    let now = ProcessInfo.processInfo.systemUptime
                    let meter: MeterReading? = self.capLock.withLock {
                        guard self.capActive else { return nil }; self.capPcm.append(chunk)
                        guard now - self.lastMeter >= self.meterSec else { return nil }; self.lastMeter = now
                        return MeterReading(rms: Float(sqrt(sum / Double(max(1, n)))), peak: peak, durationMs: UInt32((UInt64(self.capPcm.count / 2) * 1000) / UInt64(max(1, self.capRate))), clipped: clip, reserved0: 0, reserved1: 0)
                    }
                    if let meter { self.onMeter(meter) }
                }
                tapInstalled = true
                try self.lock.withLock { if !self.engine.isRunning { try self.engine.start() }; self.capStarting = false; self.capturing = true }
                completion(.success(()))
            } catch {
                self.capLock.withLock { self.capActive = false }
                if tapInstalled { input.removeTap(onBus: 0) }
                self.lock.withLock { self.capStarting = false; self.capturing = false }; completion(.failure(.status(ModStatus.ioError.rawValue)))
            }
        }
    }

    public func stopCapture(surface: NvSurfaceToken, requestId: UInt64, completion: @escaping Done<CapturedAudio>) {
        guard lock.withLock({ guard capturing else { return false }; capturing = false; return true }) else { completion(.failure(.status(ModStatus.invalidArg.rawValue))); return }
        capLock.withLock { capActive = false }; engine.inputNode.removeTap(onBus: 0)
        let out: CapturedAudio = capLock.withLock { let bytes = [UInt8](capPcm); capPcm.removeAll(); return CapturedAudio(format: .pcmI16, sampleRate: capRate, channels: 1, durationMs: UInt32((UInt64(bytes.count / 2) * 1000) / UInt64(max(1, capRate))), data: bytes) }
        completion(.success(out))
    }

    public func startSpeech(surface: NvSurfaceToken, requestId: UInt64, config: SpeechConfig, completion: @escaping Done<Void>) {
        guard !lock.withLock({ speechTask != nil || speechEngine != nil }) else { completion(.failure(.status(ModStatus.invalidArg.rawValue))); return }
        let loc = config.locale.isEmpty ? Locale.current : Locale(identifier: config.locale)
        guard let rec = SFSpeechRecognizer(locale: loc), rec.isAvailable else { completion(.failure(.status(ModStatus.unsupported.rawValue))); return }
        if config.onDeviceOnly && !rec.supportsOnDeviceRecognition { completion(.failure(.status(ModStatus.unsupported.rawValue))); return }
        SFSpeechRecognizer.requestAuthorization { [weak self] auth in
            guard auth == .authorized else { completion(.failure(.status(ModStatus.permissionDenied.rawValue))); return }
            Self.requestMicAccess { [weak self] micOk in
                guard let self, micOk else { completion(.failure(.status(ModStatus.permissionDenied.rawValue))); return }
                let req = SFSpeechAudioBufferRecognitionRequest(); req.shouldReportPartialResults = config.interimResults; req.requiresOnDeviceRecognition = config.onDeviceOnly
                let sEng = AVAudioEngine(); let input = sEng.inputNode; var tapInstalled = false
                do {
                    try Self.activateSession(forCapture: true)
                    let fmt = input.outputFormat(forBus: 0); guard fmt.sampleRate > 0 && fmt.channelCount > 0 else { throw DirectError.status(ModStatus.ioError.rawValue) }
                    input.installTap(onBus: 0, bufferSize: 1024, format: fmt) { b, _ in req.append(b) }; tapInstalled = true; try sEng.start()
                    let task = rec.recognitionTask(with: req) { [weak self] res, _ in
                        guard let self, let res else { return }; if res.isFinal { try? self.stopSpeech(surface: surface) }
                        self.onSpeech(SpeechResult(transcript: res.bestTranscription.formattedString, confidence: res.bestTranscription.segments.last?.confidence ?? 0, isFinal: res.isFinal, status: res.isFinal ? .final : .listening))
                    }
                    let ok: Bool = self.lock.withLock { guard self.speechTask == nil && self.speechEngine == nil else { return false }; self.speechEngine = sEng; self.speechReq = req; self.speechTask = task; return true }
                    if ok { completion(.success(())) } else { input.removeTap(onBus: 0); sEng.stop(); req.endAudio(); task.cancel(); completion(.failure(.status(ModStatus.invalidArg.rawValue))) }
                } catch { if tapInstalled { input.removeTap(onBus: 0) }; sEng.stop(); completion(.failure(.status(ModStatus.ioError.rawValue))) }
            }
        }
    }

    public func stopSpeech(surface: NvSurfaceToken) throws {
        lock.withLock { speechEngine?.inputNode.removeTap(onBus: 0); speechEngine?.stop(); speechReq?.endAudio(); speechTask?.cancel(); speechEngine = nil; speechReq = nil; speechTask = nil }
    }
}
