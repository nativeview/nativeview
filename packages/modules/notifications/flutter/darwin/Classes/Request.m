#import "Request.h"

#if !__has_feature(objc_arc)
#error "Request.m requires ARC (-fobjc-arc)"
#endif

int32_t nvShowWireRequest(NvNotificationsAppleHost *core, id args) {
    const uint8_t *ptr = NULL;
    size_t len = 0u;
    NvHybridNotificationRequestDecodeView req;
    if (!nvArgBytes(args, &ptr, &len) || !nv_hybrid_notifications_decode_notification_request_exact(ptr, len, &req)) {
        return NV_MOD_CODEC;
    }
    if (req.actions.count > (uint32_t)NV_MAX_NOTIFICATION_ACTIONS ||
        req.attachments.count > (uint32_t)NV_MAX_NOTIFICATION_ATTACHMENTS ||
        req.data.count > (uint32_t)NV_MAX_NOTIFICATION_DATA_ENTRIES) {
        return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
    }

    NvNotificationsAppleAction actions[NV_MAX_NOTIFICATION_ACTIONS];
    NvNotificationsAppleAttachment attachments[NV_MAX_NOTIFICATION_ATTACHMENTS];
    NvNotificationsAppleDataEntry data[NV_MAX_NOTIFICATION_DATA_ENTRIES];
    NvC11WireReader items;
    uint32_t count = 0u;

    if (!nv_hybrid_notifications_notification_request_actions_iter_init(&req, &items, &count)) return NV_MOD_CODEC;
    for (uint32_t i = 0u; i < count; ++i) {
        NvHybridNotificationActionView a;
        if (!nv_hybrid_notifications_notification_request_actions_iter_next(&items, &a)) return NV_MOD_CODEC;
        actions[i] = (NvNotificationsAppleAction){
            .id = nvAppleStr(a.id),
            .label = nvAppleStr(a.label),
            .input_placeholder = nvAppleOptStr(a.has_input_placeholder, a.input_placeholder),
            .submit_label = nvAppleOptStr(a.has_submit_label, a.submit_label),
            .kind = a.kind,
            .destructive = a.destructive ? 1u : 0u,
            .foreground = a.foreground ? 1u : 0u,
        };
    }
    if (!nv_hybrid_notifications_notification_request_attachments_iter_init(&req, &items, &count)) return NV_MOD_CODEC;
    for (uint32_t i = 0u; i < count; ++i) {
        NvHybridNotificationAttachmentView a;
        if (!nv_hybrid_notifications_notification_request_attachments_iter_next(&items, &a)) return NV_MOD_CODEC;
        attachments[i] = (NvNotificationsAppleAttachment){
            .uri = nvAppleStr(a.uri),
            .mime_type = nvAppleOptStr(a.has_mime_type, a.mime_type),
            .kind = a.kind,
        };
    }
    if (!nv_hybrid_notifications_notification_request_data_iter_init(&req, &items, &count)) return NV_MOD_CODEC;
    for (uint32_t i = 0u; i < count; ++i) {
        NvHybridNotificationDataEntryView e;
        if (!nv_hybrid_notifications_notification_request_data_iter_next(&items, &e)) return NV_MOD_CODEC;
        data[i] = (NvNotificationsAppleDataEntry){.key = nvAppleStr(e.key), .value = nvAppleStr(e.value)};
    }

    NvNotificationsAppleShowRequest show;
    memset(&show, 0, sizeof(show));
    show.id = nvAppleStr(req.id);
    show.title = nvAppleStr(req.title);
    show.body = nvAppleStr(req.body);
    show.subtitle = nvAppleOptStr(req.has_subtitle, req.subtitle);
    show.tag = nvAppleOptStr(req.has_tag, req.tag);
    show.channel_id = nvAppleOptStr(req.has_channel_id, req.channel_id);
    show.url = nvAppleOptStr(req.has_url, req.url);
    show.actions = req.actions.count > 0u ? actions : NULL;
    show.action_count = req.actions.count;
    show.attachments = req.attachments.count > 0u ? attachments : NULL;
    show.attachment_count = req.attachments.count;
    show.data = req.data.count > 0u ? data : NULL;
    show.data_count = req.data.count;
    if (req.has_trigger) {
        show.trigger = (NvNotificationsAppleTrigger){
            .value_i64 = req.trigger.value_i64,
            .kind = req.trigger.kind,
            .hour = req.trigger.hour,
            .minute = req.trigger.minute,
            .weekday = req.trigger.weekday,
            .repeats = req.trigger.repeats ? 1u : 0u,
        };
    }
    show.badge = req.badge;
    show.has_badge = req.has_badge ? 1u : 0u;
    show.urgency = req.urgency;
    show.silent = req.silent ? 1u : 0u;
    return nv_notifications_apple_show(core, &show);
}

