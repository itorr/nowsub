use std::{env, path::PathBuf};

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let sdk = env::var_os("NOWSUB_WEBVIEW2_SDK")
        .map(PathBuf::from)
        .or_else(|| {
            let root = env::var_os("NUGET_PACKAGES")
                .map(PathBuf::from)
                .or_else(|| {
                    env::var_os("USERPROFILE")
                        .map(|home| PathBuf::from(home).join(".nuget/packages"))
                })?;
            Some(root.join("microsoft.web.webview2/1.0.3719.77"))
        })
        .expect("Set NOWSUB_WEBVIEW2_SDK to the unpacked Microsoft.Web.WebView2 SDK");
    let sdk = sdk.join("build/native");
    assert!(
        sdk.join("include/WebView2.h").is_file(),
        "Cannot locate the WebView2 SDK: {}",
        sdk.display()
    );
    println!("cargo:rerun-if-env-changed=NOWSUB_WEBVIEW2_SDK");
    println!("cargo:rerun-if-changed=src/window.cpp");
    println!("cargo:rerun-if-changed=src/window_geometry.cpp");
    println!("cargo:rerun-if-changed=src/window_geometry.h");
    println!("cargo:rerun-if-changed=src/smart_launch.cpp");
    println!("cargo:rerun-if-changed=src/screen_toast.cpp");
    println!("cargo:rerun-if-changed=src/screen_toast.h");
    println!("cargo:rerun-if-changed=../Preview.manifest");
    println!("cargo:rerun-if-changed=../assets/nowsub.ico");
    cc::Build::new()
        .cpp(true)
        .static_crt(true)
        .file("src/window.cpp")
        .file("src/window_geometry.cpp")
        .file("src/smart_launch.cpp")
        .file("src/screen_toast.cpp")
        .include(sdk.join("include"))
        .flag("/std:c++17")
        .flag("/utf-8")
        .compile("nowsub_window");
    let spout = PathBuf::from("vendor/spout2/SPOUTSDK");
    let spout_dx = spout.join("SpoutDirectX/SpoutDX");
    let spout_gl = spout.join("SpoutGL");
    let mut sdk_build = cc::Build::new();
    sdk_build
        .cpp(true)
        .static_crt(true)
        .include(&spout_dx)
        .include(&spout_gl)
        .file(spout_dx.join("SpoutDX.cpp"))
        .flag("/std:c++17")
        .flag("/utf-8")
        .warnings(false);
    for source in [
        "Copy",
        "DirectX",
        "FrameCount",
        "SenderNames",
        "SharedMemory",
        "Utils",
    ] {
        sdk_build.file(spout_gl.join(format!("Spout{source}.cpp")));
    }
    println!("cargo:rerun-if-changed=vendor/spout2");
    println!("cargo:rerun-if-changed=src/spout_output.cpp");
    println!("cargo:rerun-if-changed=src/spout_output.h");
    cc::Build::new()
        .cpp(true)
        .static_crt(true)
        .file("src/spout_output.cpp")
        .include(&spout_dx)
        .include(&spout_gl)
        .flag("/std:c++17")
        .flag("/utf-8")
        .compile("nowsub_spout_output");
    sdk_build.compile("nowsub_spout_sdk");
    println!(
        "cargo:rustc-link-search=native={}",
        sdk.join("x64").display()
    );
    println!("cargo:rustc-link-lib=static=WebView2LoaderStatic");
    println!("cargo:rustc-link-lib=oleaut32");
    println!("cargo:rustc-link-lib=uiautomationcore");
    for library in [
        "advapi32", "comctl32", "comdlg32", "d3d11", "dcomp", "dwmapi", "dxgi", "gdi32", "ole32",
        "shell32", "shlwapi", "user32", "uuid", "version", "winmm",
    ] {
        println!("cargo:rustc-link-lib={library}");
    }
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    winresource::WindowsResource::new()
        .set_icon("../assets/nowsub.ico")
        .set_manifest_file("../Preview.manifest")
        .set("ProductName", "NowSub！")
        .set("FileDescription", "NowSub！ Windows live captions")
        .set("ProductVersion", &version)
        .compile()
        .expect("compile NowSub！ version, icon and DPI resources");
}
