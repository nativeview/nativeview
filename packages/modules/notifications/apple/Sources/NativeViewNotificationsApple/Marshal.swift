import NativeViewNotificationsAppleCore
import NotificationsHybridAbi

/// Packs every string of a request into one contiguous UTF-8 buffer so the borrowed C view needs a
/// single allocation. Offset 0 holds a sentinel byte so a present-but-empty string still gets a
/// non-NULL pointer (`NULL` means absent).
private struct Utf8Arena {
    private(set) var bytes: [UInt8] = [0]

    mutating func add(_ s: String?) -> Range<Int>? {
        guard let s else { return nil }
        let start = bytes.count
        bytes.append(contentsOf: s.utf8)
        return start..<bytes.count
    }

    static func slice(_ r: Range<Int>?, _ base: UnsafePointer<UInt8>) -> NvNotificationsAppleStr {
        guard let r else { return NvNotificationsAppleStr(ptr: nil, len: 0) }
        return NvNotificationsAppleStr(ptr: base + r.lowerBound, len: r.count)
    }
}

private struct ActionRanges {
    let id, label: Range<Int>?
    let placeholder, submit: Range<Int>?
    let action: NotificationAction
}

/// Builds the borrowed `NvNotificationsAppleShowRequest` view of `request` for the duration of
/// `body`. Validation and sanitization happen once, in the shared C core.
func withAppleShowRequest<R>(
    _ request: NotificationRequest,
    _ body: (UnsafePointer<NvNotificationsAppleShowRequest>) -> R
) -> R {
    var arena = Utf8Arena()
    let id = arena.add(request.id), title = arena.add(request.title), text = arena.add(request.body)
    let subtitle = arena.add(request.subtitle), tag = arena.add(request.tag)
    let channel = arena.add(request.channelId), url = arena.add(request.url)
    let liveCompact = arena.add(request.live?.compactLabel)
    let actions = request.actions.map {
        ActionRanges(
            id: arena.add($0.id), label: arena.add($0.label),
            placeholder: arena.add($0.inputPlaceholder), submit: arena.add($0.submitLabel), action: $0
        )
    }
    let attachments = request.attachments.map { (arena.add($0.uri), arena.add($0.mimeType), $0.kind.rawValue) }
    let data = request.data.map { (arena.add($0.key), arena.add($0.value)) }
    let trigger = request.trigger.map {
        NvNotificationsAppleTrigger(
            value_i64: $0.valueI64, kind: $0.kind.rawValue, hour: $0.hour, minute: $0.minute,
            weekday: $0.weekday, repeats: $0.repeats ? 1 : 0
        )
    } ?? NvNotificationsAppleTrigger(value_i64: 0, kind: 0, hour: 0, minute: 0, weekday: 0, repeats: 0)

    return arena.bytes.withUnsafeBufferPointer { buf in
        let base = buf.baseAddress!
        let s = { (r: Range<Int>?) in Utf8Arena.slice(r, base) }
        let cActions = actions.map {
            NvNotificationsAppleAction(
                id: s($0.id), label: s($0.label), input_placeholder: s($0.placeholder),
                submit_label: s($0.submit), kind: $0.action.kind.rawValue,
                destructive: $0.action.destructive ? 1 : 0, foreground: $0.action.foreground ? 1 : 0
            )
        }
        let cAttachments = attachments.map { NvNotificationsAppleAttachment(uri: s($0.0), mime_type: s($0.1), kind: $0.2) }
        let cData = data.map { NvNotificationsAppleDataEntry(key: s($0.0), value: s($0.1)) }
        return cActions.withUnsafeBufferPointer { actBuf in
            cAttachments.withUnsafeBufferPointer { attBuf in
                cData.withUnsafeBufferPointer { dataBuf in
                    let cLive = request.live.map { lv in
                        NvNotificationsAppleLive(
                            rev: lv.rev,
                            compact_label: s(liveCompact),
                            timer_target_unix_ms: lv.timer?.targetUnixMs ?? 0,
                            dismiss_after_epoch_s: lv.dismissAfterEpochS ?? 0,
                            stale_after_epoch_s: lv.staleAfterEpochS ?? 0,
                            progress_value: lv.progress?.value ?? 0,
                            accent_rgba: lv.progress?.accentRgba ?? 0,
                            phase: lv.phase.rawValue,
                            has_progress: lv.progress != nil ? 1 : 0,
                            progress_indeterminate: (lv.progress != nil && lv.progress?.value == nil) ? 1 : 0,
                            has_accent: lv.progress?.accentRgba != nil ? 1 : 0,
                            has_timer: lv.timer != nil ? 1 : 0,
                            timer_count_down: lv.timer?.countDown == true ? 1 : 0,
                            has_dismiss_after: lv.dismissAfterEpochS != nil ? 1 : 0,
                            has_stale_after: lv.staleAfterEpochS != nil ? 1 : 0
                        )
                    }
                    var req = NvNotificationsAppleShowRequest(
                        id: s(id), title: s(title), body: s(text), subtitle: s(subtitle), tag: s(tag),
                        channel_id: s(channel), url: s(url),
                        actions: actBuf.baseAddress, action_count: actBuf.count,
                        attachments: attBuf.baseAddress, attachment_count: attBuf.count,
                        data: dataBuf.baseAddress, data_count: dataBuf.count,
                        trigger: trigger,
                        badge: request.badge ?? 0, has_badge: request.badge != nil ? 1 : 0,
                        urgency: request.urgency.rawValue, silent: request.silent ? 1 : 0,
                        live: nil
                    )
                    if var cLive {
                        return withUnsafePointer(to: &cLive) { livePtr in
                            req.live = livePtr
                            return body(&req)
                        }
                    }
                    return body(&req)
                }
            }
        }
    }
}
