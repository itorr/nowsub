#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <ole2.h>
#include <uiautomation.h>
#include <wrl/client.h>
#include <string>
#include <algorithm>
#include <cwctype>
using Microsoft::WRL::ComPtr;

std::string smart_json_string(const std::wstring& value) {
    const int length=WideCharToMultiByte(CP_UTF8,0,value.data(),static_cast<int>(value.size()),nullptr,0,nullptr,nullptr);
    std::string utf8(length,'\0');
    WideCharToMultiByte(CP_UTF8,0,value.data(),static_cast<int>(value.size()),utf8.data(),length,nullptr,nullptr);
    std::string out="\"";
    for (unsigned char c:utf8) {
        if(c=='"'||c=='\\') {out+='\\';out+=c;}
        else if(c<32) {const char* hex="0123456789abcdef";out+="\\u00";out+=hex[c>>4];out+=hex[c&15];}
        else out+=c;
    }
    return out+'"';
}
extern "C" const char* ns_smart_focus() {
    // 只在专用线程读取焦点和地址栏，不切换焦点，不发送快捷键。
    thread_local std::string snapshot;
    snapshot="null";
    HWND window=GetForegroundWindow();
    DWORD pid=0;GetWindowThreadProcessId(window,&pid);
    HANDLE process=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,FALSE,pid);
    if(!process)return snapshot.c_str();
    wchar_t path[32768]{};DWORD length=32768;
    const bool found=QueryFullProcessImageNameW(process,0,path,&length)!=FALSE;
    CloseHandle(process);if(!found)return snapshot.c_str();
    const wchar_t* filename=wcsrchr(path,L'\\');filename=filename?filename+1:path;
    wchar_t title[8192]{};GetWindowTextW(window,title,8192);
    std::wstring url;
    if(_wcsicmp(filename,L"msedge.exe")==0) {
        thread_local const HRESULT apartment=CoInitializeEx(nullptr,COINIT_MULTITHREADED);
        ComPtr<IUIAutomation> automation;
        if(SUCCEEDED(apartment)&&SUCCEEDED(CoCreateInstance(CLSID_CUIAutomation,nullptr,CLSCTX_INPROC_SERVER,IID_PPV_ARGS(&automation)))) {
            ComPtr<IUIAutomationElement> root,address;
            ComPtr<IUIAutomationCondition> condition;
            VARIANT value{};value.vt=VT_BSTR;value.bstrVal=SysAllocString(L"addressEditBox");
            HRESULT result=automation->CreatePropertyCondition(UIA_AutomationIdPropertyId,value,&condition);
            VariantClear(&value);
            if(SUCCEEDED(result)&&SUCCEEDED(automation->ElementFromHandle(window,&root))
                &&SUCCEEDED(root->FindFirst(TreeScope_Subtree,condition.Get(),&address))&&address) {
                ComPtr<IUIAutomationValuePattern> pattern;
                if(SUCCEEDED(address->GetCurrentPatternAs(UIA_ValuePatternId,IID_PPV_ARGS(&pattern)))) {
                    BSTR text=nullptr;if(SUCCEEDED(pattern->get_CurrentValue(&text))&&text)url=text;SysFreeString(text);
                }
            }
        }
    }
    // 丢弃读取过程中切换了前台窗口的样本。
    if(GetForegroundWindow()!=window)return snapshot.c_str();
    snapshot="{\"program\":"+smart_json_string(filename)+",\"title\":"+smart_json_string(title)+",\"url\":"+smart_json_string(url)+"}";
    return snapshot.c_str();
}
