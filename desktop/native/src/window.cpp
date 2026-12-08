#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#define UNICODE
#define _UNICODE
#include <windows.h>
#include <windowsx.h>
#include <dcomp.h>
#include <ole2.h>
#include <dwmapi.h>
#include <commdlg.h>
#include <shellapi.h>
#include <shlobj.h>
#include <shlwapi.h>
#include <wrl.h>
#include <WebView2.h>
#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstring>
#include <cstdlib>
#include <iterator>
#include <memory>
#include <set>
#include <string>
#include <vector>
#include "screen_toast.h"
#include "spout_output.h"
#include "window_geometry.h"

using Microsoft::WRL::Callback;
using Microsoft::WRL::ComPtr;

extern "C" void ns_message(void*, int, const char*);
extern "C" void ns_drain(void*);
extern "C" void ns_restart(void*);
extern "C" bool ns_import(void*, const char*, bool);
extern "C" bool ns_audcore_input(void*, const char*);
extern "C" void ns_editing(void*, bool, bool);
extern "C" void ns_restore_window_geometry(void*);
extern "C" void ns_window_geometry_changed(void*);
extern "C" void ns_spout_status(void*, const char*, bool);
extern "C" void ns_log_webview_failure(int, unsigned);
extern "C" const char* ns_text(const void*, const char*);
extern "C" void ns_menu_items(void*, void*, void (*)(void*, int, const char*, const char*, bool, bool));
extern "C" void ns_menu_command(void*, const char*);
extern "C" const unsigned char* ns_asset(void*, const char*, size_t*);

namespace {
constexpr UINT Wake = WM_APP + 1, Tray = WM_APP + 2, ImportSkin = WM_APP + 3, Editing = WM_APP + 4, RestartDesktop = WM_APP + 5;
constexpr UINT SpoutStatus = WM_APP + 6;
constexpr UINT DragEffect = WM_APP + 7;
constexpr UINT WindowGeometryChanged = WM_APP + 8;
constexpr UINT_PTR SpoutStartup = 1;
constexpr int SettingsView = 1, SpoutView = 2;
constexpr wchar_t SkinOrigin[] = L"https://skins.nowsub.invalid/";
constexpr char SkinUrl[] = "https://skins.nowsub.invalid";
constexpr wchar_t SpoutFramePrefix[] = L"\"NowSub.SpoutFrame:";
constexpr wchar_t Origin[] = L"https://app.nowsub.invalid";
constexpr wchar_t ClassName[] = L"NowSub.ChromeCaption";
std::atomic<HWND> wake_window;
constexpr UINT ZOrderOnly = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
constexpr UINT FirstDynamicMenuItem = 16;
constexpr ULONG_PTR SkinImportMessage = 0x4e53534b;
constexpr ULONG_PTR AudcoreInputMessage = 0x4e534658;

void set_topmost(HWND hwnd, bool enabled) {
    const bool topmost = (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST) != 0;
    if (topmost == enabled) return;
    SetWindowPos(hwnd, enabled ? HWND_TOPMOST : HWND_NOTOPMOST, 0, 0, 0, 0, ZOrderOnly);
}

constexpr int SettingsEdge = 4;
constexpr int SettingsMinWidth = 640, SettingsMinHeight = 500;

bool monitor_work_area(HMONITOR monitor, RECT& area) {
    MONITORINFO info{sizeof(info)};
    if (!GetMonitorInfoW(monitor, &info)) return false;
    area = info.rcWork;
    return area.right > area.left && area.bottom > area.top;
}

constexpr RECT fit_window_rect(RECT bounds, const RECT& area) {
    const LONG width = std::clamp(bounds.right - bounds.left, 1L, area.right - area.left);
    const LONG height = std::clamp(bounds.bottom - bounds.top, 1L, area.bottom - area.top);
    const LONG x = std::clamp(bounds.left, area.left, area.right - width);
    const LONG y = std::clamp(bounds.top, area.top, area.bottom - height);
    return {x, y, x + width, y + height};
}

constexpr RECT limit_window_rect(RECT bounds, const RECT& area) {
    const auto fit = fit_window_rect(bounds, area);
    const LONG width = fit.right - fit.left, height = fit.bottom - fit.top;
    const LONG x = std::clamp(bounds.left, area.left - width / 2, area.right - width + width / 2);
    const LONG visible_width = std::min(x + width, area.right) - std::max(x, area.left);
    // Even at a corner, keep at least half of the window area visible.
    const auto pixels = static_cast<long long>(width) * height;
    const LONG visible_height = static_cast<LONG>((pixels + 2LL * visible_width - 1) / (2LL * visible_width));
    const LONG y = std::clamp(bounds.top, area.top - height + visible_height, area.bottom - visible_height);
    return {x, y, x + width, y + height};
}

void keep_window_on_screen(HWND hwnd, bool fully_visible = false) {
    RECT bounds{}, area{};
    if (IsIconic(hwnd) || IsZoomed(hwnd) || !GetWindowRect(hwnd, &bounds)
        || !monitor_work_area(MonitorFromRect(&bounds, MONITOR_DEFAULTTONEAREST), area)) return;
    const auto fit = fully_visible ? fit_window_rect(bounds, area) : limit_window_rect(bounds, area);
    if (!EqualRect(&fit, &bounds))
        SetWindowPos(hwnd, nullptr, fit.left, fit.top, fit.right-fit.left, fit.bottom-fit.top,
            SWP_NOZORDER | SWP_NOACTIVATE);
}

void constrain_window_position(HWND hwnd, WINDOWPOS& position, HMONITOR monitor) {
    constexpr UINT geometry = SWP_NOMOVE | SWP_NOSIZE;
    if ((position.flags & geometry) == geometry || IsIconic(hwnd) || IsZoomed(hwnd)) return;

    RECT current{};
    if (!GetWindowRect(hwnd, &current)) return;
    const LONG x = position.flags & SWP_NOMOVE ? current.left : position.x;
    const LONG y = position.flags & SWP_NOMOVE ? current.top : position.y;
    const LONG width = position.flags & SWP_NOSIZE ? current.right - current.left : position.cx;
    const LONG height = position.flags & SWP_NOSIZE ? current.bottom - current.top : position.cy;
    const RECT proposed{x, y, x + width, y + height};
    RECT area{};
    if (!monitor) monitor = MonitorFromRect(&proposed, MONITOR_DEFAULTTONEAREST);
    if (!monitor_work_area(monitor, area)) return;

    const auto fit = limit_window_rect(proposed, area);
    if (fit.left != x || fit.top != y) {
        position.x = fit.left;
        position.y = fit.top;
        position.flags &= ~SWP_NOMOVE;
    }
    if (fit.right - fit.left != width || fit.bottom - fit.top != height) {
        position.cx = fit.right - fit.left;
        position.cy = fit.bottom - fit.top;
        position.flags &= ~SWP_NOSIZE;
    }
}

LRESULT settings_hit_test(HWND hwnd, LPARAM point) {
    RECT bounds{};
    GetWindowRect(hwnd, &bounds);
    const int x = GET_X_LPARAM(point), y = GET_Y_LPARAM(point);
    const UINT dpi = GetDpiForWindow(hwnd);
    // 与网页关闭按钮的 46 × 32 逻辑像素点击区对应。
    if (x >= bounds.right - MulDiv(46, dpi, 96) && y < bounds.top + MulDiv(32, dpi, 96))
        return HTCLIENT;
    const int edge = MulDiv(SettingsEdge, dpi, 96), corner = MulDiv(12, dpi, 96);
    const bool left = x < bounds.left + edge, right = x >= bounds.right - edge;
    const bool top = y < bounds.top + edge, bottom = y >= bounds.bottom - edge;
    if (left || right) {
        if (y < bounds.top + corner) return left ? HTTOPLEFT : HTTOPRIGHT;
        if (y >= bounds.bottom - corner) return left ? HTBOTTOMLEFT : HTBOTTOMRIGHT;
        return left ? HTLEFT : HTRIGHT;
    }
    if (top || bottom) {
        if (x < bounds.left + corner) return top ? HTTOPLEFT : HTBOTTOMLEFT;
        if (x >= bounds.right - corner) return top ? HTTOPRIGHT : HTBOTTOMRIGHT;
        return top ? HTTOP : HTBOTTOM;
    }
    return HTCLIENT;
}

LPCWSTR resize_cursor(UINT edge) {
    switch (edge) {
    case HTLEFT: case HTRIGHT: return IDC_SIZEWE;
    case HTTOP: case HTBOTTOM: return IDC_SIZENS;
    case HTTOPLEFT: case HTBOTTOMRIGHT: return IDC_SIZENWSE;
    case HTTOPRIGHT: case HTBOTTOMLEFT: return IDC_SIZENESW;
    default: return nullptr;
    }
}

std::wstring wide(const char* value) {
    if (!value || !*value) return {};
    int size = MultiByteToWideChar(CP_UTF8, 0, value, -1, nullptr, 0);
    if (size < 1) return {};
    std::wstring out(size, L'\0');
    MultiByteToWideChar(CP_UTF8, 0, value, -1, out.data(), size);
    out.pop_back();
    return out;
}

std::string utf8(const wchar_t* value) {
    if (!value || !*value) return {};
    int size = WideCharToMultiByte(CP_UTF8, 0, value, -1, nullptr, 0, nullptr, nullptr);
    if (size < 1) return {};
    std::string out(size, '\0');
    WideCharToMultiByte(CP_UTF8, 0, value, -1, out.data(), size, nullptr, nullptr);
    out.pop_back();
    return out;
}

struct Host;
struct View {
    Host* host{};
    int mode{};
    HWND hwnd{};
    unsigned generation{};
    bool wanted{}, ready{}, pending{};
    bool locked{}, through{}, settings_clip{};
    bool drag_pending{}, moving_window{};
    UINT resize_edge{};
    double content_top{}, content_bottom{1}, handle_x{1}, handle_y{1};
    POINT pressed{};
    RECT initial_bounds{};
    SIZE settings_region_size{};
    UINT settings_region_dpi{};
    ComPtr<ICoreWebView2Controller> controller;
    ComPtr<ICoreWebView2CompositionController> composition;
    ComPtr<ICoreWebView2> web;
    ComPtr<IDCompositionDevice> device;
    ComPtr<IDCompositionTarget> target;
    ComPtr<IDCompositionVisual> visual;
    std::wstring document() const {
        if (mode == SpoutView) return std::wstring(Origin) + L"/spout.html";
        return std::wstring(Origin) + L"/index.html?view=" + (mode == SettingsView ? L"settings" : L"caption");
    }
    void resize() {
        RECT rect{};
        if (!GetClientRect(hwnd, &rect)) return;
        if (mode) {
            const UINT dpi = GetDpiForWindow(hwnd);
            if (settings_clip && rect.right > 0 && rect.bottom > 0
                && (dpi != settings_region_dpi || rect.right != settings_region_size.cx
                    || rect.bottom != settings_region_size.cy)) {
                settings_region_size = {rect.right, rect.bottom};
                settings_region_dpi = dpi;
                const int diameter = MulDiv(14, dpi, 96);
                auto region = CreateRoundRectRgn(0, 0, rect.right + 1, rect.bottom + 1, diameter, diameter);
                if (region && !SetWindowRgn(hwnd, region, TRUE)) DeleteObject(region);
            }
            InvalidateRect(hwnd, nullptr, FALSE);
        }
        if (controller && !IsRectEmpty(&rect)) controller->put_Bounds(rect);
    }
    void release() {
        ++generation;
        pending = ready = false;
        if (composition) composition->put_RootVisualTarget(nullptr);
        if (controller) controller->Close();
        web.Reset();
        composition.Reset();
        controller.Reset();
        if (target) target->SetRoot(nullptr);
        if (device) device->Commit();
        visual.Reset();
        target.Reset();
        device.Reset();
    }
    void hide();
};

struct CaptionOptions {
    bool visible{true}, frame{}, taskbar{true}, locked{}, through{}, topmost{true};
    UINT opacity{100};
};

struct Host {
    void* app{};
    HWND dispatch{};
    bool standalone{}, owns_service{}, exiting{}, hovering_caption{}, settings_positioned{};
    bool geometry_pending{};
    std::wstring runtime, state, profile;
    std::wstring effect_to_drag;
    View caption, settings, spout;
    std::unique_ptr<SpoutOutput> spout_sender;
    ComPtr<ICoreWebView2SharedBuffer> spout_buffer;
    UINT64 spout_buffer_id{};
    SIZE spout_size{};
    bool spout_failed{};
    ScreenToast toast;
    CaptionOptions caption_options;
    ComPtr<ICoreWebView2Environment> environment;
    NOTIFYICONDATAW tray{};
    bool tray_visible{};
    Host() {
        caption.host = settings.host = spout.host = this;
        settings.mode = SettingsView;
        spout.mode = SpoutView;
    }
    void open(View& view, bool active);
    void notify_geometry() {
        if (!exiting && !geometry_pending) {
            geometry_pending = true;
            PostMessageW(dispatch, WindowGeometryChanged, 0, 0);
        }
    }
    void start(View& view);
    HRESULT init(View& view, unsigned serial, ICoreWebView2Controller*, ICoreWebView2CompositionController*);
    void set_spout(bool enabled);
    void set_spout_size(SIZE size);
    void share_spout_buffer();
    void spout_frame(LPCWSTR message);
    void fail_view(View& view, HRESULT result);
    void menu();
    void apply_caption_options();
    void update_tray();
    std::wstring text(const char* key) const { return wide(ns_text(app, key)); }

