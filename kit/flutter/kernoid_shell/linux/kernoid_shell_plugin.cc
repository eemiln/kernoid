// SPDX-License-Identifier: MIT
// Files dragged onto the app's window, for `KFileDrop` (lib/widgets/drop.dart): GTK tells them to a widget alone. And
// the window hidden, minimised and brought to the front (lib/app/window.dart).
#include "include/kernoid_shell/kernoid_shell_plugin.h"

#include <gtk/gtk.h>

namespace {

// What a program in a sandbox offers instead of paths: a key to files the desktop portal hands over.
constexpr char kPortal[] = "application/vnd.portal.filetransfer";

FlValue* place_of(GtkWidget* widget, gint x, gint y) {
  const gint scale = gtk_widget_get_scale_factor(widget);
  FlValue* place = fl_value_new_map();
  fl_value_set_string_take(place, "x", fl_value_new_float(static_cast<double>(x) * scale));
  fl_value_set_string_take(place, "y", fl_value_new_float(static_cast<double>(y) * scale));
  return place;
}

void tell(gpointer channel, const char* what, FlValue* arguments) {
  fl_method_channel_invoke_method(FL_METHOD_CHANNEL(channel), what, arguments, nullptr, nullptr, nullptr);
}

void on_motion(GtkWidget* widget, GdkDragContext*, gint x, gint y, guint, gpointer channel) {
  g_autoptr(FlValue) place = place_of(widget, x, y);
  tell(channel, "over", place);
}

// GTK says this before a drop, too.
void on_leave(GtkWidget*, GdkDragContext*, guint, gpointer channel) { tell(channel, "left", nullptr); }

// A drop whose files the portal is asked for.
struct Asked {
  FlMethodChannel* channel;
  FlValue* place;
};

void on_portal_answer(GObject* bus, GAsyncResult* result, gpointer data) {
  Asked* asked = static_cast<Asked*>(data);
  g_autoptr(GError) error = nullptr;
  g_autoptr(GVariant) answer = g_dbus_connection_call_finish(G_DBUS_CONNECTION(bus), result, &error);
  if (answer != nullptr) {
    g_autoptr(GVariantIter) files = nullptr;
    const gchar* file = nullptr;
    g_autoptr(FlValue) paths = fl_value_new_list();
    g_variant_get(answer, "(as)", &files);
    while (g_variant_iter_loop(files, "&s", &file)) fl_value_append_take(paths, fl_value_new_string(file));
    fl_value_set_string(asked->place, "paths", paths);
    tell(asked->channel, "dropped", asked->place);
  } else {
    g_warning("kernoid: the desktop portal gave no files: %s", error->message);
  }
  g_object_unref(asked->channel);
  fl_value_unref(asked->place);
  g_free(asked);
}

void ask_portal(FlMethodChannel* channel, FlValue* place, const gchar* key) {
  g_autoptr(GError) error = nullptr;
  g_autoptr(GDBusConnection) bus = g_bus_get_sync(G_BUS_TYPE_SESSION, nullptr, &error);
  if (bus == nullptr) {
    g_warning("kernoid: no session bus: %s", error->message);
    return;
  }
  Asked* asked = g_new0(Asked, 1);
  asked->channel = FL_METHOD_CHANNEL(g_object_ref(channel));
  asked->place = fl_value_ref(place);
  g_dbus_connection_call(bus, "org.freedesktop.portal.Documents", "/org/freedesktop/portal/documents",
                         "org.freedesktop.portal.FileTransfer", "RetrieveFiles",
                         g_variant_new("(sa{sv})", key, nullptr), G_VARIANT_TYPE("(as)"), G_DBUS_CALL_FLAGS_NONE, -1,
                         nullptr, on_portal_answer, asked);
}

void on_received(GtkWidget* widget, GdkDragContext*, gint x, gint y, GtkSelectionData* data, guint, guint,
                 gpointer channel) {
  g_autoptr(FlValue) place = place_of(widget, x, y);
  g_autofree gchar* target = gdk_atom_name(gtk_selection_data_get_target(data));
  if (g_strcmp0(target, kPortal) == 0) {
    const gint length = gtk_selection_data_get_length(data);
    if (length <= 0) return;
    // Not said to end with a zero.
    g_autofree gchar* key = g_strndup(reinterpret_cast<const gchar*>(gtk_selection_data_get_data(data)), length);
    if (g_utf8_validate(key, -1, nullptr)) ask_portal(FL_METHOD_CHANNEL(channel), place, key);
    return;
  }
  g_auto(GStrv) uris = gtk_selection_data_get_uris(data);
  g_autoptr(FlValue) paths = fl_value_new_list();
  for (gchar** uri = uris; uri != nullptr && *uri != nullptr; uri++) {
    // Null for what is no file of this machine.
    g_autofree gchar* path = g_filename_from_uri(*uri, nullptr, nullptr);
    if (path != nullptr && g_utf8_validate(path, -1, nullptr)) {
      fl_value_append_take(paths, fl_value_new_string(path));
    }
  }
  fl_value_set_string(place, "paths", paths);
  tell(channel, "dropped", place);
}

// X11's window managers place a window anew when it is shown again: it is to come back where it was.
void hide(GtkWindow* window) {
  gint x, y, width, height;
  gtk_window_get_position(window, &x, &y);
  gtk_window_get_size(window, &width, &height);
  gtk_widget_hide(GTK_WIDGET(window));
  gtk_window_move(window, x, y);
  gtk_window_resize(window, width, height);
}

void on_window_call(FlMethodChannel*, FlMethodCall* call, gpointer view) {
  const gchar* method = fl_method_call_get_name(call);
  GtkWidget* widget = gtk_widget_get_toplevel(GTK_WIDGET(view));
  GtkWindow* window = GTK_IS_WINDOW(widget) ? GTK_WINDOW(widget) : nullptr;
  g_autoptr(FlMethodResponse) response = FL_METHOD_RESPONSE(fl_method_success_response_new(nullptr));
  if (g_strcmp0(method, "front") == 0) {
    // Shows it, too, if it is hidden.
    if (window != nullptr) gtk_window_present(window);
  } else if (g_strcmp0(method, "hide") == 0) {
    if (window != nullptr) hide(window);
  } else if (g_strcmp0(method, "minimise") == 0) {
    if (window != nullptr) gtk_window_iconify(window);
  } else {
    g_object_unref(response);
    response = FL_METHOD_RESPONSE(fl_method_not_implemented_response_new());
  }
  fl_method_call_respond(call, response, nullptr);
}

}  // namespace

