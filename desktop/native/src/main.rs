#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(not(target_os = "windows"))]
fn main() {}

#[cfg(target_os = "windows")]
mod connection;
#[cfg(target_os = "windows")]
mod desktop;
#[cfg(target_os = "windows")]
mod download;
#[cfg(target_os = "windows")]
mod locale;
#[cfg(target_os = "windows")]
mod models;
#[cfg(target_os = "windows")]
mod services;
#[cfg(target_os = "windows")]
mod skin;
#[cfg(target_os = "windows")]
mod smart_launch;
#[cfg(target_os = "windows")]
mod updates;
#[cfg(target_os = "windows")]
mod window_geometry;

#[cfg(target_os = "windows")]
fn main() {
    let mut args = std::env::args_os();
    let program = args.next();
    if args.next().is_some_and(|arg| arg == "--service") {
        if let Some(state) = std::env::var_os("NOWSUB_STATE_DIR")
            .map(std::path::PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| desktop::paths().ok().map(|paths| paths.state))
        {
            nowsub_state::log::init(&state, "service");
        }
        nowsub_state::log::info(
            "lifecycle",
            format_args!("startup version={}", env!("CARGO_PKG_VERSION")),
        );
        if let Err(error) = nowsub_core::run(program.into_iter().chain(args)) {
            nowsub_state::log::error("lifecycle", "service_failed");
            eprintln!("{error:#}");
            std::process::exit(1);
        }
        nowsub_state::log::info("lifecycle", "exit code=0");
        return;
    }
    std::process::exit(desktop::run());
}