    void show_toast(const std::wstring& text) {
        if (!exiting) toast.show(settings.wanted ? settings.hwnd :
            caption.wanted ? caption.hwnd : GetForegroundWindow(), text);
    }
    void hover(bool value) {
        if (hovering_caption == value) return;
        hovering_caption = value;
        PostMessageW(dispatch, Editing, 0, 0);
    }
    void update_settings_z_order() {
        const bool caption_topmost = (GetWindowLongPtrW(caption.hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST) != 0;
        set_topmost(settings.hwnd, caption_topmost && caption.wanted && settings.wanted);
    }
    void exit() {
        if (exiting) return;
        exiting = true;
        wake_window.store(nullptr);
        if (tray_visible) Shell_NotifyIconW(NIM_DELETE, &tray);
        caption.hide();
        settings.hide();
        set_spout(false);
        PostQuitMessage(0);
    }
    void error(HRESULT code, int mode = -1) {
        if (exiting) return;
        ns_log_webview_failure(mode, static_cast<unsigned>(code));
        wchar_t message[160];
        swprintf_s(message, L"0x%08X", static_cast<unsigned>(code));
        const auto detail = text("webviewError") + L"\n" + message;
        MessageBoxW(caption.hwnd, detail.c_str(), text("captionTitle").c_str(), MB_OK | MB_ICONERROR);
    }
};

bool import_dropped_files(Host& host, HDROP drop) {
    bool imported = false;
    const UINT count = std::min<UINT>(32, DragQueryFileW(drop, 0xffffffff, nullptr, 0));
    for (UINT i = 0; i < count; ++i) {
        const auto size = DragQueryFileW(drop, i, nullptr, 0);
        if (!size) continue;
        std::wstring path(size + 1, L'\0');
        if (DragQueryFileW(drop, i, path.data(), size + 1)) {
            if (ns_import(host.app, utf8(path.c_str()).c_str(), true)) imported = true;
        }
    }
    return imported;
}

class EffectDropSource final : public Microsoft::WRL::RuntimeClass<
    Microsoft::WRL::RuntimeClassFlags<Microsoft::WRL::ClassicCom>, IDropSource> {
public:
    HRESULT STDMETHODCALLTYPE QueryContinueDrag(BOOL escape, DWORD keys) override {
        if (escape) return DRAGDROP_S_CANCEL;
        return keys & MK_LBUTTON ? S_OK : DRAGDROP_S_DROP;
    }
    HRESULT STDMETHODCALLTYPE GiveFeedback(DWORD) override { return DRAGDROP_S_USEDEFAULTCURSORS; }
};

class FileDropTarget final : public Microsoft::WRL::RuntimeClass<
    Microsoft::WRL::RuntimeClassFlags<Microsoft::WRL::ClassicCom>, IDropTarget> {
    View& view;
    bool contains_files{};
    FORMATETC format{CF_HDROP, nullptr, DVASPECT_CONTENT, -1, TYMED_HGLOBAL};

    bool can_copy(DWORD effect) const {
        return view.wanted && !view.through && (effect & DROPEFFECT_COPY);
    }

public:
    explicit FileDropTarget(View& target) : view(target) {}

    HRESULT STDMETHODCALLTYPE DragEnter(IDataObject* data, DWORD keys, POINTL point, DWORD* effect) override {
        contains_files = data && data->QueryGetData(&format) == S_OK;
        return DragOver(keys, point, effect);
    }

    HRESULT STDMETHODCALLTYPE DragOver(DWORD, POINTL, DWORD* effect) override {
        *effect = contains_files && can_copy(*effect) ? DROPEFFECT_COPY : DROPEFFECT_NONE;
        return S_OK;
    }

    HRESULT STDMETHODCALLTYPE DragLeave() override {
        contains_files = false;
        return S_OK;
    }

    HRESULT STDMETHODCALLTYPE Drop(IDataObject* data, DWORD, POINTL, DWORD* effect) override {
        const bool copy = can_copy(*effect);
        contains_files = false;
        *effect = DROPEFFECT_NONE;
        STGMEDIUM medium{};
        if (copy && data && SUCCEEDED(data->GetData(&format, &medium))) {
            if (medium.tymed == TYMED_HGLOBAL && medium.hGlobal &&
                import_dropped_files(*view.host, reinterpret_cast<HDROP>(medium.hGlobal))) {
                *effect = DROPEFFECT_COPY;
            }
            ReleaseStgMedium(&medium);
        }
        return S_OK;
    }
};

void View::hide() {
    ShowWindow(hwnd, SW_HIDE);
    wanted = false;
    host->update_settings_z_order();
    if (mode) {
        if (!host->exiting) host->apply_caption_options();
        PostMessageW(host->dispatch, Editing, 0, 0);
    }
    release();
}

LRESULT CALLBACK window_proc(HWND hwnd, UINT message, WPARAM wparam, LPARAM lparam) {
    if (message == WM_NCCREATE) {
        auto view = static_cast<View*>(reinterpret_cast<CREATESTRUCTW*>(lparam)->lpCreateParams);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(view));
        view->hwnd = hwnd;
    }
    auto view = reinterpret_cast<View*>(GetWindowLongPtrW(hwnd, GWLP_USERDATA));
    if (!view) return DefWindowProcW(hwnd, message, wparam, lparam);
    auto& host = *view->host;
    switch (message) {
    case WM_NCCALCSIZE:
        if (view->mode) return 0;
        break;
    case WM_ERASEBKGND: return 1;
    case WM_PAINT:
        if (view->mode) {
            PAINTSTRUCT paint{};
            HDC dc = BeginPaint(hwnd, &paint);
            SetDCBrushColor(dc, RGB(21, 22, 22));
            auto brush = static_cast<HBRUSH>(GetStockObject(DC_BRUSH));
            FillRect(dc, &paint.rcPaint, brush);
            EndPaint(hwnd, &paint);
            return 0;
        }
        break;
    case WM_SIZE:
        view->resize();
        if (!view->mode && view->wanted && !IsIconic(hwnd)) host.notify_geometry();
        return 0;
    case WM_MOVE:
        if (view->controller) view->controller->NotifyParentWindowPositionChanged();
        if (!view->mode && view->wanted && !IsIconic(hwnd)) host.notify_geometry();
        return 0;
    case WM_WINDOWPOSCHANGING:
        if (view->mode != SpoutView) {
            const auto result = DefWindowProcW(hwnd, message, wparam, lparam);
            HMONITOR monitor{};
            POINT cursor{};
            if (view->moving_window && GetCursorPos(&cursor))
                monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
            else if (view->resize_edge)
                monitor = MonitorFromRect(&view->initial_bounds, MONITOR_DEFAULTTONEAREST);
            constrain_window_position(hwnd, *reinterpret_cast<WINDOWPOS*>(lparam), monitor);
            return result;
        }
        break;
    case WM_MOVING:
        if (!view->mode) {
            auto& bounds = *reinterpret_cast<RECT*>(lparam);
            RECT area{};
            if (monitor_work_area(MonitorFromRect(&bounds, MONITOR_DEFAULTTONEAREST), area))
                bounds = limit_window_rect(bounds, area);
            return TRUE;
        }
        break;
    case WM_GETMINMAXINFO:
        if (view->mode) {
            const UINT dpi = GetDpiForWindow(hwnd);
            auto info = reinterpret_cast<MINMAXINFO*>(lparam);
            info->ptMinTrackSize = {MulDiv(SettingsMinWidth, dpi, 96), MulDiv(SettingsMinHeight, dpi, 96)};
            RECT area{};
            if (view->mode == SettingsView &&
                monitor_work_area(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), area)) {
                const LONG width = area.right - area.left, height = area.bottom - area.top;
                info->ptMinTrackSize = {std::min(info->ptMinTrackSize.x, width), std::min(info->ptMinTrackSize.y, height)};
                info->ptMaxTrackSize = {width, height};
            }
            return 0;
        }
        break;
    case WM_DISPLAYCHANGE:
    case WM_EXITSIZEMOVE:
        if (view->mode != SpoutView && view->wanted) keep_window_on_screen(hwnd);
        break;
    case WM_SETTINGCHANGE:
        if (wparam == SPI_SETWORKAREA && view->mode != SpoutView && view->wanted)
            keep_window_on_screen(hwnd);
        break;
    case WM_DPICHANGED: {
        const auto& r = *reinterpret_cast<const RECT*>(lparam);
        SetWindowPos(hwnd, nullptr, r.left, r.top, r.right-r.left, r.bottom-r.top, SWP_NOACTIVATE | SWP_NOZORDER);
        return 0;
    }
    case WM_CLOSE:
        if (view->mode) view->hide(); else host.exit();
        return 0;
    case WM_KEYDOWN:
        if (!view->mode && (wparam == VK_TAB || wparam == VK_SPACE)) { host.open(host.settings, true); return 0; }
        break;
    case WM_NCHITTEST:
        if (view->mode) return settings_hit_test(hwnd, lparam);
        if (!view->mode) {
            if (view->through) return HTTRANSPARENT;
            if (!view->locked && host.hovering_caption) {
                RECT client{};
                GetClientRect(hwnd, &client);
                POINT point{GET_X_LPARAM(lparam), GET_Y_LPARAM(lparam)};
                ScreenToClient(hwnd, &point);
                const int handle = MulDiv(19, GetDpiForWindow(hwnd), 96);
                const auto x = client.right * view->handle_x;
                const auto y = client.bottom * view->handle_y;
                if (std::abs(point.x - x) <= handle && std::abs(point.y - y) <= handle)
                    return HTBOTTOMRIGHT;
                if (point.y < client.bottom * view->content_top) return HTTOP;
                if (point.y >= client.bottom * view->content_bottom) return HTBOTTOM;
            }
            if (!view->locked && !(GetWindowLongPtrW(hwnd, GWL_STYLE) & WS_CAPTION)) {
                RECT r{};
                GetWindowRect(hwnd, &r);
                const int x = GET_X_LPARAM(lparam), y = GET_Y_LPARAM(lparam);
                const int edge = MulDiv(10, GetDpiForWindow(hwnd), 96);
                const bool left = x < r.left + edge, right = x >= r.right - edge;
                const bool top = y < r.top + edge, bottom = y >= r.bottom - edge;
                if (left) return top ? HTTOPLEFT : bottom ? HTBOTTOMLEFT : HTLEFT;
                if (right) return top ? HTTOPRIGHT : bottom ? HTBOTTOMRIGHT : HTRIGHT;
                if (top || bottom) return top ? HTTOP : HTBOTTOM;
            }
        }
        break;
    case WM_SETCURSOR:
        if (auto cursor = resize_cursor(view->resize_edge ? view->resize_edge : LOWORD(lparam))) {
            SetCursor(LoadCursorW(nullptr, cursor));
            return TRUE;
        }
        if (!view->mode && !view->locked && !view->through && LOWORD(lparam) == HTCLIENT) {
            SetCursor(LoadCursorW(nullptr, IDC_SIZEALL));
            return TRUE;
        }
        break;
    case WM_SYSCOMMAND:
        if (!view->mode && view->locked && ((wparam & 0xfff0) == SC_MOVE || (wparam & 0xfff0) == SC_SIZE))
            return 0;
        break;
    case WM_RBUTTONUP:
    case WM_NCRBUTTONUP:
    case WM_CONTEXTMENU: host.menu(); return 0;
    case WM_DROPFILES: {
        const auto drop = reinterpret_cast<HDROP>(wparam);
        if (!view->through) import_dropped_files(host, drop);
        DragFinish(drop);
        return 0;
    }
    case WM_NCLBUTTONDOWN:
        if (view->mode && wparam == HTCAPTION) {
            if (GetAsyncKeyState(VK_LBUTTON) & 0x8000) {
                GetCursorPos(&view->pressed);
                GetWindowRect(hwnd, &view->initial_bounds);
                view->moving_window = true;
                SetCapture(hwnd);
            }
            return 0;
        }
        if (resize_cursor(static_cast<UINT>(wparam))
            && (view->mode || (!view->locked && !view->through
                && !(GetWindowLongPtrW(hwnd, GWL_STYLE) & WS_CAPTION)))) {
            if (view->mode && !(GetAsyncKeyState(VK_LBUTTON) & 0x8000)) return 0;
            GetCursorPos(&view->pressed);
            GetWindowRect(hwnd, &view->initial_bounds);
            view->resize_edge = static_cast<UINT>(wparam);
            SetCapture(hwnd);
            return 0;
        }
        break;
    case WM_LBUTTONDOWN:
        if (!view->mode && !view->locked && !view->through) {
            GetCursorPos(&view->pressed);
            view->drag_pending = true;
            SetCapture(hwnd);
            return 0;
        }
        break;
    case WM_NCMOUSEMOVE:
    case WM_MOUSEMOVE:
        if (!view->mode && !view->through) {
            const auto flags = static_cast<DWORD>(TME_LEAVE | (message == WM_NCMOUSEMOVE ? TME_NONCLIENT : 0));
            TRACKMOUSEEVENT track{sizeof(track), flags, hwnd, 0};
            TrackMouseEvent(&track);
            host.hover(true);
        }
        if (view->resize_edge || view->drag_pending || view->moving_window) {
            POINT p{};
            GetCursorPos(&p);
            const int dx = p.x-view->pressed.x, dy = p.y-view->pressed.y;
            if (view->moving_window) {
                SetWindowPos(hwnd, nullptr, view->initial_bounds.left + dx, view->initial_bounds.top + dy,
                    0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            } else if (view->resize_edge) {
                auto r = view->initial_bounds;
                const UINT dpi = GetDpiForWindow(hwnd);
                const UINT edge = view->resize_edge;
                LONG min_width = MulDiv(view->mode ? SettingsMinWidth : 220, dpi, 96);
                LONG min_height = MulDiv(view->mode ? SettingsMinHeight : 72, dpi, 96);
                const bool left = edge == HTLEFT || edge == HTTOPLEFT || edge == HTBOTTOMLEFT;
                const bool top = edge == HTTOP || edge == HTTOPLEFT || edge == HTTOPRIGHT;
                RECT area{};
                const bool settings_area = view->mode == SettingsView &&
                    monitor_work_area(MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST), area);
                const LONG max_width = area.right - area.left, max_height = area.bottom - area.top;
                if (settings_area) {
                    min_width = std::min(min_width, max_width);
                    min_height = std::min(min_height, max_height);
                }
                if (left)
                    r.left = std::min<LONG>(r.left + dx, r.right - min_width);
                if (edge == HTRIGHT || edge == HTTOPRIGHT || edge == HTBOTTOMRIGHT)
                    r.right = std::max<LONG>(r.right + dx, r.left + min_width);
                if (top)
                    r.top = std::min<LONG>(r.top + dy, r.bottom - min_height);
                if (edge == HTBOTTOM || edge == HTBOTTOMLEFT || edge == HTBOTTOMRIGHT)
                    r.bottom = std::max<LONG>(r.bottom + dy, r.top + min_height);
                if (settings_area) {
                    if (left) r.left = std::max(r.left, r.right - max_width);
                    else r.right = std::min(r.right, r.left + max_width);
                    if (top) r.top = std::max(r.top, r.bottom - max_height);
                    else r.bottom = std::min(r.bottom, r.top + max_height);
                }
                SetWindowPos(hwnd, nullptr, r.left, r.top, r.right-r.left, r.bottom-r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            } else if (abs(dx) >= GetSystemMetrics(SM_CXDRAG) || abs(dy) >= GetSystemMetrics(SM_CYDRAG)) {
                ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION, MAKELPARAM(p.x, p.y));
            }
            return 0;
        }
        break;
    case WM_MOUSELEAVE:
    case WM_NCMOUSELEAVE:
        if (!view->mode) {
            POINT p{};
            GetCursorPos(&p);
            if (GetAncestor(WindowFromPoint(p), GA_ROOT) != hwnd) host.hover(false);
        }
        break;
    case WM_LBUTTONUP:
        if (view->drag_pending || view->resize_edge || view->moving_window) {
            ReleaseCapture();
            return 0;
        }
        break;
    case WM_CAPTURECHANGED:
        view->drag_pending = false;
        view->moving_window = false;
        view->resize_edge = 0;
        break;
    case WM_LBUTTONDBLCLK:
        if (!view->mode && !view->through) {
            if (GetCapture() == hwnd) ReleaseCapture();
            host.open(host.settings, true);
            return 0;
        }
        break;
    }
    return DefWindowProcW(hwnd, message, wparam, lparam);
}

