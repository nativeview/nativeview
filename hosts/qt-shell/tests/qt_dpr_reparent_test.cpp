// `NveQtWidget` follows the device pixel ratio of whichever top-level window it ends up in, also
// when an ANCESTOR (not the widget itself) is moved to another top-level window: the widget then
// gets no `ParentChange`, only the `Show` that re-showing the moved subtree delivers.
//
// Runs under a two-screen offscreen QPA (temp config file) with per-screen Qt high-DPI factors
// (`QT_SCREEN_SCALE_FACTORS="lo=1;hi=2"`; the offscreen plugin's own `dpr` key does not reach
// window DPR), so it needs its own `QApplication` and executable.

#include "NveQtWidget.hpp"
#include "qt_test_helpers.hpp"

#include <QFile>
#include <QGuiApplication>
#include <QScreen>
#include <QTemporaryDir>
#include <QVBoxLayout>

using nve::qt::NveQtWidget;
using nve::qt::QtHostConfig;
using nve::qt::test::spin;

namespace {

float widget_scale(const NveQtWidget& w) { return w.host().config().scale_factor; }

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
  NVE_CHECK(dir.isValid());
  const QString cfg = dir.filePath("screens.json");
  {
    QFile f(cfg);
    NVE_CHECK(f.open(QIODevice::WriteOnly));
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
  NVE_CHECK(QGuiApplication::screens().size() == 2 && lo_screen != nullptr && hi_screen != nullptr);
  NVE_CHECK(lo_screen->devicePixelRatio() == 1.0);

  QWidget* lo = top_level_on(lo_screen);
  QWidget* hi = top_level_on(hi_screen);
  auto* container = new QWidget(lo);  // ancestor that gets moved
  container->setLayout(new QVBoxLayout);
  auto* nve = new NveQtWidget(QtHostConfig{.width = 200.0f, .height = 120.0f}, container);
  container->layout()->addWidget(nve);
  lo->layout()->addWidget(container);
  lo->show();
  hi->show();
  spin();
  NVE_CHECK(hi->devicePixelRatioF() == 2.0 && lo->devicePixelRatioF() == 1.0);
  NVE_CHECK(widget_scale(*nve) == 1.0f);

  // Move the ANCESTOR to the dpr-2 window: `nve` itself gets no `ParentChange`.
  container->setParent(hi);
  hi->layout()->addWidget(container);
  container->show();
  spin();
  NVE_CHECK(nve->window() == hi);
  NVE_CHECK(nve->devicePixelRatioF() == 2.0);
  NVE_CHECK(widget_scale(*nve) == 2.0f);

  // And back again, now reparenting the widget itself.
  nve->setParent(lo);
  lo->layout()->addWidget(nve);
  nve->show();
  spin();
  NVE_CHECK(widget_scale(*nve) == 1.0f);

  delete lo;
  delete hi;
  std::cout << "nve_qt_dpr_reparent_test: ok\n";
  return 0;
}
