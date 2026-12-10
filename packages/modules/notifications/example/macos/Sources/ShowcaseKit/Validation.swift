import Foundation
import NativeViewNotificationsApple
import NotificationsPolicy

/// Single-sourced notification policy caps read directly from `nv_notifications_policy.generated.h`.
public enum NotificationsPolicyLimits {
    public static let maxPendingEvents = Int(NV_MAX_NOTIFICATION_PENDING_EVENTS)
    public static let maxActions = Int(NV_MAX_NOTIFICATION_ACTIONS)
    public static let maxActionIdBytes = Int(NV_MAX_NOTIFICATION_ACTION_ID_BYTES)
    public static let maxIdBytes = Int(NV_MAX_NOTIFICATION_ID_BYTES)
    public static let maxTitleBytes = Int(NV_MAX_NOTIFICATION_TITLE_BYTES)
    public static let maxBodyBytes = Int(NV_MAX_NOTIFICATION_BODY_BYTES)
    public static let maxSubtitleBytes = Int(NV_MAX_NOTIFICATION_SUBTITLE_BYTES)
    public static let maxTagBytes = Int(NV_MAX_NOTIFICATION_TAG_BYTES)
    public static let maxActionLabelBytes = Int(NV_MAX_NOTIFICATION_ACTION_LABEL_BYTES)
}

/// Validates a notification identifier against the canonical C11 `nv_notif_validate_id` validator.
public func validateNotificationIdWithC11(_ id: String) -> String? {
    let bytes = Array(id.utf8)
    let ok = bytes.withUnsafeBufferPointer { buf in
        nv_notif_validate_id(buf.baseAddress, buf.count) != 0
    }
    if ok {
        return nil
    }
    if bytes.isEmpty || bytes.count > NotificationsPolicyLimits.maxIdBytes {
        return "ID must be 1..\(NotificationsPolicyLimits.maxIdBytes) UTF-8 bytes (got \(bytes.count))."
    }
    return "ID must not contain whitespace, control, bidi, or invisible characters."
}