LRESULT CALLBACK dispatch_proc(HWND hwnd, UINT message, WPARAM wparam, LPARAM lparam) {
    if (message == WM_NCCREATE)
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(reinterpret_cast<CREATESTRUCTW*>(lparam)->lpCreateParams));
    auto host = reinterpret_cast<Host*>(GetWindowLongPtrW(hwnd, GWLP_USERDATA));
    if (!host) return DefWindowProcW(hwnd, message, wparam, lparam);
    switch (message) {
    case Wake:
        if (!host->exiting) ns_drain(host->app);
        return 0;
    case SpoutStatus:
        if (!host->exiting && host->spout.wanted) {
            const auto status = host->spout_sender ? host->spout_sender->status() : SpoutOutput::Status{};
            ns_spout_status(host->app, status.name.c_str(), host->spout_failed || status.failed);
        }
        return 0;
    case WM_TIMER:
        if (wparam == SpoutStartup && host->spout.wanted)
            host->fail_view(host->spout, HRESULT_FROM_WIN32(WAIT_TIMEOUT));
        return 0;
    case RestartDesktop:
        if (host->owns_service) ns_restart(host->app);
        return 0;
    case DragEffect: {
        std::wstring file;
        file.swap(host->effect_to_drag);
        if (host->exiting || file.empty() || !(GetAsyncKeyState(VK_LBUTTON) & 0x8000)) return 0;
        ComPtr<IShellItem> item;
        ComPtr<IDataObject> data;
        if (FAILED(SHCreateItemFromParsingName(file.c_str(), nullptr, IID_PPV_ARGS(&item))) ||
            FAILED(item->BindToHandler(nullptr, BHID_DataObject, IID_PPV_ARGS(&data)))) return 0;
        const auto source = Microsoft::WRL::Make<EffectDropSource>();
        if (!source) return 0;
        if (GetCapture() == host->settings.hwnd) ReleaseCapture();
        DWORD effect{};
        DoDragDrop(data.Get(), source.Get(), DROPEFFECT_COPY, &effect);
        return 0;
    }
    case WM_COPYDATA: {
        const auto data = reinterpret_cast<const COPYDATASTRUCT*>(lparam);
        if (!data || !data->lpData ||
            data->cbData < 2 || data->cbData > 65536) return FALSE;
        const auto path = static_cast<const char*>(data->lpData);
        if (path[data->cbData - 1] != '\0') return FALSE;
        if (data->dwData == AudcoreInputMessage) {
            if (host->exiting || data->cbData > 65 || strlen(path) + 1 != data->cbData ||
                !ns_audcore_input(host->app, path)) return FALSE;
            host->open(host->settings, true);
            return TRUE;
        }
        if (data->dwData != SkinImportMessage) return FALSE;
        ns_import(host->app, path, false);
        return TRUE;
    }
    case Editing: if (!host->exiting) ns_editing(host->app, host->settings.wanted, host->hovering_caption); return 0;
    case WindowGeometryChanged:
        host->geometry_pending = false;
        if (!host->exiting) ns_window_geometry_changed(host->app);
        return 0;
    case ImportSkin: {
        wchar_t file[32768]{};
        OPENFILENAMEW dialog{};
        dialog.lStructSize = sizeof(dialog);
        dialog.hwndOwner = host->settings.hwnd;
        auto filter = host->text("skinFiles") + L" (*.skin.nowsub)";
        filter.append(1, L'\0').append(L"*.skin.nowsub").append(1, L'\0');
        dialog.lpstrFilter = filter.c_str();
        dialog.lpstrFile = file;
        dialog.nMaxFile = _countof(file);
        dialog.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
        if (GetOpenFileNameW(&dialog)) ns_import(host->app, utf8(file).c_str(), false);
        return 0;
    }
    case Tray:
        if (lparam == WM_RBUTTONUP) host->menu();
        if (lparam == WM_LBUTTONUP) host->open(host->settings, true);
        return 0;
    case WM_CLOSE: host->exit(); return 0;
    }
    return DefWindowProcW(hwnd, message, wparam, lparam);
}