int32_t nvSetWirePresentation(NvNotificationsAppleHost *core, id args) {
    const uint8_t *ptr = NULL;
    size_t len = 0u;
    NvHybridForegroundPresentationView policy;
    if (!nvArgBytes(args, &ptr, &len) || !nv_hybrid_notifications_decode_foreground_presentation_exact(ptr, len, &policy)) {
        return NV_MOD_CODEC;
    }
    uint8_t flags = 0u;
    if (policy.show_banner) flags |= NV_NOTIFICATIONS_FG_BANNER;
    if (policy.play_sound) flags |= NV_NOTIFICATIONS_FG_SOUND;
    if (policy.update_badge) flags |= NV_NOTIFICATIONS_FG_BADGE;
    if (policy.add_to_list) flags |= NV_NOTIFICATIONS_FG_LIST;
    return nv_notifications_apple_set_foreground_presentation(core, flags);
}

int32_t nvParseWirePushConfig(id args, uint8_t *provisional) {
    const uint8_t *ptr = NULL;
    size_t len = 0u;
    NvHybridPushRegisterConfigView config;
    if (!nvArgBytes(args, &ptr, &len) || !nv_hybrid_notifications_decode_push_register_config_exact(ptr, len, &config)) {
        return NV_MOD_CODEC;
    }
    if (config.has_vapid_public_key &&
        !nv_notif_validate_push_key(config.vapid_public_key.ptr, config.vapid_public_key.len)) {
        return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
    }
    if (config.has_service_worker_path &&
        !nv_notif_validate_uri(config.service_worker_path.ptr, config.service_worker_path.len,
                               (size_t)NV_MAX_NOTIFICATION_URL_BYTES)) {
        return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
    }
    *provisional = config.request_provisional ? 1u : 0u;
    return NV_NOTIFICATIONS_APPLE_OK;
}

int32_t nvCheckWireChannel(id args) {
    const uint8_t *ptr = NULL;
    size_t len = 0u;
    NvHybridNotificationChannelSpecView ch;
    if (!nvArgBytes(args, &ptr, &len) || !nv_hybrid_notifications_decode_notification_channel_spec_exact(ptr, len, &ch)) {
        return NV_MOD_CODEC;
    }
    NvNotificationsAppleStr desc = nvAppleOptStr(ch.has_description, ch.description);
    NvNotificationsAppleStr group = nvAppleOptStr(ch.has_group_id, ch.group_id);
    NvNotificationsAppleStr name = nvAppleStr(ch.name);
    if (!nv_notif_validate_channel(ch.id.ptr, ch.id.len, name.ptr, name.len, desc.ptr, desc.len, group.ptr, group.len)) {
        return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
    }
    return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
}

int32_t nvCheckChannelId(id args) {
    if (![args isKindOfClass:[NSString class]]) return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
    NSData *bytes = [(NSString *)args dataUsingEncoding:NSUTF8StringEncoding];
    if (bytes == nil || !nv_notif_validate_channel_id(bytes.bytes, bytes.length)) {
        return NV_NOTIFICATIONS_APPLE_INVALID_ARG;
    }
    return NV_NOTIFICATIONS_APPLE_UNSUPPORTED;
}
