// SPDX-License-Identifier: MIT
#ifndef FLUTTER_PLUGIN_KERNOID_SHELL_PLUGIN_H_
#define FLUTTER_PLUGIN_KERNOID_SHELL_PLUGIN_H_

#include <flutter_linux/flutter_linux.h>

G_BEGIN_DECLS

__attribute__((visibility("default"))) void kernoid_shell_plugin_register_with_registrar(FlPluginRegistrar* registrar);

G_END_DECLS

#endif  // FLUTTER_PLUGIN_KERNOID_SHELL_PLUGIN_H_
