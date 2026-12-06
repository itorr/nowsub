#pragma once
#include <windows.h>
#include <string>

std::string caption_window_geometry(HWND window);
bool set_caption_window_geometry(HWND window, int monitor, int x, int y, int width, int height, const char* device);
