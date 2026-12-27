// SPDX-License-Identifier: MIT
// Files dragged onto the app's window, for `KFileDrop` (lib/widgets/drop.dart): Windows tells them to a COM object
// registered for the window (IDropTarget). And the window hidden when it is closed and
// brought to the front (lib/app/window.dart).
#include "include/kernoid_shell/kernoid_shell_plugin.h"

#include <windows.h>

#include <ole2.h>
#include <shellapi.h>

#include <flutter/method_channel.h>
#include <flutter/plugin_registrar_windows.h>
#include <flutter/standard_method_codec.h>

#include <memory>
#include <optional>
#include <string>
#include <utility>
#include <variant>

namespace {

using flutter::EncodableList;
using flutter::EncodableMap;
using flutter::EncodableValue;

std::string Utf8(const std::wstring& wide) {
  if (wide.empty()) return {};
  const int length = static_cast<int>(wide.size());
  const int size = WideCharToMultiByte(CP_UTF8, 0, wide.data(), length, nullptr, 0, nullptr, nullptr);
  std::string text(size, '\0');
  WideCharToMultiByte(CP_UTF8, 0, wide.data(), length, text.data(), size, nullptr, nullptr);
  return text;
}

FORMATETC Files() { return {CF_HDROP, nullptr, DVASPECT_CONTENT, -1, TYMED_HGLOBAL}; }

EncodableList PathsOf(IDataObject* data) {
  EncodableList paths;
  FORMATETC format = Files();
  STGMEDIUM medium = {};
  if (FAILED(data->GetData(&format, &medium))) return paths;
  const HDROP drop = static_cast<HDROP>(medium.hGlobal);
  const UINT count = DragQueryFileW(drop, 0xFFFFFFFF, nullptr, 0);
  for (UINT i = 0; i < count; i++) {
    // As long as it is: paths may be longer than MAX_PATH. The size counts no zero, the copy writes one.
    std::wstring path(DragQueryFileW(drop, i, nullptr, 0) + 1, L'\0');
    path.resize(DragQueryFileW(drop, i, path.data(), static_cast<UINT>(path.size())));
    if (!path.empty()) paths.emplace_back(Utf8(path));
  }
  ReleaseStgMedium(&medium);
  return paths;
}

class DropTarget : public IDropTarget {
 public:
  DropTarget(HWND window, std::unique_ptr<flutter::MethodChannel<>> channel)
      : window_(window), channel_(std::move(channel)) {}
  virtual ~DropTarget() = default;

  // The window goes away: whoever still holds this object says nothing any more.
  void Silence() { channel_.reset(); }

  HRESULT STDMETHODCALLTYPE QueryInterface(REFIID id, void** object) override {
    if (object == nullptr) return E_POINTER;
    *object = nullptr;
    if (id != IID_IUnknown && id != IID_IDropTarget) return E_NOINTERFACE;
    *object = static_cast<IDropTarget*>(this);
    AddRef();
    return S_OK;
  }

  ULONG STDMETHODCALLTYPE AddRef() override { return InterlockedIncrement(&references_); }

  ULONG STDMETHODCALLTYPE Release() override {
    const ULONG left = InterlockedDecrement(&references_);
    if (left == 0) delete this;
    return left;
  }

  HRESULT STDMETHODCALLTYPE DragEnter(IDataObject* data, DWORD keys, POINTL point, DWORD* effect) override {
    FORMATETC format = Files();
    has_files_ = data != nullptr && data->QueryGetData(&format) == S_OK;
    return DragOver(keys, point, effect);
  }

  HRESULT STDMETHODCALLTYPE DragOver(DWORD, POINTL point, DWORD* effect) override {
    *effect = has_files_ ? (*effect & DROPEFFECT_COPY) : DROPEFFECT_NONE;
    if (has_files_) Tell("over", Place(point));
    return S_OK;
  }

  HRESULT STDMETHODCALLTYPE DragLeave() override {
    if (has_files_) Tell("left", EncodableMap());
    has_files_ = false;
    return S_OK;
  }

  HRESULT STDMETHODCALLTYPE Drop(IDataObject* data, DWORD, POINTL point, DWORD* effect) override {
    *effect = has_files_ ? (*effect & DROPEFFECT_COPY) : DROPEFFECT_NONE;
    if (has_files_ && data != nullptr) {
      EncodableMap dropped = Place(point);
      dropped[EncodableValue("paths")] = EncodableValue(PathsOf(data));
      Tell("dropped", std::move(dropped));
    }
    has_files_ = false;
    return S_OK;
  }

