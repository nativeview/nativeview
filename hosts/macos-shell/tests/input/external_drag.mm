// macOS external OS drag-and-drop: lazy dragged-type registration, hit-test, DragEnter /
// DragOver (0 payload bytes) / Drop (multi-file DragPayload) / DragLeave, and cleanup.
#include <nv/macos_shell/testing/harness.hpp>

#include <vector>

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    RCTNvMacComponentView *view = make_view();
    CHECK([view attachNvInterface:&DemoApp::get_interface surfaceId:7u]);

    // 7f. External OS drag-and-drop: lazy dragged-type registration, hit-test, DragEnter /
    //     DragOver (0 payload bytes) / Drop (multi-file DragPayload) / DragLeave, and cleanup.
    {
      CHECK(view.registeredDraggedTypes.count == 0u);  // DemoApp has zero drop targets -> zero registrations

      struct DragSpyEvent {
        NvEvent ev{};
        std::vector<uint8_t> bytes;
      };
      struct DragSpyApp {
        static DragSpyApp *&active() {
          static DragSpyApp *inst = nullptr;
          return inst;
        }
        static const void *get_interface(uint32_t id) {
          static const NvSurfaceApi kSurface{&create, &destroy, &render, &dispatch, nullptr, nullptr};
          return id == NV_IFACE_SURFACE ? &kSurface : nullptr;
        }
        static NvAppHandle create(uint32_t) { return active(); }
        static void destroy(NvAppHandle) {}
        static NvBufferSlice render(NvAppHandle h, uint64_t frame_id) {
          auto *self = static_cast<DragSpyApp *>(h);
          if (!self->dirty) return NvBufferSlice{nullptr, 0u};
          self->dirty = false;
          auto slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };
          Nv02FrameBuilder b(frame_id == 0u ? 1u : frame_id);
          if (!self->built) {
            b.declare_core_tables().create_nodes({1u, 2u, 3u, 4u, 5u, 6u, 7u, 8u});
            std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay{};
            std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay.begin());
            b.patch(slot(NV_TABLE_LAYOUT_KEY), 2u,
                    set_field(lay, NV_TABLE_LAYOUT_WIDTH, 0x43480000u) |   // 200pt
                        set_field(lay, NV_TABLE_LAYOUT_HEIGHT, 0x42C80000u),  // 100pt
                    lay);
            // Node 8: opaque non-drop-target child badge inside node 2 (x=0..50, y=0..50).
            std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay8{};
            std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay8.begin());
            b.patch(slot(NV_TABLE_LAYOUT_KEY), 8u,
                    set_field(lay8, NV_TABLE_LAYOUT_WIDTH, 0x42480000u) |    // 50pt
                        set_field(lay8, NV_TABLE_LAYOUT_HEIGHT, 0x42480000u),  // 50pt
                    lay8);
            std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis8{};
            std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), vis8.begin());
            b.patch(slot(NV_TABLE_VISUAL_KEY), 8u, set_field(vis8, NV_TABLE_VISUAL_BACKGROUND, 0xFF334155u), vis8);
            b.set_children(2u, {8u});
            // Node 3: disabled ancestor wrapping node 4 (drop zone at y=100..180).
            std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay3{};
            std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay3.begin());
            b.patch(slot(NV_TABLE_LAYOUT_KEY), 3u,
                    set_field(lay3, NV_TABLE_LAYOUT_WIDTH, 0x43480000u) |
                        set_field(lay3, NV_TABLE_LAYOUT_HEIGHT, 0x42A00000u),  // 80pt
                    lay3);
            std::array<uint32_t, NV_TABLE_INTERACTION_WORDS> inter3{};
            std::copy(std::begin(NV_TABLE_INTERACTION_DEFAULTS), std::end(NV_TABLE_INTERACTION_DEFAULTS),
                      inter3.begin());
            b.patch(slot(NV_TABLE_INTERACTION_KEY), 3u, set_field(inter3, NV_TABLE_INTERACTION_DISABLED, 1u), inter3);
            b.patch(slot(NV_TABLE_LAYOUT_KEY), 4u,
                    set_field(lay3, NV_TABLE_LAYOUT_WIDTH, 0x43480000u) |
                        set_field(lay3, NV_TABLE_LAYOUT_HEIGHT, 0x42A00000u),
                    lay3);
            std::array<uint32_t, NV_TABLE_DRAG_DROP_WORDS> dd4{};
            std::copy(std::begin(NV_TABLE_DRAG_DROP_DEFAULTS), std::end(NV_TABLE_DRAG_DROP_DEFAULTS), dd4.begin());
            b.patch(slot(NV_TABLE_DRAG_DROP_KEY), 4u,
                    set_field(dd4, NV_TABLE_DRAG_DROP_ACCEPT, NV_DRAG_ACCEPT_MASK_FILES), dd4);
            b.set_children(3u, {4u});
            // Node 5: direct covering opaque sibling over x=100..150, y=0..100 of node 2.
            std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay5{};
            std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay5.begin());
            b.patch(slot(NV_TABLE_LAYOUT_KEY), 5u,
                    set_field(lay5, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE) |
                        set_field(lay5, NV_TABLE_LAYOUT_INSET_LEFT, 0x42C80000u) |  // 100pt
                        set_field(lay5, NV_TABLE_LAYOUT_INSET_TOP, 0x00000000u) |   // 0pt
                        set_field(lay5, NV_TABLE_LAYOUT_WIDTH, 0x42480000u) |       // 50pt
                        set_field(lay5, NV_TABLE_LAYOUT_HEIGHT, 0x42C80000u),       // 100pt
                    lay5);
            std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis5{};
            std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), vis5.begin());
            b.patch(slot(NV_TABLE_VISUAL_KEY), 5u, set_field(vis5, NV_TABLE_VISUAL_BACKGROUND, 0xFF1E293Bu), vis5);
            // Node 6: transparent positioning wrapper (x=150..200, y=0..100) containing opaque card
            // node 7 (x=150..200, y=0..50) over node 2; top half blocks, bottom half passes through.
            std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay6{};
            std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay6.begin());
            b.patch(slot(NV_TABLE_LAYOUT_KEY), 6u,
                    set_field(lay6, NV_TABLE_LAYOUT_POSITION, NV_POSITION_ABSOLUTE) |
                        set_field(lay6, NV_TABLE_LAYOUT_INSET_LEFT, 0x43160000u) |  // 150pt
                        set_field(lay6, NV_TABLE_LAYOUT_INSET_TOP, 0x00000000u) |   // 0pt
                        set_field(lay6, NV_TABLE_LAYOUT_WIDTH, 0x42480000u) |       // 50pt
                        set_field(lay6, NV_TABLE_LAYOUT_HEIGHT, 0x42C80000u),       // 100pt
                    lay6);
            std::array<uint32_t, NV_TABLE_LAYOUT_WORDS> lay7{};
            std::copy(std::begin(NV_TABLE_LAYOUT_DEFAULTS), std::end(NV_TABLE_LAYOUT_DEFAULTS), lay7.begin());
            b.patch(slot(NV_TABLE_LAYOUT_KEY), 7u,
                    set_field(lay7, NV_TABLE_LAYOUT_WIDTH, 0x42480000u) |    // 50pt
                        set_field(lay7, NV_TABLE_LAYOUT_HEIGHT, 0x42480000u),  // 50pt
                    lay7);
            std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis7{};
            std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), vis7.begin());
            b.patch(slot(NV_TABLE_VISUAL_KEY), 7u, set_field(vis7, NV_TABLE_VISUAL_BACKGROUND, 0xFF1E293Bu), vis7);
            b.set_children(6u, {7u});
            b.set_children(1u, {2u, 3u, 5u, 6u});
            self->built = true;
          }
          if (self->drop_enabled) {
            std::array<uint32_t, NV_TABLE_DRAG_DROP_WORDS> dd{};
            std::copy(std::begin(NV_TABLE_DRAG_DROP_DEFAULTS), std::end(NV_TABLE_DRAG_DROP_DEFAULTS), dd.begin());
            uint32_t mask = set_field(dd, NV_TABLE_DRAG_DROP_ACCEPT, NV_DRAG_ACCEPT_MASK_FILES | NV_DRAG_ACCEPT_MASK_TEXT) |
                            set_field(dd, NV_TABLE_DRAG_DROP_DROP_EFFECT, NV_DROP_EFFECT_COPY);
            dd[NV_TABLE_DRAG_DROP_EVENTS_WORD] = NV_DRAG_DROP_EVENT_SET_DRAG_ENTER |
                                                  NV_DRAG_DROP_EVENT_SET_DRAG_OVER |
                                                  NV_DRAG_DROP_EVENT_SET_DRAG_LEAVE |
                                                  NV_DRAG_DROP_EVENT_SET_DROP;
            mask |= uint32_t{1} << NV_TABLE_DRAG_DROP_EVENTS_WORD;
            b.patch(slot(NV_TABLE_DRAG_DROP_KEY), 2u, mask, dd);
          } else {
            b.detach(slot(NV_TABLE_DRAG_DROP_KEY), {2u});
          }
          self->frame = b.finish();
          return NvBufferSlice{self->frame.data(), self->frame.size()};
        }
        static uint32_t dispatch(NvAppHandle h, NvEventBatch batch) {
          auto *self = static_cast<DragSpyApp *>(h);
          for (const NvEvent &ev : nv::host::batch_events(batch)) {
            if (ev.table == NV_TABLE_CUSTOM && ev.node == 0x00FFFFFFu) return self->dirty ? 1u : 0u;
            if (ev.table != NV_TABLE_DRAG_DROP_KEY) continue;  // attaching also reports layout
            const auto b = nv::host::event_bytes(ev, batch);
            self->events.push_back(DragSpyEvent{ev, std::vector<uint8_t>(b.begin(), b.end())});
          }
          return 0u;
        }
        bool drop_enabled{true};
        bool dirty{true};
        bool built{false};
        std::vector<uint8_t> frame;
        std::vector<DragSpyEvent> events;
      };

      DragSpyApp spy;
      DragSpyApp::active() = &spy;
      RCTNvMacComponentView *dndView = make_view();
      CHECK(dndView.registeredDraggedTypes.count == 0u);
      CHECK([dndView attachNvInterface:&DragSpyApp::get_interface surfaceId:15u]);
      CHECK([dndView.registeredDraggedTypes containsObject:NSPasteboardTypeFileURL]);
      CHECK([dndView.registeredDraggedTypes containsObject:NSPasteboardTypeString]);

      const std::filesystem::path tmpDir = std::filesystem::temp_directory_path() / "nv_macos_drag_test";
      std::error_code ec;
      std::filesystem::create_directories(tmpDir, ec);
      const std::filesystem::path f1 = tmpDir / "doc.txt";
      const std::filesystem::path f2 = tmpDir / "img.png";
      {
        std::ofstream(f1, std::ios::binary) << "hello";
        std::ofstream(f2, std::ios::binary) << "12345678";
      }
      NSArray<NSString *> *paths = @[ @(f1.c_str()), @(f2.c_str()) ];

      // Enter then Over inside drop zone (200x100): DragEnter has payload, DragOver has 0 bytes.
      CHECK([dndView handleExternalDragUpdatedAtPoint:NSMakePoint(40, 40) filePaths:paths text:nil] == NSDragOperationCopy);
      CHECK([dndView handleExternalDragUpdatedAtPoint:NSMakePoint(60, 50) filePaths:paths text:nil] == NSDragOperationCopy);
      // Outside drop zone -> DragLeave with 0 bytes & NSDragOperationNone.
      CHECK([dndView handleExternalDragUpdatedAtPoint:NSMakePoint(350, 250) filePaths:paths text:nil] == NSDragOperationNone);
      // Re-enter and drop 2 real temp files.
      CHECK([dndView handleExternalDragUpdatedAtPoint:NSMakePoint(40, 40) filePaths:paths text:nil] == NSDragOperationCopy);
      CHECK([dndView handleExternalDropAtPoint:NSMakePoint(40, 40) filePaths:paths text:nil] == YES);

      CHECK(spy.events.size() == 5u);
      if (spy.events.size() == 5u) {
        CHECK(nv::host::is_drag_drop_event(spy.events[0].ev, NV_DRAG_DROP_EVENT_DRAG_ENTER) && !spy.events[0].bytes.empty());
        CHECK(nv::host::is_drag_drop_event(spy.events[1].ev, NV_DRAG_DROP_EVENT_DRAG_OVER) && spy.events[1].bytes.empty());
        CHECK(nv::host::is_drag_drop_event(spy.events[2].ev, NV_DRAG_DROP_EVENT_DRAG_LEAVE) && spy.events[2].bytes.empty());
        CHECK(nv::host::is_drag_drop_event(spy.events[3].ev, NV_DRAG_DROP_EVENT_DRAG_ENTER) && !spy.events[3].bytes.empty());
        CHECK(nv::host::is_drag_drop_event(spy.events[4].ev, NV_DRAG_DROP_EVENT_DROP));
        const auto decoded = nv::host::decode_drag_payload(spy.events[4].bytes);
        CHECK(decoded.has_value() && decoded->files.size() == 2u);
        if (decoded && decoded->files.size() == 2u) {
          CHECK(decoded->files[0].name == "doc.txt" && decoded->files[0].size_bytes == 5u &&
                decoded->files[0].mime == "text/plain");
          CHECK(decoded->files[1].name == "img.png" && decoded->files[1].size_bytes == 8u &&
                decoded->files[1].mime == "image/png");
        }
      }

      // Enclosing DropZone (node 2) still accepts drops over its own opaque child (node 8 at 0..50, 0..50).
      CHECK([dndView handleExternalDragUpdatedAtPoint:NSMakePoint(25, 25) filePaths:paths text:nil] == NSDragOperationCopy);
      // Direct covering opaque sibling (node 5 at x=100..150, y=0..100) blocks drops to node 2 underneath.
      CHECK([dndView handleExternalDragUpdatedAtPoint:NSMakePoint(125, 40) filePaths:paths text:nil] == NSDragOperationNone);
      // Opaque card (node 7 at x=150..200, y=0..50) nested inside transparent wrapper (node 6)
      // blocks drops to sibling node 2 underneath, while transparent area (y=50..100) passes through.
      CHECK([dndView handleExternalDragUpdatedAtPoint:NSMakePoint(175, 25) filePaths:paths text:nil] == NSDragOperationNone);
      CHECK([dndView handleExternalDragUpdatedAtPoint:NSMakePoint(175, 75) filePaths:paths text:nil] == NSDragOperationCopy);
      // Drop zone inside disabled ancestor (node 4 under disabled node 3 at y=100..180) is rejected.
      CHECK([dndView handleExternalDragUpdatedAtPoint:NSMakePoint(40, 140) filePaths:paths text:nil] == NSDragOperationNone);
      // Enter node 2 then drop outside -> emits DRAG_LEAVE to active drop node and returns NO.
      const size_t beforeMiss = spy.events.size();
      CHECK([dndView handleExternalDragUpdatedAtPoint:NSMakePoint(40, 40) filePaths:paths text:nil] == NSDragOperationCopy);
      CHECK([dndView handleExternalDropAtPoint:NSMakePoint(350, 250) filePaths:paths text:nil] == NO);
      CHECK(spy.events.size() == beforeMiss + 2u);
      if (spy.events.size() == beforeMiss + 2u) {
        CHECK(nv::host::is_drag_drop_event(spy.events[beforeMiss].ev, NV_DRAG_DROP_EVENT_DRAG_ENTER));
        CHECK(nv::host::is_drag_drop_event(spy.events[beforeMiss + 1u].ev, NV_DRAG_DROP_EVENT_DRAG_LEAVE));
      }

      // Detaching DragDrop table unregisters dragged types cleanly.
      spy.drop_enabled = false;
      spy.dirty = true;
      [dndView.nvHost clearNativeNodeViews];
      CHECK(dndView.registeredDraggedTypes.count == 0u);
      DragSpyApp::active() = nullptr;
      std::filesystem::remove_all(tmpDir, ec);
    }

    std::printf("macos_external_drag_test: %s (%d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}
