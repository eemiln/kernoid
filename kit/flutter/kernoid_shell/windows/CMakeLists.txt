# SPDX-License-Identifier: MIT
cmake_minimum_required(VERSION 3.14)
project(kernoid_shell LANGUAGES CXX)

# The name Flutter's generated build looks for.
add_library(kernoid_shell_plugin SHARED "kernoid_shell_plugin.cpp")
apply_standard_settings(kernoid_shell_plugin)
set_target_properties(kernoid_shell_plugin PROPERTIES CXX_VISIBILITY_PRESET hidden)
target_include_directories(kernoid_shell_plugin INTERFACE "${CMAKE_CURRENT_SOURCE_DIR}/include")
target_link_libraries(kernoid_shell_plugin PRIVATE flutter flutter_wrapper_plugin ole32 shell32)

set(kernoid_shell_bundled_libraries "" PARENT_SCOPE)
