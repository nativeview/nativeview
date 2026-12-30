cmake_minimum_required(VERSION 3.24)
project(nativeview_print LANGUAGES C CXX)
include("${CMAKE_CURRENT_SOURCE_DIR}/../../../cxx/cmake/NvModuleCxx.cmake")

if(APPLE AND CMAKE_GENERATOR MATCHES "Ninja|Xcode")
  enable_language(Swift)
endif()
nv_prepare_swift_provider(print Print [=[ApplePrintHost(resolveWindow: {
            #if os(iOS)
            UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }.first
            #else
            NSApplication.shared.keyWindow
            #endif
        })]=])

nv_define_os_module(
  NAME print
  WIN_SOURCES windows/Host.cpp
  WIN_LIBS comdlg32 gdi32 ole32 user32
  LINUX_SOURCES linux/Host.cpp
  LINUX_GIO_DEFINE NV_HAS_GIO
  GTK_SOURCES gtk/Host.cpp
)

if(TARGET nv_print_gtk)
  find_package(PkgConfig QUIET)
  if(PkgConfig_FOUND)
    pkg_check_modules(NV_WEBKITGTK QUIET IMPORTED_TARGET webkitgtk-6.0)
    if(TARGET PkgConfig::NV_WEBKITGTK)
      target_compile_definitions(nv_print_gtk PRIVATE NV_PRINT_HAS_WEBKITGTK=1)
      target_link_libraries(nv_print_gtk PRIVATE PkgConfig::NV_WEBKITGTK)
    endif()
  endif()
endif()

if(PROJECT_IS_TOP_LEVEL)
  enable_testing()
  nv_add_module_test(nv_print_rules_test
    SOURCES cxx/tests/rules.cpp
    LIBS nv::print_cxx
  )
  target_compile_definitions(nv_print_rules_test PRIVATE
    NV_PRINT_VECTORS="${CMAKE_CURRENT_SOURCE_DIR}/tests/fixtures/validation.tsv")
endif()
