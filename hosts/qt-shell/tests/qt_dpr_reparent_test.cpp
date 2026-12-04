// `NvQtWidget` follows the device pixel ratio of whichever top-level window it ends up in, also
// when an ANCESTOR (not the widget itself) is moved to another top-level window: the widget then
// gets no `ParentChange`, only the `Show` that re-showing the moved subtree delivers.
//
// Runs under a two-screen offscreen QPA (temp config file) with per-screen Qt high-DPI factors
// (`QT_SCREEN_SCALE_FACTORS="lo=1;hi=2"`; the offscreen plugin's own `dpr` key does not reach
// window DPR), so it needs its own `QApplication` and executable.

#include "NvQtWidget.hpp"
#include "qt_test_helpers.hpp"

#include <QFile>
#include <QGuiApplication>
#include <QScreen>
#include <QTemporaryDir>
#include <QVBoxLayout>

using nv::qt::NvQtWidget;
using nv::qt::QtHostConfig;
using nv::qt::test::spin;

namespace {

float widget_scale(const NvQtWidget& w) { return w.host().config().scale_factor; }

QWidget* top_level_on(QScreen* screen) {
  auto* top = new QWidget;
  top->setScreen(screen);
  top->setGeometry(QRect(screen->geometry().topLeft() + QPoint(10, 10), QSize(320, 240)));
  top->setLayout(new QVBoxLayout);
  return top;
}

}  // namespace

int main(int argc, char** argv) {
  QTemporaryDir dir;
  NV_CHECK(dir.isValid());
  const QString cfg = dir.filePath("screens.json");
  {
    QFile f(cfg);
    NV_CHECK(f.open(QIODevice::WriteOnly));
    f.write(R"({"screens":[
      {"name":"lo","x":0,"y":0,"width":800,"height":600,"logicalDpi":96,"logicalBaseDpi":96},
      {"name":"hi","x":800,"y":0,"width":800,"height":600,"logicalDpi":96,"logicalBaseDpi":96}]})");
  }
  qputenv("QT_QPA_PLATFORM", ("offscreen:configfile=" + cfg).toUtf8());
  qputenv("QT_SCREEN_SCALE_FACTORS", "lo=1;hi=2");
  QApplication app(argc, argv);
  // Qt does not keep config order (the primary screen may come first): pick screens by dpr.
  QScreen* lo_screen = nullptr;
  QScreen* hi_screen = nullptr;
  for (QScreen* s : QGuiApplication::screens()) (s->devicePixelRatio() == 2.0 ? hi_screen : lo_screen) = s;
  NV_CHECK(QGuiApplication::screens().size() == 2 && lo_screen != nullptr && hi_screen != nullptr);
  NV_CHECK(lo_screen->devicePixelRatio() == 1.0);

  QWidget* lo = top_level_on(lo_screen);
  QWidget* hi = top_level_on(hi_screen);
  auto* container = new QWidget(lo);  // ancestor that gets moved
  container->setLayout(new QVBoxLayout);
  auto* nv = new NvQtWidget(QtHostConfig{.width = 200.0f, .height = 120.0f}, container);
  container->layout()->addWidget(nv);
  lo->layout()->addWidget(container);
  lo->show();
  hi->show();
  spin();
  NV_CHECK(hi->devicePixelRatioF() == 2.0 && lo->devicePixelRatioF() == 1.0);
  NV_CHECK(widget_scale(*nv) == 1.0f);

  // Move the ANCESTOR to the dpr-2 window: `nv` itself gets no `ParentChange`.
  container->setParent(hi);
  hi->layout()->addWidget(container);
  container->show();
  spin();
  NV_CHECK(nv->window() == hi);
  NV_CHECK(nv->devicePixelRatioF() == 2.0);
  NV_CHECK(widget_scale(*nv) == 2.0f);

  // And back again, now reparenting the widget itself.
  nv->setParent(lo);
  lo->layout()->addWidget(nv);
  nv->show();
  spin();
  NV_CHECK(widget_scale(*nv) == 1.0f);

  delete lo;
  delete hi;
  std::cout << "nv_qt_dpr_reparent_test: ok\n";
  return 0;
}
