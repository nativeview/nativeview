# Exercise the same executable CTest runs. An invalid app makes accidental
# fallthrough into the full suite visible even on a developer's configured host.
set(ENV{NV_TEST_KITCHEN_SINK_DYLIB} "${CMAKE_CURRENT_LIST_FILE}")

function(expect status pattern)
  execute_process(COMMAND "${SHELL_TEST}" ${ARGN}
    RESULT_VARIABLE rc OUTPUT_VARIABLE out ERROR_VARIABLE err)
  if(status EQUAL 0)
    set(output "${out}")
  else()
    set(output "${err}")
  endif()
  if(NOT "${rc}" STREQUAL "${status}" OR NOT "${output}" MATCHES "${pattern}")
    message(FATAL_ERROR "${ARGN} returned ${rc}, expected ${status} and /${pattern}/\n${out}${err}")
  endif()
endfunction()

expect(0 "canvas_scroll_and_windows" --list)
expect(2 "unknown" --only canvas_scroll)
expect(2 "usage" --only)
expect(2 "usage" --only counter_model_and_events extra)
expect(0 "counter_model_and_events.*ok" --only counter_model_and_events)
if(WIN32)
  # A real NV_CHECK failure must reach stderr and exit without a CRT dialog.
  expect(3 "NV_CHECK failed.*host.load_dylib" --only live_kitchen_sink)
endif()
unset(ENV{NV_TEST_KITCHEN_SINK_DYLIB})
expect(2 "NV_TEST_KITCHEN_SINK_DYLIB" --only live_kitchen_sink)
if(WIN32)
  expect(2 "NV_TEST_KITCHEN_SINK_DYLIB" --only content_transition)
endif()