void Host::menu() {
    HMENU items = CreatePopupMenu();
    AppendMenuW(items, MF_STRING, 2, text("settings").c_str());
    AppendMenuW(items, MF_SEPARATOR, 0, nullptr);
    struct MenuItems {
        const Host& host;
        HMENU groups[7];
        std::vector<std::string> commands;
    } rows{*this, {items, items, nullptr, nullptr, nullptr, nullptr, nullptr}, {}};
    ns_menu_items(app, &rows, [](void* context, int group, const char* label, const char* command, bool checked, bool enabled) {
        auto& rows = *static_cast<MenuItems*>(context);
        if (!rows.groups[group]) {
            const char* labels[] = {nullptr, nullptr, "background", "preferredLanguage", "skins", "translation", "smartLaunch"};
            if (group == 3) AppendMenuW(rows.groups[0], MF_SEPARATOR, 0, nullptr);
            rows.groups[group] = CreatePopupMenu();
            AppendMenuW(rows.groups[0], MF_POPUP, reinterpret_cast<UINT_PTR>(rows.groups[group]), rows.host.text(labels[group]).c_str());
        }
        auto text = wide(label);
        for (size_t pos = 0; (pos = text.find(L'&', pos)) != std::wstring::npos; pos += 2)
            text.insert(pos, 1, L'&');
        AppendMenuW(rows.groups[group], MF_STRING | (checked ? MF_CHECKED : 0) | (enabled ? 0 : MF_GRAYED),
            FirstDynamicMenuItem + rows.commands.size(), text.c_str());
        rows.commands.emplace_back(command);
    });
    AppendMenuW(items, MF_SEPARATOR, 0, nullptr);
    AppendMenuW(items, MF_STRING | (owns_service ? 0 : MF_GRAYED), 3, text("restartService").c_str());
    AppendMenuW(items, MF_STRING, 4, text("openProgram").c_str());
    AppendMenuW(items, MF_STRING, 5, text("openConfig").c_str());
    AppendMenuW(items, MF_SEPARATOR, 0, nullptr);
    AppendMenuW(items, MF_STRING, 6, text("quit").c_str());
    POINT p{};
    GetCursorPos(&p);
    HWND owner = settings.wanted ? settings.hwnd : caption.wanted ? caption.hwnd : dispatch;
    SetForegroundWindow(owner);
    UINT command = TrackPopupMenu(items, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, 0, owner, nullptr);
    DestroyMenu(items);
    PostMessageW(owner, WM_NULL, 0, 0);
    if (command >= FirstDynamicMenuItem && command - FirstDynamicMenuItem < rows.commands.size())
        ns_menu_command(app, rows.commands[command - FirstDynamicMenuItem].c_str());
    if (command == 2) open(settings, true);
    if (command == 3 && owns_service) PostMessageW(dispatch, RestartDesktop, 0, 0);
    if (command == 4 || command == 5)
        ShellExecuteW(owner, L"open", (command == 4 ? runtime : state).c_str(), nullptr, nullptr, SW_SHOWNORMAL);
    if (command == 6) exit();
}

