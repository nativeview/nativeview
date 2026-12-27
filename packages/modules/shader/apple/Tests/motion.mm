// Exercise the real main-queue clock with no intervening scene commit.
#import <nv/shader/apple/plugin.h>
#include "../../cxx/tests/scene_helper.hpp"

int main() {
  @autoreleasepool {
    nv::shader_test::ShaderSceneFixture fixture;
    const auto node = fixture.add_shader_node({.flags = nv::shader_cxx::kShaderFlagAnimate});
    const auto scene = fixture.open_scene();
    nv::host::SceneTables tables;
    tables.bind(scene);
    const auto table = scene.find_table(nv::host::Key64{NV_TABLE_SHADER_DESC.key});
    if (!table) return 1;
    nv::host::ResourceUsers users;
    nv::host::ResourceBinder binder(users, static_cast<uint16_t>(table->slot()));
    const auto plugin = nv::shader::apple::make_shader_paint_component();
    plugin->set_reduced_motion(true);
    __block unsigned redraws = 0;
    const std::array<uint32_t, 1> owners{node};
    plugin->prepare_batch(scene, tables, *table, owners, {}, {}, binder, nil, ^(uint32_t id) {
      if (id == node) ++redraws;
    }, true);
    if (!plugin->has_payload(node) || redraws != 1) return 2;
    const auto pump = [] {
      [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.25]];
    };
    pump();
    if (redraws != 1) return 3;
    plugin->set_reduced_motion(false);
    pump();
    if (redraws < 3) return 4;
    plugin->set_reduced_motion(true);
    const unsigned held = redraws;
    pump();
    if (redraws != held) return 5;
    plugin->clear();
  }
  return 0;
}