 private:
  // In pixels from the top left of the window.
  EncodableMap Place(POINTL point) const {
    POINT place = {point.x, point.y};
    ScreenToClient(window_, &place);
    return {{EncodableValue("x"), EncodableValue(static_cast<double>(place.x))},
            {EncodableValue("y"), EncodableValue(static_cast<double>(place.y))}};
  }

  void Tell(const char* what, EncodableMap arguments) {
    if (channel_) channel_->InvokeMethod(what, std::make_unique<EncodableValue>(std::move(arguments)));
  }

  LONG references_ = 1;
  HWND window_;
  std::unique_ptr<flutter::MethodChannel<>> channel_;
  bool has_files_ = false;
};

// Windows lets only the program in front give that place away: for a moment this thread shares the input of its.
void BringToFront(HWND view) {
  const HWND window = GetAncestor(view, GA_ROOT);
  if (window == nullptr) return;
  if (!IsWindowVisible(window)) ShowWindow(window, SW_SHOW);
  if (IsIconic(window)) ShowWindow(window, SW_RESTORE);
  const DWORD own = GetCurrentThreadId();
  const DWORD other = GetWindowThreadProcessId(GetForegroundWindow(), nullptr);
  const bool shared = other != 0 && other != own && AttachThreadInput(other, own, TRUE);
  SetForegroundWindow(window);
  if (shared) AttachThreadInput(other, own, FALSE);
}

class KernoidShellPlugin : public flutter::Plugin {
 public:
  KernoidShellPlugin(flutter::PluginRegistrarWindows* registrar, HWND window,
                     std::unique_ptr<flutter::MethodChannel<>> channel,
                     std::unique_ptr<flutter::MethodChannel<>> window_channel)
      // Dragging needs OLE on this thread; it counts who asked for it.
      : registrar_(registrar), window_(window), has_ole_(SUCCEEDED(OleInitialize(nullptr))),
        target_(new DropTarget(window, std::move(channel))), window_channel_(std::move(window_channel)) {
    if (has_ole_) RegisterDragDrop(window_, target_);
    window_channel_->SetMethodCallHandler([this](const auto& call, auto result) {
      if (call.method_name() == "front") {
        BringToFront(window_);
      } else if (call.method_name() == "hideOnClose") {
        const auto* on = std::get_if<bool>(call.arguments());
        hide_on_close_ = on != nullptr && *on;
      } else {
        return result->NotImplemented();
      }
      result->Success();
    });
    top_level_ = registrar_->RegisterTopLevelWindowProcDelegate(
        [this](HWND window, UINT message, WPARAM, LPARAM) -> std::optional<LRESULT> {
          if (message != WM_CLOSE || !hide_on_close_) return std::nullopt;
          ShowWindow(window, SW_HIDE);
          return 0;
        });
  }

  ~KernoidShellPlugin() override {
    registrar_->UnregisterTopLevelWindowProcDelegate(top_level_);
    window_channel_->SetMethodCallHandler(nullptr);
    target_->Silence();
    if (has_ole_) RevokeDragDrop(window_);
    target_->Release();
    if (has_ole_) OleUninitialize();
  }

  KernoidShellPlugin(const KernoidShellPlugin&) = delete;
  KernoidShellPlugin& operator=(const KernoidShellPlugin&) = delete;

 private:
  flutter::PluginRegistrarWindows* registrar_;
  HWND window_;
  bool has_ole_;
  DropTarget* target_;
  std::unique_ptr<flutter::MethodChannel<>> window_channel_;
  int top_level_ = 0;
  bool hide_on_close_ = false;
};

}  // namespace

void KernoidShellPluginRegisterWithRegistrar(FlutterDesktopPluginRegistrarRef registrar_ref) {
  auto* registrar = flutter::PluginRegistrarManager::GetInstance()
                        ->GetRegistrar<flutter::PluginRegistrarWindows>(registrar_ref);
  if (registrar->GetView() == nullptr) return;
  registrar->AddPlugin(std::make_unique<KernoidShellPlugin>(
      registrar, registrar->GetView()->GetNativeWindow(),
      std::make_unique<flutter::MethodChannel<>>(registrar->messenger(), "dev.kernoid.kernoid_shell/drop",
                                                 &flutter::StandardMethodCodec::GetInstance()),
      std::make_unique<flutter::MethodChannel<>>(registrar->messenger(), "dev.kernoid.kernoid_shell/window",
                                                 &flutter::StandardMethodCodec::GetInstance())));
}