void Host::open(View& view, bool active) {
    if (exiting || !view.hwnd) return;
    if (view.mode && !settings_positioned && caption.wanted) {
        RECT anchor{};
        GetWindowRect(caption.hwnd, &anchor);
        const UINT dpi = GetDpiForWindow(caption.hwnd);
        RECT work{};
        if (monitor_work_area(MonitorFromWindow(caption.hwnd, MONITOR_DEFAULTTONEAREST), work)) {
            const LONG width = std::min<LONG>(MulDiv(860, dpi, 96), work.right - work.left);
            const LONG height = std::min<LONG>(MulDiv(720, dpi, 96), work.bottom - work.top);
            const POINT candidates[] = {{anchor.left-width, anchor.top}, {anchor.right, anchor.top},
                                        {anchor.left, anchor.top-height}, {anchor.left, anchor.bottom}};
            RECT closest{};
            long long least_overlap = static_cast<long long>(width) * height + 1;
            for (const auto point : candidates) {
                const auto placed = fit_window_rect({point.x, point.y, point.x+width, point.y+height}, work);
                RECT overlap{};
                const auto area = IntersectRect(&overlap, &placed, &anchor)
                    ? static_cast<long long>(overlap.right-overlap.left) * (overlap.bottom-overlap.top) : 0;
                if (area < least_overlap) {
                    closest = placed;
                    least_overlap = area;
                }
            }
            SetWindowPos(view.hwnd, nullptr, closest.left, closest.top, width, height, SWP_NOACTIVATE | SWP_NOZORDER);
        }
    }
    if (view.mode == SettingsView) keep_window_on_screen(view.hwnd, true);
    if (!view.wanted) {
        view.wanted = true;
        if (view.mode) {
            settings_positioned = true;
            apply_caption_options();
            PostMessageW(dispatch, Editing, 0, 0);
        }
        ShowWindow(view.hwnd, active ? SW_SHOWNORMAL : SW_SHOWNOACTIVATE);
        if (!view.mode) keep_window_on_screen(view.hwnd, true);
        update_settings_z_order();
        if (view.mode && (GetWindowLongPtrW(view.hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST))
            SetWindowPos(view.hwnd, HWND_TOPMOST, 0, 0, 0, 0, ZOrderOnly);
        start(view);
    }
    if (active) SetForegroundWindow(view.hwnd);
}

void Host::start(View& view) {
    if (!environment || !view.wanted || view.controller || view.pending || exiting) return;
    view.pending = true;
    const unsigned serial = ++view.generation;
    HRESULT hr;
    if (view.mode != SettingsView) {
        ComPtr<ICoreWebView2Environment3> version;
        hr = environment.As(&version);
        if (SUCCEEDED(hr)) hr = version->CreateCoreWebView2CompositionController(view.hwnd,
            Callback<ICoreWebView2CreateCoreWebView2CompositionControllerCompletedHandler>(
                [this, &view, serial](HRESULT result, ICoreWebView2CompositionController* comp) {
                    ComPtr<ICoreWebView2Controller> control;
                    if (SUCCEEDED(result) && comp) result = comp->QueryInterface(IID_PPV_ARGS(&control));
                    if (SUCCEEDED(result) && control) result = init(view, serial, control.Get(), comp);
                    if (FAILED(result) && view.generation == serial) fail_view(view, result);
                    return S_OK;
                }).Get());
    } else {
        hr = environment->CreateCoreWebView2Controller(view.hwnd,
            Callback<ICoreWebView2CreateCoreWebView2ControllerCompletedHandler>(
                [this, &view, serial](HRESULT result, ICoreWebView2Controller* control) {
                    if (SUCCEEDED(result) && control) result = init(view, serial, control, nullptr);
                    if (FAILED(result) && view.generation == serial) fail_view(view, result);
                    return S_OK;
                }).Get());
    }
    if (FAILED(hr)) fail_view(view, hr);
}

HRESULT Host::init(View& view, unsigned serial, ICoreWebView2Controller* control, ICoreWebView2CompositionController* comp) {
    if (exiting || serial != view.generation || !view.wanted) { control->Close(); return S_OK; }
    view.pending = false;
    view.controller = control;
    view.composition = comp;
    ComPtr<ICoreWebView2Controller2> color;
    if (SUCCEEDED(view.controller.As(&color))) {
        color->put_DefaultBackgroundColor(view.mode == SettingsView
            ? COREWEBVIEW2_COLOR{255,24,24,24} : COREWEBVIEW2_COLOR{0,0,0,0});
    }
    if (view.mode == SpoutView) {
        ComPtr<ICoreWebView2Controller3> scale;
        HRESULT hr = view.controller.As(&scale);
        if (FAILED(hr) || FAILED(hr = scale->put_ShouldDetectMonitorScaleChanges(FALSE))
            || FAILED(hr = scale->put_BoundsMode(COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS))
            || FAILED(hr = scale->put_RasterizationScale(1.0))
            || FAILED(hr = control->put_Bounds({0, 0, spout_size.cx, spout_size.cy}))) return hr;
    } else if (comp) {
        HRESULT hr = DCompositionCreateDevice(nullptr, IID_PPV_ARGS(&view.device));
        if (FAILED(hr)) return hr;
        if (FAILED(hr = view.device->CreateTargetForHwnd(view.hwnd, TRUE, &view.target))) return hr;
        if (FAILED(hr = view.device->CreateVisual(&view.visual))) return hr;
        if (FAILED(hr = view.target->SetRoot(view.visual.Get()))) return hr;
        if (FAILED(hr = comp->put_RootVisualTarget(view.visual.Get()))) return hr;
        if (FAILED(hr = view.device->Commit())) return hr;
    }
    HRESULT hr = control->get_CoreWebView2(&view.web);
    if (FAILED(hr)) return hr;
    ComPtr<ICoreWebView2Settings> flags;
    if (SUCCEEDED(view.web->get_Settings(&flags))) {
        flags->put_AreHostObjectsAllowed(FALSE);
        flags->put_AreDefaultContextMenusEnabled(FALSE);
        flags->put_AreDevToolsEnabled(FALSE);
        flags->put_IsStatusBarEnabled(FALSE);
        ComPtr<ICoreWebView2Settings3> shortcuts;
        if (SUCCEEDED(flags.As(&shortcuts))) shortcuts->put_AreBrowserAcceleratorKeysEnabled(FALSE);
    }
    EventRegistrationToken token{};
    const auto document = view.document();
    view.web->add_NavigationStarting(Callback<ICoreWebView2NavigationStartingEventHandler>(
        [document, &view](ICoreWebView2*, ICoreWebView2NavigationStartingEventArgs* args) {
            LPWSTR uri{};
            if (SUCCEEDED(args->get_Uri(&uri))) {
                const bool same = uri && document == uri;
                args->put_Cancel(!same);
                if (same) {
                    view.ready = false;
                    if (view.mode == SpoutView) view.host->spout_buffer.Reset();
                }
                CoTaskMemFree(uri);
            }
            return S_OK;
        }).Get(), &token);
    view.web->add_NewWindowRequested(Callback<ICoreWebView2NewWindowRequestedEventHandler>(
        [](ICoreWebView2*, ICoreWebView2NewWindowRequestedEventArgs* args) { return args->put_Handled(TRUE); }).Get(), &token);
    view.web->add_PermissionRequested(Callback<ICoreWebView2PermissionRequestedEventHandler>(
        [mode = view.mode, document](ICoreWebView2*, ICoreWebView2PermissionRequestedEventArgs* args) {
            COREWEBVIEW2_PERMISSION_KIND kind{};
            BOOL initiated = FALSE;
            LPWSTR uri{};
            const bool allow = mode == SettingsView && SUCCEEDED(args->get_PermissionKind(&kind))
                && kind == COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS
                && SUCCEEDED(args->get_IsUserInitiated(&initiated)) && initiated
                && SUCCEEDED(args->get_Uri(&uri)) && uri
                && (document == uri || std::wstring(uri) == Origin || std::wstring(uri) == std::wstring(Origin) + L"/");
            CoTaskMemFree(uri);
            ComPtr<ICoreWebView2PermissionRequestedEventArgs3> request;
            if (SUCCEEDED(args->QueryInterface(IID_PPV_ARGS(&request)))) request->put_SavesInProfile(FALSE);
            return args->put_State(allow ? COREWEBVIEW2_PERMISSION_STATE_ALLOW : COREWEBVIEW2_PERMISSION_STATE_DENY);
        }).Get(), &token);
    ComPtr<ICoreWebView2_4> downloads;
    if (SUCCEEDED(view.web.As(&downloads)))
        downloads->add_DownloadStarting(Callback<ICoreWebView2DownloadStartingEventHandler>(
            [](ICoreWebView2*, ICoreWebView2DownloadStartingEventArgs* args) { return args->put_Cancel(TRUE); }).Get(), &token);
    view.web->AddWebResourceRequestedFilter(L"https://app.nowsub.invalid/*", COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL);
    ComPtr<ICoreWebView2_22> resource_filters;
    if (SUCCEEDED(view.web.As(&resource_filters))) {
        resource_filters->AddWebResourceRequestedFilterWithRequestSourceKinds(
            L"https://skins.nowsub.invalid/*", COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_DOCUMENT);
    } else {
        view.web->AddWebResourceRequestedFilter(L"https://skins.nowsub.invalid/*", COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL);
    }
    view.web->add_FrameNavigationStarting(Callback<ICoreWebView2NavigationStartingEventHandler>(
        [mode = view.mode](ICoreWebView2*, ICoreWebView2NavigationStartingEventArgs* args) {
            LPWSTR uri{};
            if (SUCCEEDED(args->get_Uri(&uri))) {
                const bool skin = mode != SettingsView && mode != SpoutView
                    && uri && wcsncmp(uri, SkinOrigin, _countof(SkinOrigin) - 1) == 0;
                args->put_Cancel(!skin);
                CoTaskMemFree(uri);
            }
            return S_OK;
        }).Get(), &token);
    view.web->add_WebResourceRequested(Callback<ICoreWebView2WebResourceRequestedEventHandler>(
        [this, mode = view.mode](ICoreWebView2*, ICoreWebView2WebResourceRequestedEventArgs* args) {
            ComPtr<ICoreWebView2WebResourceRequest> request;
            LPWSTR raw{};
            if (FAILED(args->get_Request(&request)) || FAILED(request->get_Uri(&raw))) return S_OK;
            std::string uri = utf8(raw);
            CoTaskMemFree(raw);
            const bool skin = uri.rfind(std::string(SkinUrl) + "/", 0) == 0;
            const std::string prefix = skin ? SkinUrl : "https://app.nowsub.invalid";
            if (uri.rfind(prefix + "/", 0) != 0) return S_OK;
            auto path = uri.substr(prefix.size());
            if (auto query = path.find('?'); query != std::string::npos) path.resize(query);
            size_t size{};
            const auto bytes = skin && (mode == SettingsView || mode == SpoutView)
                ? nullptr : ns_asset(app, skin ? ("skin:" + path).c_str() : path.c_str(), &size);
            ComPtr<IStream> stream;
            if (bytes) stream.Attach(SHCreateMemStream(bytes, static_cast<UINT>(size)));
            auto ext = path.substr(path.find_last_of('.') == std::string::npos ? path.size() : path.find_last_of('.'));
            const wchar_t* mime = (ext == ".mjs" || ext == ".js") ? L"text/javascript; charset=utf-8"
                : ext == ".css" ? L"text/css; charset=utf-8" : ext == ".svg" ? L"image/svg+xml"
                : ext == ".png" ? L"image/png" : ext == ".webp" ? L"image/webp"
                : (ext == ".jpg" || ext == ".jpeg") ? L"image/jpeg" : ext == ".gif" ? L"image/gif"
                : ext == ".avif" ? L"image/avif" : ext == ".json" ? L"application/json"
                : ext == ".woff2" ? L"font/woff2" : ext == ".woff" ? L"font/woff"
                : ext == ".ttf" ? L"font/ttf" : ext == ".otf" ? L"font/otf"
                : L"text/html; charset=utf-8";
            std::wstring headers = L"Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n";
            if (skin) {
                headers += L"Access-Control-Allow-Origin: *\r\nReferrer-Policy: no-referrer\r\n"
                    L"Content-Security-Policy: default-src 'none'; sandbox allow-scripts; "
                    L"script-src https://skins.nowsub.invalid 'unsafe-inline'; "
                    L"style-src https://skins.nowsub.invalid 'unsafe-inline'; "
                    L"img-src https://skins.nowsub.invalid data:; font-src https://skins.nowsub.invalid data:; "
                    L"connect-src https://skins.nowsub.invalid; base-uri 'none'; form-action 'none'; "
                    L"frame-ancestors https://app.nowsub.invalid\r\n";
            } else {
                headers += L"Content-Security-Policy: default-src 'none'; script-src 'self'; "
                    L"style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src https:; "
                    L"frame-src https://skins.nowsub.invalid; base-uri 'none'; form-action 'none'\r\n";
            }
            headers += L"Content-Type: ";
            headers += mime;
            ComPtr<ICoreWebView2WebResourceResponse> response;
            if (SUCCEEDED(environment->CreateWebResourceResponse(stream.Get(), bytes ? 200 : 404, bytes ? L"OK" : L"Not Found", headers.c_str(), &response)))
                args->put_Response(response.Get());
            return S_OK;
        }).Get(), &token);
    view.web->add_WebMessageReceived(Callback<ICoreWebView2WebMessageReceivedEventHandler>(
        [this, &view, document](ICoreWebView2*, ICoreWebView2WebMessageReceivedEventArgs* args) {
            LPWSTR source{}, message{};
            if (SUCCEEDED(args->get_Source(&source)) && source && document == source
                && SUCCEEDED(args->get_WebMessageAsJson(&message)) && message && wcslen(message) <= 16384) {
                if (view.mode == SpoutView && wcscmp(message, L"\"NowSub.SpoutReady\"") == 0) {
                    share_spout_buffer();
                } else if (view.mode == SpoutView
                           && wcsncmp(message, SpoutFramePrefix, _countof(SpoutFramePrefix) - 1) == 0) {
                    spout_frame(message);
                } else if (view.mode != SpoutView && wcscmp(message, L"\"NowSub.DropSkin\"") == 0) {
                    ComPtr<ICoreWebView2WebMessageReceivedEventArgs2> event;
                    ComPtr<ICoreWebView2ObjectCollectionView> files;
                    UINT32 count{};
                    if (SUCCEEDED(args->QueryInterface(IID_PPV_ARGS(&event))) &&
                        SUCCEEDED(event->get_AdditionalObjects(&files)) && files &&
                        SUCCEEDED(files->get_Count(&count))) {
                        for (UINT32 i = 0; i < std::min<UINT32>(count, 32); ++i) {
                            ComPtr<IUnknown> item;
                            ComPtr<ICoreWebView2File> file;
                            LPWSTR path{};
                            if (SUCCEEDED(files->GetValueAtIndex(i, &item)) && item &&
                                SUCCEEDED(item.As(&file)) && SUCCEEDED(file->get_Path(&path)) && path) {
                                ns_import(app, utf8(path).c_str(), true);
                                CoTaskMemFree(path);
                            }
                        }
                    }
                } else {
                    ns_message(app, view.mode, utf8(message).c_str());
                }
            }
            CoTaskMemFree(source);
            CoTaskMemFree(message);
            return S_OK;
        }).Get(), &token);
    size_t bridge_size{};
    auto bridge = ns_asset(app, "/desktop-bridge", &bridge_size);
    auto script = wide(std::string(reinterpret_cast<const char*>(bridge), bridge_size).c_str());
    if (view.mode != SpoutView) view.resize();
    control->put_IsVisible(TRUE);
    return view.web->AddScriptToExecuteOnDocumentCreated(script.c_str(),
        Callback<ICoreWebView2AddScriptToExecuteOnDocumentCreatedCompletedHandler>(
            [this, &view, serial, document](HRESULT result, LPCWSTR) {
                if (view.generation != serial || !view.web) return S_OK;
                if (SUCCEEDED(result)) result = view.web->Navigate(document.c_str());
                if (FAILED(result)) fail_view(view, result);
                return S_OK;
            }).Get());
}

void Host::set_spout(bool enabled) {
    KillTimer(dispatch, SpoutStartup);
    spout_buffer.Reset();
    spout_sender.reset();
    spout.release();
    spout.wanted = enabled;
    spout_failed = false;
    if (!enabled) return;
    spout.hwnd = dispatch;
    if (environment) {
        SetTimer(dispatch, SpoutStartup, 12000, nullptr);
        start(spout);
    }
}

void Host::fail_view(View& view, HRESULT result) {
    if (view.mode != SpoutView) {
        view.hide();
        error(result, view.mode);
        return;
    }
    ns_log_webview_failure(view.mode, static_cast<unsigned>(result));
    KillTimer(dispatch, SpoutStartup);
    spout_buffer.Reset();
    spout_sender.reset();
    spout.release();
    spout_failed = true;
    PostMessageW(dispatch, SpoutStatus, 0, 0);
}

void Host::set_spout_size(SIZE size) {
    if (spout_size.cx == size.cx && spout_size.cy == size.cy) return;
    spout_size = size;
    if (!spout.controller) return;
    const HRESULT hr = spout.controller->put_Bounds({0, 0, size.cx, size.cy});
    if (FAILED(hr)) { fail_view(spout, hr); return; }
    if (spout_buffer) {
        spout_buffer.Reset();
        share_spout_buffer();
    }
}

void Host::share_spout_buffer() {
    if (spout_buffer) return;
    ComPtr<ICoreWebView2Environment12> buffers;
    ComPtr<ICoreWebView2_17> target;
    HRESULT hr = environment.As(&buffers);
    if (SUCCEEDED(hr)) hr = spout.web.As(&target);
    const auto bytes = static_cast<UINT64>(spout_size.cx) * spout_size.cy * 4;
    if (SUCCEEDED(hr)) hr = buffers->CreateSharedBuffer(bytes, &spout_buffer);
    if (SUCCEEDED(hr)) {
        const auto metadata = L"{\"id\":" + std::to_wstring(++spout_buffer_id) +
            L",\"width\":" + std::to_wstring(spout_size.cx) + L",\"height\":" + std::to_wstring(spout_size.cy) + L"}";
        hr = target->PostSharedBufferToScript(spout_buffer.Get(), COREWEBVIEW2_SHARED_BUFFER_ACCESS_READ_WRITE,
                                             metadata.c_str());
    }
    if (FAILED(hr)) fail_view(spout, hr);
}

void Host::spout_frame(LPCWSTR message) {
    const auto expected = SpoutFramePrefix + std::to_wstring(spout_buffer_id) + L"\"";
    if (!spout_buffer || expected != message) return;
    BYTE* data{};
    const HRESULT hr = spout_buffer->get_Buffer(&data);
    if (FAILED(hr) || !data) { fail_view(spout, FAILED(hr) ? hr : E_FAIL); return; }
    try {
        if (!spout_sender)
            spout_sender = std::make_unique<SpoutOutput>(dispatch, SpoutStatus);
        spout_sender->submit(data, spout_size.cx, spout_size.cy);
    } catch (const std::exception&) {
        fail_view(spout, E_FAIL);
        return;
    }
    KillTimer(dispatch, SpoutStartup);
    const auto ack = L"{\"kind\":\"spoutFrameAccepted\",\"id\":" + std::to_wstring(spout_buffer_id) + L"}";
    spout.web->PostWebMessageAsJson(ack.c_str());
}

void center(HWND hwnd, int logical_width, int logical_height) {
    RECT area{};
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &area, 0);
    const UINT dpi = GetDpiForWindow(hwnd);
    const int width = MulDiv(logical_width, dpi, 96), height = MulDiv(logical_height, dpi, 96);
    SetWindowPos(hwnd, nullptr, (area.left+area.right-width)/2, (area.top+area.bottom-height)/2,
        width, height, SWP_NOACTIVATE | SWP_NOZORDER);
}
}

