// SPDX-License-Identifier: MIT
#ifndef FLUTTER_PLUGIN_KERNOID_SHELL_PLUGIN_H_
#define FLUTTER_PLUGIN_KERNOID_SHELL_PLUGIN_H_

#include <flutter_plugin_registrar.h>

#if defined(__cplusplus)
extern "C" {
#endif

__declspec(dllexport) void KernoidShellPluginRegisterWithRegistrar(FlutterDesktopPluginRegistrarRef registrar);

#if defined(__cplusplus)
}  // extern "C"
#endif

#endif  // FLUTTER_PLUGIN_KERNOID_SHELL_PLUGIN_H_
