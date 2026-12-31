// Internal Qt Quick `nv.text_input` item (`QQuickPaintedItem`) shared by the component / painting
// half (`Quick.cpp`) and the editing / IME half (`QuickEdit.cpp`).
#pragma once

#include <nv/text_input/qt/component.hpp>
#include <nv/text_input/qt/spans.hpp>
#include "Selection.hpp"

#include <nv/qt/paint.hpp>
#include <nv/qt/text.hpp>

#include <nv/text_input/controlled.hpp>
#include <nv/text_input/nv_text_input_tables.generated.h>
#include <nv/text_input/rect.hpp>
#include <nv/text_input/state.hpp>

#include <QGuiApplication>
#include <QInputMethod>
#include <QQuickPaintedItem>
#include <QString>

#include <atomic>
#include <cstdint>
#include <string>
#include <string_view>

namespace nv::text_input_qt {

class QtQuickTextInputComponent;
class NvQtQuickTextInputItem;

/// The mounted item of `node_id` (null once unmounted).
[[nodiscard]] NvQtQuickTextInputItem* find_quick_item(const QtQuickTextInputComponent& owner,
                                                      uint32_t node_id) noexcept;

class NvQtQuickTextInputItem final : public QQuickPaintedItem {
 public:
  NvQtQuickTextInputItem(QtQuickTextInputComponent* owner, nv::qt::QtHost* host, uint32_t id,
                         QQuickItem* parent = nullptr);

  void detach() noexcept {
    owner_ = nullptr;
    host_ = nullptr;
  }

  void set_host(nv::qt::QtHost* host) noexcept { host_ = host; }
  [[nodiscard]] uint32_t node_id() const noexcept { return id_; }
  [[nodiscard]] bool is_composing() const noexcept { return composing_; }
  [[nodiscard]] uint64_t paint_count() const noexcept { return paint_count_.load(std::memory_order_relaxed); }

  void sync_from_snapshot(const nv::text_input::TextInputSnapshot& snap, const nv::qt::QtTextStyle& style,
                          const QRectF& content_box, bool disabled,
                          const nv::text_input::DecodedTextInputSpans* decoded_spans,
                          QQuickItem* root_item = nullptr);

  void set_content_box(const QRectF& content_box) {
    if (content_box_ != content_box) {
      content_box_ = content_box;
      update();
    }
  }

  void on_focus();
  void on_blur();

  void paint(QPainter* p) override;
  [[nodiscard]] QVariant inputMethodQuery(Qt::InputMethodQuery query) const override;

 protected:
  void keyPressEvent(QKeyEvent* event) override;
  void inputMethodEvent(QInputMethodEvent* event) override;

 private:
  /// Selection I/O adapter (`nv::text_input` leaf steps) over `edit_` / `anchor_` / `caret_`.
  struct SelectionIo {
    NvQtQuickTextInputItem& item;
    [[nodiscard]] std::string text() const { return item.edit_.toStdString(); }
    [[nodiscard]] nv::text_input::TextSelection read(std::string_view displayed) const {
      return utf8_selection_from_utf16(displayed, item.anchor_, item.caret_);
    }
    void write(std::string_view displayed, nv::text_input::TextSelection clamped) const;
  };

  void update_display_properties() {
    setProperty("nvDisplayText", edit_);
    setProperty("nvAccessibleValue", secure_ ? QString(edit_.size(), QChar(0x2022)) : edit_);
  }
  static void notify_input_method(Qt::InputMethodQueries queries) {
    if (QInputMethod* im = QGuiApplication::inputMethod()) im->update(queries);
  }

  void apply_edit(const QString& text, int caret);
  void emit_selection_change();
  void emit_selection_rect(uint32_t qstart, uint32_t qend, uint32_t qgen);
  void set_user_selection(int anchor, int caret);

  QtQuickTextInputComponent* owner_;
  nv::qt::QtHost* host_;
  QQuickItem* root_item_ = nullptr;
  uint32_t id_;
  bool multiline_ = false;
  uint8_t effective_mode_ = NV_INPUT_MODE_TEXT;
  bool secure_ = false;
  bool read_only_ = false;
  bool disabled_ = false;
  bool blur_on_submit_ = false;
  bool focused_ = false;
  bool listens_selection_change_ = false;
  bool listens_selection_rect_ = false;
  uint32_t max_length_ = 0u;
  QString placeholder_;
  QString edit_;
  int caret_ = 0;
  int anchor_ = 0;
  QString preedit_;
  bool composing_ = false;
  bool pending_change_after_compose_ = false;
  nv::qt::QtTextStyle style_;
  QRectF content_box_;
  AppliedQtSpans spans_;
  nv::qt::TextLayoutCache layout_cache_;
  nv::text_input::ControlledText control_;
  nv::text_input::ControlledSelection selection_;
  nv::text_input::ControlledSelectionRect selection_rect_;
  uint32_t current_rect_query_gen_ = 0u;
  uint64_t edit_rev_ = 0u;
  uint64_t layout_rev_ = 0u;
  struct LiveRectCacheKey {
    uint64_t edit_rev = 0u, layout_rev = 0u;
    int anchor = 0, caret = 0;
    QPointF origin;
    QRectF content;
    bool composing = false;
    bool operator==(const LiveRectCacheKey&) const = default;
  };
  bool live_rect_cache_valid_ = false;
  LiveRectCacheKey live_rect_cache_{};
  std::atomic<uint64_t> paint_count_{0u};
};

}  // namespace nv::text_input_qt