static Host* running{};
extern "C" void ns_wake() { if (auto hwnd = wake_window.load()) PostMessageW(hwnd, Wake, 0, 0); }
extern "C" void ns_quit() { if (running) running->exit(); }

extern "C" int ns_import_running(const char* path) {
    wchar_t own_path[32768]{};
    const auto length = GetModuleFileNameW(nullptr, own_path, _countof(own_path));
    if (!length || length >= _countof(own_path)) return -1;
    struct Request { const wchar_t* executable; const char* file; int result; } request{own_path, path, 0};
    EnumWindows([](HWND hwnd, LPARAM context) -> BOOL {
        auto& request = *reinterpret_cast<Request*>(context);
        wchar_t name[32]{};
        if (!GetClassNameW(hwnd, name, _countof(name)) || wcscmp(name, L"NowSub.Tray") != 0) return TRUE;
        DWORD pid{};
        GetWindowThreadProcessId(hwnd, &pid);
        const auto process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
        if (!process) return TRUE;
        wchar_t executable[32768]{};
        DWORD size = _countof(executable);
        const bool same = QueryFullProcessImageNameW(process, 0, executable, &size) &&
            _wcsicmp(executable, request.executable) == 0;
        CloseHandle(process);
        if (!same) return TRUE;
        COPYDATASTRUCT data{SkinImportMessage, static_cast<DWORD>(strlen(request.file) + 1), const_cast<char*>(request.file)};
        DWORD_PTR accepted{};
        request.result = SendMessageTimeoutW(hwnd, WM_COPYDATA, 0, reinterpret_cast<LPARAM>(&data),
            SMTO_ABORTIFHUNG, 8000, &accepted) && accepted ? 1 : -1;
        return FALSE;
    }, reinterpret_cast<LPARAM>(&request));
    return request.result;
}

