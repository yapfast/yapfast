/*
 * Copyright 2025 LiveKit, Inc.
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

#include "livekit/desktop_capturer.h"

#include <mutex>
#include <optional>
#include <string>

#include "modules/desktop_capture/desktop_capture_options.h"
#if defined(WEBRTC_USE_PIPEWIRE)
#include "modules/desktop_capture/linux/wayland/base_capturer_pipewire.h"
#include "modules/desktop_capture/linux/wayland/screencast_portal.h"
#endif
#if defined(_WIN64)
#include "modules/desktop_capture/win/screen_capture_utils.h"
#endif
#if defined(_WIN64) || defined(WEBRTC_USE_X11) || defined(WEBRTC_USE_PIPEWIRE)
#include "modules/desktop_capture/desktop_and_cursor_composer.h"
#endif

#if defined(WEBRTC_MAC) && !defined(WEBRTC_IOS)
#include <CoreGraphics/CoreGraphics.h>
#endif

using SourceList = webrtc::DesktopCapturer::SourceList;

namespace livekit_ffi {

namespace {
std::mutex remembered_mutex;
std::optional<std::string> to_restore;
std::string remembered;

#if defined(WEBRTC_USE_PIPEWIRE)
// Between the portal and its capturer, which asks for a token good only until
// this process ends: takes the lasting one as the screen starts to be shared.
class RememberingNotifier : public webrtc::ScreenCastPortal::PortalNotifier {
 public:
  void OnScreenCastRequestResult(webrtc::xdg_portal::RequestResponse result,
                                 uint32_t stream_node_id,
                                 int fd) override {
    if (result == webrtc::xdg_portal::RequestResponse::kSuccess && portal) {
      std::lock_guard<std::mutex> lock(remembered_mutex);
      remembered = portal->RestoreToken();
    }
    if (capturer) {
      capturer->OnScreenCastRequestResult(result, stream_node_id, fd);
    }
  }
  void OnScreenCastSessionClosed() override {
    if (capturer) {
      capturer->OnScreenCastSessionClosed();
    }
  }

  webrtc::ScreenCastPortal* portal = nullptr;
  webrtc::BaseCapturerPipeWire* capturer = nullptr;
};
#endif
}  // namespace

void restore_screen(rust::Str token) {
  std::lock_guard<std::mutex> lock(remembered_mutex);
  to_restore = std::string(token.data(), token.size());
  remembered.clear();
}

rust::String remembered_screen() {
  std::lock_guard<std::mutex> lock(remembered_mutex);
  // The portal's tokens are ASCII; anything else is no use kept.
  rust::String token = rust::String::lossy(remembered);
  remembered.clear();
  return token;
}

std::unique_ptr<DesktopCapturer> new_desktop_capturer(
    DesktopCapturerOptions options) {
  webrtc::DesktopCaptureOptions webrtc_options =
      webrtc::DesktopCaptureOptions::CreateDefault();
#if defined(_WIN64)
  const bool compose_cursor =
      options.include_cursor && options.source_type == SourceType::Screen;
#elif defined(WEBRTC_USE_PIPEWIRE)
  // Compose the cursor from PipeWire metadata on Wayland and from X11 on X11.
  const bool compose_cursor = options.include_cursor;
#elif defined(WEBRTC_USE_X11)
  // X11 supplies the cursor separately from the captured pixels.
  const bool compose_cursor = options.include_cursor &&
                              !webrtc::DesktopCapturer::IsRunningUnderWayland();
#else
  const bool compose_cursor = false;
#endif
#if defined(WEBRTC_MAC) && !defined(WEBRTC_IOS)
  webrtc_options.set_allow_sck_capturer(true);
  webrtc_options.set_allow_sck_system_picker(options.allow_sck_system_picker);
#endif /* defined(WEBRTC_MAC) && !defined(WEBRTC_IOS) */
#ifdef _WIN64
  switch (options.source_type) {
    case SourceType::Screen:
      webrtc_options.set_allow_wgc_screen_capturer(true);
      break;
    case SourceType::Window:
      webrtc_options.set_allow_wgc_window_capturer(true);
      // https://github.com/webrtc-sdk/webrtc/blob/m137_release/modules/desktop_capture/desktop_capture_options.h#L133-L142
      webrtc_options.set_enumerate_current_process_windows(false);
      break;
    default:
      break;
  }
  webrtc_options.set_allow_directx_capturer(true);
#endif /* _WIN64 */
#ifdef WEBRTC_USE_PIPEWIRE
  webrtc_options.set_allow_pipewire(true);
#endif /* WEBRTC_USE_PIPEWIRE */

  webrtc_options.set_prefer_cursor_embedded(options.include_cursor &&
                                            !compose_cursor);

  std::unique_ptr<webrtc::DesktopCapturer> capturer = nullptr;
  std::shared_ptr<void> kept;
