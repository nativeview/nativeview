package io.github.nativeview.notifications

import io.github.nativeview.hybrid.LiveNotification
import io.github.nativeview.hybrid.LiveProgress
import io.github.nativeview.hybrid.LiveProgressIcons
import io.github.nativeview.hybrid.LiveProgressMilestone
import io.github.nativeview.hybrid.LiveProgressSegment
import io.github.nativeview.hybrid.LiveTimer
import io.github.nativeview.hybrid.NotificationAction
import io.github.nativeview.hybrid.NotificationAttachment
import io.github.nativeview.hybrid.NotificationChannelSpec
import io.github.nativeview.hybrid.NotificationDataEntry
import io.github.nativeview.hybrid.NotificationEventKind
import io.github.nativeview.hybrid.NotificationEventRecord
import io.github.nativeview.hybrid.NotificationRequest
import io.github.nativeview.hybrid.NotificationTrigger
import io.github.nativeview.hybrid.PushMessageRecord

/** Maps a generated [NotificationRequest] onto the Java [NotificationContent] posted by [NativeNotificationsHost]. */
fun NotificationRequest.toContent(): NotificationContent =
    NotificationContent.builder(id, title)
        .body(body)
        .subtitle(subtitle)
        .tag(tag)
        .channelId(channelId)
        .urgency(urgency.rawValue)
        .silent(silent)
        // `badge` is a `u32` carried in a Kotlin `Int`: values above `Int.MAX_VALUE` arrive negative.
        // Read it unsigned and saturate to the largest Android badge.
        .badge(badge?.let { (it.toLong() and 0xFFFF_FFFFL).coerceAtMost(Int.MAX_VALUE.toLong()).toInt() })
        .url(url)
        .trigger(trigger?.toContent())
        .actions(actions.map(NotificationAction::toContent))
        .attachments(attachments.map(NotificationAttachment::toContent))
        .data(data.map(NotificationDataEntry::toContent))
        .live(live?.toContent())
        .build()

fun LiveNotification.toContent(): NotificationContent.Live =
    NotificationContent.Live(
        phase.rawValue,
        rev,
        compactLabel,
        progress?.toContent(),
        timer?.toContent(),
        staleAfterEpochS,
        dismissAfterEpochS,
        kind,
        stateBytes,
    )

fun LiveProgress.toContent(): NotificationContent.LiveProgress =
    NotificationContent.LiveProgress(
        value,
        accentRgba,
        segments.map(LiveProgressSegment::toContent),
        milestones.map(LiveProgressMilestone::toContent),
        fillByProgress,
        icons?.toContent(),
    )

fun LiveProgressSegment.toContent(): NotificationContent.LiveSegment =
    NotificationContent.LiveSegment(length, colorRgba)

fun LiveProgressMilestone.toContent(): NotificationContent.LiveMilestone =
    NotificationContent.LiveMilestone(position, colorRgba)

fun LiveProgressIcons.toContent(): NotificationContent.LiveIcons =
    NotificationContent.LiveIcons(tracker, start, end)

fun LiveTimer.toContent(): NotificationContent.LiveTimer =
    NotificationContent.LiveTimer(targetUnixMs, countDown)

fun NotificationTrigger.toContent(): NotificationContent.Trigger =
    NotificationContent.Trigger(kind.rawValue, valueI64, hour, minute, weekday, repeats, exact)

fun NotificationAction.toContent(): NotificationContent.Action =
    NotificationContent.Action(id, label, kind.rawValue, destructive, foreground, inputPlaceholder, submitLabel)

fun NotificationAttachment.toContent(): NotificationContent.Attachment =
    NotificationContent.Attachment(uri, kind.rawValue, mimeType)

fun NotificationDataEntry.toContent(): NotificationContent.DataEntry = NotificationContent.DataEntry(key, value)

fun NotificationContent.DataEntry.toHybrid(): NotificationDataEntry = NotificationDataEntry(key = key, value = value)

fun NotificationChannelSpec.toSpec(): NotificationChannels.Spec =
    NotificationChannels.Spec(id, name, description, urgency.rawValue, silent, vibration, showBadge, groupId)

/** Maps a polled/pushed Java [NotificationEvents.Record] onto [NotificationEventRecord]. */
fun NotificationEvents.Record.toHybridRecord(): NotificationEventRecord =
    NotificationEventRecord(
        kind = NotificationEventKind.fromRaw(kind),
        id = id,
        actionId = actionId,
        actionIndex = actionIndex,
        replyText = replyText,
        url = url,
        data = data.map(NotificationContent.DataEntry::toHybrid),
        isRemote = isRemote,
        foreground = foreground,
    )

/** Maps a Java [NotificationEvents.PushMessage] onto [PushMessageRecord]. */
fun NotificationEvents.PushMessage.toHybridRecord(): PushMessageRecord =
    PushMessageRecord(
        id = id,
        title = title,
        body = body,
        url = url,
        silent = silent,
        data = data.map(NotificationContent.DataEntry::toHybrid),
        receivedUnixMs = receivedUnixMs,
    )