extern "C" int ns_run(void* app, const char* runtime, const char* state, bool standalone, bool owns, bool show_settings,
                      bool spout_enabled, int spout_width, int spout_height) {
    if (FAILED(OleInitialize(nullptr))) return 1;
    {
        Host host;
        host.spout_size = {spout_width, spout_height};
        host.app = app;
        host.runtime = wide(runtime);
        host.state = wide(state);
        host.profile = host.state + L"\\webview2";
        host.standalone = standalone;
        host.owns_service = owns;
        HINSTANCE module = GetModuleHandleW(nullptr);
        HICON icon = LoadIconW(module, MAKEINTRESOURCEW(1));
        WNDCLASSW window{};
        window.style = CS_DBLCLKS;
        window.hInstance = module;
        window.lpfnWndProc = window_proc;
        window.hIcon = icon;
        window.hCursor = LoadCursorW(nullptr, IDC_ARROW);
        window.lpszClassName = ClassName;
        RegisterClassW(&window);
        window.lpfnWndProc = dispatch_proc;
        window.lpszClassName = L"NowSub.Tray";
        RegisterClassW(&window);
        host.dispatch = CreateWindowW(L"NowSub.Tray", L"NowSub", WS_POPUP, 0, 0, 0, 0, nullptr, nullptr, module, &host);
        host.caption.hwnd = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW, ClassName,
            host.text("captionTitle").c_str(), WS_POPUP, 0, 0, 900, 300, nullptr, nullptr, module, &host.caption);
        host.settings.hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, ClassName,
            host.text("settingsTitle").c_str(), WS_POPUP, 0, 0, 900, 300, nullptr, nullptr, module, &host.settings);
        if (!host.dispatch || !host.caption.hwnd || !host.settings.hwnd) {
            OleUninitialize();
            return 1;
        }
        const DWM_WINDOW_CORNER_PREFERENCE corners = DWMWCP_ROUNDSMALL;
        host.settings.settings_clip = FAILED(DwmSetWindowAttribute(
            host.settings.hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corners, sizeof(corners)));
        const COLORREF no_system_border = DWMWA_COLOR_NONE;
        DwmSetWindowAttribute(host.settings.hwnd, DWMWA_BORDER_COLOR, &no_system_border, sizeof(no_system_border));
        // A composition WebView has no child window to receive Explorer's drop.
        const auto caption_drop = Microsoft::WRL::Make<FileDropTarget>(host.caption);
        const auto settings_drop = Microsoft::WRL::Make<FileDropTarget>(host.settings);
        const bool caption_registered = caption_drop && SUCCEEDED(RegisterDragDrop(host.caption.hwnd, caption_drop.Get()));
        const bool settings_registered = settings_drop && SUCCEEDED(RegisterDragDrop(host.settings.hwnd, settings_drop.Get()));
        DragAcceptFiles(host.caption.hwnd, TRUE);
        DragAcceptFiles(host.settings.hwnd, TRUE);
        center(host.caption.hwnd, 900, 300);
        center(host.settings.hwnd, 860, 720);
        running = &host;
        host.spout.wanted = spout_enabled;
        wake_window.store(host.dispatch);
        host.tray.cbSize = sizeof(host.tray);
        host.tray.hWnd = host.dispatch;
        host.tray.uID = 1;
        host.tray.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
        host.tray.uCallbackMessage = Tray;
        host.tray.hIcon = icon;
        wcscpy_s(host.tray.szTip, host.text("captionTitle").c_str());
        ns_drain(app);
        host.update_tray();
        if (host.caption_options.visible) host.open(host.caption, !standalone && !show_settings);
        ns_restore_window_geometry(app);
        if (show_settings) host.open(host.settings, true);
        HRESULT hr = CreateCoreWebView2EnvironmentWithOptions(nullptr, host.profile.c_str(), nullptr,
            Callback<ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler>(
                [&host](HRESULT result, ICoreWebView2Environment* env) {
                    if (SUCCEEDED(result) && env) {
                        host.environment = env;
                        host.start(host.caption);
                        host.start(host.settings);
                        if (host.spout.wanted) host.set_spout(true);
                    } else { host.error(result); host.exit(); }
                    return S_OK;
                }).Get());
        if (FAILED(hr)) { host.error(hr); host.exit(); }
        ns_drain(app);
        MSG msg{};
        while (GetMessageW(&msg, nullptr, 0, 0) > 0) {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        running = nullptr;
        wake_window.store(nullptr);
        if (settings_registered) RevokeDragDrop(host.settings.hwnd);
        if (caption_registered) RevokeDragDrop(host.caption.hwnd);
        DestroyWindow(host.settings.hwnd);
        DestroyWindow(host.caption.hwnd);
        DestroyWindow(host.dispatch);
    }
    OleUninitialize();
    return 0;
}

extern "C" void ns_post(int mode, const char* json, bool event) {
    if (!running) return;
    for (auto view : {&running->caption, &running->settings, &running->spout}) {
        if (view->web && (mode == -1 || mode == view->mode) && (!event || view->ready))
            view->web->PostWebMessageAsJson(wide(json).c_str());
    }
}

extern "C" void ns_refresh_locale(const char* caption_title, const char* settings_title) {
    if (!running) return;
    const auto caption = wide(caption_title);
    SetWindowTextW(running->caption.hwnd, caption.c_str());
    SetWindowTextW(running->settings.hwnd, wide(settings_title).c_str());
    wcscpy_s(running->tray.szTip, caption.c_str());
    if (running->tray_visible) Shell_NotifyIconW(NIM_MODIFY, &running->tray);
}

extern "C" void ns_ready(int mode) {
    if (running)
        (mode == SpoutView ? running->spout : mode == SettingsView ? running->settings : running->caption).ready = true;
}

extern "C" void ns_set_spout(bool enabled) {
    if (running) running->set_spout(enabled);
}

extern "C" void ns_set_spout_size(int width, int height) {
    if (running) running->set_spout_size({width, height});
}