#if defined(WEBRTC_USE_PIPEWIRE)
  std::optional<std::string> token;
  if (options.source_type == SourceType::Screen) {
    std::lock_guard<std::mutex> lock(remembered_mutex);
    token.swap(to_restore);
  }
  if (token && webrtc::DesktopCapturer::IsRunningUnderWayland() &&
      webrtc::BaseCapturerPipeWire::IsSupported()) {
    auto notifier = std::make_shared<RememberingNotifier>();
    auto portal = std::make_unique<webrtc::ScreenCastPortal>(
        webrtc::CaptureType::kScreen, notifier.get());
    portal->SetPersistMode(webrtc::ScreenCastPortal::PersistMode::kPersistent);
    if (!token->empty()) {
      portal->SetRestoreToken(*token);
    }
    notifier->portal = portal.get();
    auto pipewire = std::make_unique<webrtc::BaseCapturerPipeWire>(
        webrtc_options, std::move(portal));
    notifier->capturer = pipewire.get();
    capturer = std::move(pipewire);
    kept = std::move(notifier);
  }
#endif
  if (!capturer) switch (options.source_type) {
    case SourceType::Window:
      capturer = webrtc::DesktopCapturer::CreateWindowCapturer(webrtc_options);
      break;
    case SourceType::Screen:
      capturer = webrtc::DesktopCapturer::CreateScreenCapturer(webrtc_options);
      break;
    case SourceType::Generic:
      capturer = webrtc::DesktopCapturer::CreateGenericCapturer(webrtc_options);
      break;
    default:
      return nullptr;
  }

#if defined(_WIN64)
  if (options.source_type == SourceType::Screen) {
    // DXGI can expose only a subset of the active displays on hybrid GPUs.
    // Use GDI for enumeration and capture if the preferred backend misses any.
    SourceList active_screens;
    SourceList captured_screens;
    if (webrtc::GetScreenList(&active_screens) &&
        (!capturer || !capturer->GetSourceList(&captured_screens) ||
         captured_screens.size() < active_screens.size())) {
      webrtc_options.set_allow_wgc_screen_capturer(false);
      webrtc_options.set_allow_directx_capturer(false);
      capturer = webrtc::DesktopCapturer::CreateScreenCapturer(webrtc_options);
    }
  }
#endif

  if (!capturer) {
    return nullptr;
  }
#if defined(_WIN64) || defined(WEBRTC_USE_X11) || defined(WEBRTC_USE_PIPEWIRE)
  if (compose_cursor) {
    capturer = std::make_unique<webrtc::DesktopAndCursorComposer>(
        std::move(capturer), webrtc_options);
  }
#endif
#if defined(WEBRTC_MAC) && !defined(WEBRTC_IOS)
  const bool lists_displays = options.source_type == SourceType::Screen &&
                              !options.allow_sck_system_picker;
#else
  const bool lists_displays = false;
#endif
  return std::make_unique<DesktopCapturer>(std::move(capturer), lists_displays,
                                           std::move(kept));
}

void DesktopCapturer::start(
    rust::Box<DesktopCapturerCallbackWrapper> callback) {
  this->callback = std::move(callback);
  capturer->Start(this);
}

void DesktopCapturer::OnCaptureResult(
    webrtc::DesktopCapturer::Result result,
    std::unique_ptr<webrtc::DesktopFrame> frame) {
  CaptureResult ret_result = CaptureResult::ErrorPermanent;
  switch (result) {
    case webrtc::DesktopCapturer::Result::SUCCESS:
      ret_result = CaptureResult::Success;
      break;
    case webrtc::DesktopCapturer::Result::ERROR_PERMANENT:
      ret_result = CaptureResult::ErrorPermanent;
      break;
    case webrtc::DesktopCapturer::Result::ERROR_TEMPORARY:
      ret_result = CaptureResult::ErrorTemporary;
      break;
    default:
      break;
  }
  if (callback) {
    (*callback)->on_capture_result(
        ret_result, std::make_unique<DesktopFrame>(std::move(frame)));
  }
}

rust::Vec<Source> DesktopCapturer::get_source_list() const {
#if defined(WEBRTC_MAC) && !defined(WEBRTC_IOS)
  if (lists_displays) {
    rust::Vec<Source> displays{};
    CGDirectDisplayID ids[16];
    uint32_t count = 0;
    if (CGGetActiveDisplayList(16, ids, &count) == kCGErrorSuccess) {
      for (uint32_t index = 0; index < count; index++) {
        displays.push_back(Source{static_cast<uint64_t>(ids[index]),
                                  std::string(),
                                  static_cast<int64_t>(ids[index])});
      }
    }
    return displays;
  }
#endif
  SourceList list{};
  bool res = capturer->GetSourceList(&list);
  rust::Vec<Source> source_list{};
  if (res) {
    for (auto& source : list) {
      source_list.push_back(Source{static_cast<uint64_t>(source.id),
                                   source.title, source.display_id});
    }
  }
  return source_list;
}
}  // namespace livekit_ffi