/// Validates `request` against the canonical C11 `nv_notif_validate_show_fields` and per-field
/// helpers in `validation.h` / `nv_notifications_policy.generated.h`, returning human-readable
/// rejection reasons (empty when valid).
public func validateNotificationRequestWithC11(_ request: NotificationRequest) -> [String] {
    var errors: [String] = []

    if let idErr = validateNotificationIdWithC11(request.id) {
        errors.append(idErr)
    }

    let titleBytes = Array(request.title.utf8)
    let titleOk = titleBytes.withUnsafeBufferPointer { buf in
        nv_notif_validate_text(buf.baseAddress, buf.count, NotificationsPolicyLimits.maxTitleBytes, 1) != 0
    }
    if !titleOk {
        if titleBytes.count > NotificationsPolicyLimits.maxTitleBytes {
            errors.append("Title exceeds \(NotificationsPolicyLimits.maxTitleBytes) UTF-8 bytes (got \(titleBytes.count)).")
        } else {
            errors.append("Title must contain visible text and no NUL bytes.")
        }
    }

    let bodyBytes = Array(request.body.utf8)
    let bodyOk = bodyBytes.withUnsafeBufferPointer { buf in
        nv_notif_validate_text(buf.baseAddress, buf.count, NotificationsPolicyLimits.maxBodyBytes, 0) != 0
    }
    if !bodyOk {
        errors.append("Body must be <= \(NotificationsPolicyLimits.maxBodyBytes) UTF-8 bytes without NUL bytes (got \(bodyBytes.count)).")
    }

    let subtitleBytes: [UInt8]
    if let subtitle = request.subtitle {
        subtitleBytes = Array(subtitle.utf8)
        let subOk = subtitleBytes.withUnsafeBufferPointer { buf in
            nv_notif_validate_text(buf.baseAddress, buf.count, NotificationsPolicyLimits.maxSubtitleBytes, 0) != 0
        }
        if !subOk {
            errors.append("Subtitle must be <= \(NotificationsPolicyLimits.maxSubtitleBytes) UTF-8 bytes without NUL bytes (got \(subtitleBytes.count)).")
        }
    } else {
        subtitleBytes = []
    }

    let tagBytes: [UInt8]
    if let tag = request.tag {
        tagBytes = Array(tag.utf8)
        let tagOk = tagBytes.withUnsafeBufferPointer { buf in
            nv_notif_validate_tag(buf.baseAddress, buf.count) != 0
        }
        if !tagOk {
            if tagBytes.isEmpty || tagBytes.count > NotificationsPolicyLimits.maxTagBytes {
                errors.append("Tag must be 1..\(NotificationsPolicyLimits.maxTagBytes) UTF-8 bytes when set (got \(tagBytes.count)).")
            } else {
                errors.append("Tag must not contain whitespace, control, bidi, or invisible characters.")
            }
        }
    } else {
        tagBytes = []
    }

    if request.actions.count > NotificationsPolicyLimits.maxActions {
        errors.append("Action buttons exceed limit of \(NotificationsPolicyLimits.maxActions) (got \(request.actions.count)).")
    }

    var flatActions: [UInt8] = []
    var actionOffsets: [Int] = []
    var actionLens: [Int] = []
    for (idx, action) in request.actions.enumerated() {
        let idBytes = Array(action.id.utf8)
        let idOk = idBytes.withUnsafeBufferPointer { buf in
            nv_notif_validate_identifier(buf.baseAddress, buf.count, NotificationsPolicyLimits.maxActionIdBytes) != 0
        }
        if !idOk {
            errors.append("Action #\(idx + 1) ID must be 1..\(NotificationsPolicyLimits.maxActionIdBytes) UTF-8 bytes without whitespace, control, bidi, or invisible characters.")
        }
        if request.actions[..<idx].contains(where: { $0.id == action.id }) {
            errors.append("Action #\(idx + 1) ID \"\(action.id)\" is not unique.")
        }
        let bytes = Array(action.label.utf8)
        let labelOk = bytes.withUnsafeBufferPointer { buf in
            nv_notif_validate_text(buf.baseAddress, buf.count, NotificationsPolicyLimits.maxActionLabelBytes, 1) != 0
        }
        if !labelOk {
            if bytes.count > NotificationsPolicyLimits.maxActionLabelBytes {
                errors.append("Action #\(idx + 1) exceeds \(NotificationsPolicyLimits.maxActionLabelBytes) UTF-8 bytes (got \(bytes.count)).")
            } else {
                errors.append("Action #\(idx + 1) must contain visible text and no NUL bytes.")
            }
        }
        actionOffsets.append(flatActions.count)
        actionLens.append(bytes.count)
        flatActions.append(contentsOf: bytes)
    }

    let idBytes = Array(request.id.utf8)
    let overallOk: Bool = idBytes.withUnsafeBufferPointer { idBuf in
        titleBytes.withUnsafeBufferPointer { titleBuf in
            bodyBytes.withUnsafeBufferPointer { bodyBuf in
                subtitleBytes.withUnsafeBufferPointer { subBuf in
                    tagBytes.withUnsafeBufferPointer { tagBuf in
                        flatActions.withUnsafeBufferPointer { flatBuf in
                            var ptrs: [UnsafePointer<UInt8>?] = []
                            ptrs.reserveCapacity(actionOffsets.count)
                            for i in 0..<actionOffsets.count {
                                if actionLens[i] > 0, let base = flatBuf.baseAddress {
                                    ptrs.append(base.advanced(by: actionOffsets[i]))
                                } else {
                                    ptrs.append(nil)
                                }
                            }
                            return ptrs.withUnsafeBufferPointer { ptrsBuf in
                                actionLens.withUnsafeBufferPointer { lensBuf in
                                    nv_notif_validate_show_fields(
                                        idBuf.baseAddress,
                                        idBuf.count,
                                        titleBuf.baseAddress,
                                        titleBuf.count,
                                        bodyBuf.baseAddress,
                                        bodyBuf.count,
                                        request.subtitle == nil ? nil : subBuf.baseAddress,
                                        request.subtitle == nil ? 0 : subBuf.count,
                                        request.tag == nil ? nil : tagBuf.baseAddress,
                                        request.tag == nil ? 0 : tagBuf.count,
                                        ptrsBuf.isEmpty ? nil : ptrsBuf.baseAddress,
                                        lensBuf.isEmpty ? nil : lensBuf.baseAddress,
                                        lensBuf.count
                                    ) != 0
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if !overallOk && errors.isEmpty {
        errors.append("Notification payload rejected by C11 policy validator.")
    }
    return errors
}