void Host::apply_caption_options() {
    auto& view = caption;
    const auto [visible, frame, taskbar, lock_saved, through_saved, topmost, opacity_saved] = caption_options;
    const bool locked = lock_saved;
    const bool through = through_saved;
    const auto opacity = std::clamp(opacity_saved, 1u, 100u);
    view.locked = locked;
    view.through = through;
    if ((locked || through) && GetCapture() == view.hwnd) ReleaseCapture();
    if (through) hover(false);
    const auto oldStyle = GetWindowLongPtrW(view.hwnd, GWL_STYLE);
    const auto oldEx = GetWindowLongPtrW(view.hwnd, GWL_EXSTYLE);
    auto style = oldStyle & ~(WS_OVERLAPPEDWINDOW | WS_POPUP);
    style |= frame ? (WS_OVERLAPPEDWINDOW & ~(locked ? WS_THICKFRAME | WS_MAXIMIZEBOX : 0)) : WS_POPUP;
    const bool layered = through || opacity < 100;
    auto extended = oldEx & ~(WS_EX_APPWINDOW | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_LAYERED);
    extended |= taskbar ? WS_EX_APPWINDOW : WS_EX_TOOLWINDOW;
    if (layered) extended |= WS_EX_LAYERED;
    if (through) extended |= WS_EX_TRANSPARENT;
    const bool style_changed = oldStyle != style || oldEx != extended;
    const bool frame_changed = oldStyle != style || (frame && ((oldEx ^ extended) & WS_EX_TOOLWINDOW));
    RECT client{};
    POINT origin{};
    const bool keep_client = frame_changed && !IsIconic(view.hwnd) && !IsZoomed(view.hwnd)
        && GetClientRect(view.hwnd, &client) && ClientToScreen(view.hwnd, &origin);
    const bool refresh_taskbar = ((oldEx ^ extended) & WS_EX_APPWINDOW) && IsWindowVisible(view.hwnd);
    if (refresh_taskbar) ShowWindow(view.hwnd, SW_HIDE);
    if (style_changed) {
        SetWindowLongPtrW(view.hwnd, GWL_STYLE, style);
        SetWindowLongPtrW(view.hwnd, GWL_EXSTYLE, extended);
    }
    // Win32 skips layered, transparent windows even when the target is in another process.
    if (layered) {
        const auto alpha = static_cast<BYTE>(MulDiv(opacity, 255, 100));
        SetLayeredWindowAttributes(view.hwnd, 0, alpha, LWA_ALPHA);
    }
    if (keep_client && AdjustWindowRectExForDpi(
        &client, static_cast<DWORD>(style), FALSE, static_cast<DWORD>(extended), GetDpiForWindow(view.hwnd))) {
        SetWindowPos(view.hwnd, nullptr, origin.x + client.left, origin.y + client.top,
            client.right - client.left, client.bottom - client.top, SWP_FRAMECHANGED | SWP_NOZORDER | SWP_NOACTIVATE);
    } else if (style_changed) {
        SetWindowPos(view.hwnd, nullptr, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOZORDER | ZOrderOnly);
    }
    set_topmost(view.hwnd, topmost);
    update_settings_z_order();
    if (refresh_taskbar) ShowWindow(view.hwnd, SW_SHOWNOACTIVATE);
}

void Host::update_tray() {
    const bool needed = standalone || !caption_options.visible;
    if (needed == tray_visible) return;
    if (needed) tray_visible = Shell_NotifyIconW(NIM_ADD, &tray) != FALSE;
    else {
        Shell_NotifyIconW(NIM_DELETE, &tray);
        tray_visible = false;
    }
}

extern "C" void ns_caption_geometry(double top, double bottom, double x, double y) {
    if (!running) return;
    auto& view = running->caption;
    view.content_top = top;
    view.content_bottom = bottom;
    view.handle_x = x;
    view.handle_y = y;
}

extern "C" const char* ns_get_window_geometry() {
    static std::string result;
    if (!running) return nullptr;
    result = caption_window_geometry(running->caption.hwnd);
    return result.empty() ? nullptr : result.c_str();
}

extern "C" bool ns_smart_settings_focused() {
    return running && GetForegroundWindow() == running->settings.hwnd;
}

extern "C" bool ns_set_window_geometry(int monitor, int x, int y, int width, int height, const char* device) {
    return running && set_caption_window_geometry(running->caption.hwnd, monitor, x, y, width, height, device);
}

extern "C" void ns_caption_options(bool visible, bool frame, bool taskbar, bool locked, bool through, bool topmost, UINT opacity) {
    if (!running) return;
    const bool changed = running->caption_options.visible != visible;
    running->caption_options = {visible, frame, taskbar, locked, through, topmost, opacity};
    running->apply_caption_options();
    if (changed) {
        running->update_tray();
        if (visible) running->open(running->caption, false);
        else if (running->caption.wanted) {
            running->hover(false);
            running->caption.hide();
        }
    }
}

extern "C" bool ns_toast(const char* text) {
    if (!running) return false;
    running->show_toast(wide(text));
    return true;
}

extern "C" bool ns_open_link(int mode, const char* text) {
    if (!running) return false;
    auto address = wide(text);
    if (address.rfind(L"edo://add-source?", 0) == 0 && address.size() <= 32767) {
        // Send the same source request as the Edo launcher. The running instance asks for confirmation.
        if (const HWND edo = FindWindowW(L"UtaeMainWindow", nullptr)) {
            COPYDATASTRUCT request{0x45445352, static_cast<DWORD>((address.size() + 1) * sizeof(wchar_t)),
                address.data()};
            DWORD_PTR accepted = FALSE;
            if (SendMessageTimeoutW(edo, WM_COPYDATA, 0, reinterpret_cast<LPARAM>(&request),
                SMTO_ABORTIFHUNG | SMTO_BLOCK, 1500, &accepted) && accepted != FALSE) return true;
        }
    }
    const auto hwnd = (mode ? running->settings : running->caption).hwnd;
    return reinterpret_cast<INT_PTR>(
        ShellExecuteW(hwnd, L"open", address.c_str(), nullptr, nullptr, SW_SHOWNORMAL)) > 32;
}

extern "C" void ns_window(int mode, int command, const char* text) {
    if (!running) return;
    auto& view = mode ? running->settings : running->caption;
    if (command == 0) PostMessageW(view.hwnd, WM_CLOSE, 0, 0);
    if (command == 1) running->open(running->settings, true);
    if (command == 2 && (GetKeyState(VK_LBUTTON) & 0x8000)) {
        UINT hit = HTCAPTION;
        if (mode == SettingsView && text && *text) {
            const struct { const char* name; UINT hit; } edges[] = {
                {"n", HTTOP}, {"s", HTBOTTOM}, {"w", HTLEFT}, {"e", HTRIGHT},
                {"nw", HTTOPLEFT}, {"sw", HTBOTTOMLEFT}, {"se", HTBOTTOMRIGHT},
            };
            const auto edge = std::find_if(std::begin(edges), std::end(edges),
                [text](const auto& item) { return std::strcmp(item.name, text) == 0; });
            if (edge == std::end(edges)) return;
            hit = edge->hit;
        }
        POINT point{}; GetCursorPos(&point);
        PostMessageW(view.hwnd, WM_NCLBUTTONDOWN, hit, MAKELPARAM(point.x, point.y));
    }
    if (command == 3) ns_open_link(mode, text);
    if (command == 5) PostMessageW(running->dispatch, ImportSkin, 0, 0);
    if (command == 6 && running->caption.wanted)
        SetWindowPos(running->caption.hwnd, HWND_TOP, 0, 0, 0, 0, ZOrderOnly);
    if (command == 7 && text && *text && running->effect_to_drag.empty()) {
        running->effect_to_drag = wide(text);
        PostMessageW(running->dispatch, DragEffect, 0, 0);
    }
}

extern "C" bool ns_copy_source(int mode, const char* text) {
    if (!running) return false;
    const auto hwnd = (mode ? running->settings : running->caption).hwnd;
    if (!OpenClipboard(hwnd)) return false;
    bool copied = false;
    const auto address = wide(text);
    const auto size = (address.size() + 1) * sizeof(wchar_t);
    if (const auto block = GlobalAlloc(GMEM_MOVEABLE, size)) {
        if (const auto data = GlobalLock(block)) {
            memcpy(data, address.c_str(), size);
            GlobalUnlock(block);
            copied = EmptyClipboard() && SetClipboardData(CF_UNICODETEXT, block);
        }
        if (!copied) GlobalFree(block);
    }
    CloseClipboard();
    return copied;
}

extern "C" const char* ns_fonts() {
    static std::string list;
    std::set<std::wstring> fonts;
    LOGFONTW filter{};
    filter.lfCharSet = DEFAULT_CHARSET;
    HDC dc = GetDC(nullptr);
    EnumFontFamiliesExW(dc, &filter, [](const LOGFONTW* font, const TEXTMETRICW*, DWORD, LPARAM storage) -> int {
        if (font->lfFaceName[0] != L'@') reinterpret_cast<std::set<std::wstring>*>(storage)->insert(font->lfFaceName);
        return 1;
    }, reinterpret_cast<LPARAM>(&fonts), 0);
    ReleaseDC(nullptr, dc);
    list.clear();
    for (auto& font : fonts) { list += utf8(font.c_str()); list += '\n'; }
    return list.c_str();
}

extern "C" void ns_error(const char* title, const char* message) {
    MessageBoxW(nullptr, wide(message).c_str(), wide(title).c_str(), MB_OK | MB_ICONERROR);
}
