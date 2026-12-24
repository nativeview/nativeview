# MSVC settings of every NativeView C and C++ project of the including directory.

if(MSVC)
  # `/WX` turns C4996 for standard functions like `std::getenv` into errors; their replacements exist
  # in Microsoft's library only.
  add_compile_definitions(_CRT_SECURE_NO_WARNINGS)
endif()
