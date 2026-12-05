#include "../src/smart_launch.cpp"
#include <cassert>
#include <iostream>

int main(int argc, char**) {
    if (argc > 1) { std::cout << ns_smart_focus(); return 0; }
    assert(smart_json_string(L"msedge.exe") == "\"msedge.exe\"");
    assert(smart_json_string(L"直播") == "\"直播\"");
    assert(smart_json_string(L"a\"b\\c\n") == "\"a\\\"b\\\\c\\u000a\"");
    std::cout << "PASS: foreground snapshot JSON escapes Unicode, quotes, slashes and controls";
}
