#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include "window_geometry.h"
#include <algorithm>
#include <vector>

namespace {
struct Monitor { HMONITOR handle; MONITORINFOEXW info; };
struct PhysicalPixels {
    DPI_AWARENESS_CONTEXT previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    ~PhysicalPixels() { if (previous) SetThreadDpiAwarenessContext(previous); }
};

std::vector<Monitor> monitors() {
    std::vector<Monitor> result;
    EnumDisplayMonitors(nullptr, nullptr, [](HMONITOR handle, HDC, LPRECT, LPARAM context) -> BOOL {
        Monitor monitor{handle, {}};
        monitor.info.cbSize = sizeof(monitor.info);
        if (GetMonitorInfoW(handle, reinterpret_cast<MONITORINFO*>(&monitor.info)))
            reinterpret_cast<std::vector<Monitor>*>(context)->push_back(monitor);
        return TRUE;
    }, reinterpret_cast<LPARAM>(&result));
    return result;
}

std::string device_name(const Monitor& monitor) {
    char text[128]{};
    WideCharToMultiByte(CP_UTF8, 0, monitor.info.szDevice, -1, text, sizeof(text), nullptr, nullptr);
    return text;
}

std::string quoted(const std::string& text) {
    std::string out = "\"";
    for (const char c : text) {
        if (c == '\\' || c == '"') out += '\\';
        out += c;
    }
    return out + '"';
}
}

std::string caption_window_geometry(HWND window) {
    PhysicalPixels pixels;
    RECT bounds{};
    const auto displays = monitors();
    if (!GetWindowRect(window, &bounds) || displays.empty()) return {};
    const auto nearest = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
    auto selected = std::find_if(displays.begin(), displays.end(),
        [nearest](const Monitor& monitor) { return monitor.handle == nearest; });
    if (selected == displays.end()) selected = displays.begin();
    std::string out = "{\"monitor\":" + std::to_string(selected - displays.begin())
        + ",\"device\":" + quoted(device_name(*selected))
        + ",\"x\":" + std::to_string(bounds.left - selected->info.rcMonitor.left)
        + ",\"y\":" + std::to_string(bounds.top - selected->info.rcMonitor.top)
        + ",\"width\":" + std::to_string(bounds.right - bounds.left)
        + ",\"height\":" + std::to_string(bounds.bottom - bounds.top) + ",\"monitors\":[";
    for (size_t i = 0; i < displays.size(); ++i) {
        if (i) out += ',';
        const auto& monitor = displays[i];
        out += "{\"id\":" + std::to_string(i) + ",\"device\":" + quoted(device_name(monitor))
            + ",\"width\":" + std::to_string(monitor.info.rcMonitor.right - monitor.info.rcMonitor.left)
            + ",\"height\":" + std::to_string(monitor.info.rcMonitor.bottom - monitor.info.rcMonitor.top)
            + ",\"primary\":" + ((monitor.info.dwFlags & MONITORINFOF_PRIMARY) ? "true" : "false") + '}';
    }
    return out + "]}";
}

bool set_caption_window_geometry(HWND window, int index, int x, int y, int width, int height, const char* device) {
    if (!IsWindow(window) || width < 1 || width > 32768 || height < 1 || height > 32768
        || x < -32768 || x > 32768 || y < -32768 || y > 32768) return false;
    PhysicalPixels pixels;
    const auto displays = monitors();
    if (displays.empty()) return false;
    auto selected = displays.end();
    if (device && *device) selected = std::find_if(displays.begin(), displays.end(),
        [device](const Monitor& monitor) { return device_name(monitor) == device; });
    if (selected == displays.end() && index >= 0 && static_cast<size_t>(index) < displays.size())
        selected = displays.begin() + index;
    if (selected == displays.end()) selected = displays.begin();
    // 显式输入允许覆盖任务栏区域，不套用鼠标拖动时的工作区约束。
    return SetWindowPos(window, nullptr, selected->info.rcMonitor.left + x, selected->info.rcMonitor.top + y,
        width, height, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSENDCHANGING) != FALSE;
}