void kernoid_shell_plugin_register_with_registrar(FlPluginRegistrar* registrar) {
  FlView* view = fl_plugin_registrar_get_view(registrar);
  if (view == nullptr) return;
  GtkWidget* widget = GTK_WIDGET(view);

  // The portal first: where both are offered, the paths may not be readable from here.
  GtkTargetEntry portal = {const_cast<gchar*>(kPortal), GTK_TARGET_OTHER_APP, 0};
  gtk_drag_dest_set(widget, GTK_DEST_DEFAULT_ALL, &portal, 1, GDK_ACTION_COPY);
  gtk_drag_dest_add_uri_targets(widget);

  g_autoptr(FlStandardMethodCodec) codec = fl_standard_method_codec_new();
  FlMethodChannel* channel = fl_method_channel_new(fl_plugin_registrar_get_messenger(registrar),
                                                   "dev.kernoid.kernoid_shell/drop", FL_METHOD_CODEC(codec));
  // The channel lives as long as the view.
  g_object_set_data_full(G_OBJECT(view), "kernoid-shell-drop", channel, g_object_unref);
  FlMethodChannel* window = fl_method_channel_new(fl_plugin_registrar_get_messenger(registrar),
                                                  "dev.kernoid.kernoid_shell/window", FL_METHOD_CODEC(codec));
  g_object_set_data_full(G_OBJECT(view), "kernoid-shell-window", window, g_object_unref);
  fl_method_channel_set_method_call_handler(window, on_window_call, view, nullptr);
  g_signal_connect(widget, "drag-motion", G_CALLBACK(on_motion), channel);
  g_signal_connect(widget, "drag-leave", G_CALLBACK(on_leave), channel);
  g_signal_connect(widget, "drag-data-received", G_CALLBACK(on_received), channel);
}
