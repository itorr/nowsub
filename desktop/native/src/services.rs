use anyhow::{ensure, Context, Result};
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

use crate::{download, models};
use nowsub_state::log;

const CREATE_NO_WINDOW: u32 = 0x08000000;
pub type Reporter = Arc<dyn Fn(&'static str) + Send + Sync>;

pub const RECOGNIZER_KEY: &str = "recognizer";
pub const TENCENT_SECRET_ID_KEY: &str = "tencent-secret-id";
pub const TENCENT_SECRET_KEY_KEY: &str = "tencent-secret-key";

pub fn recognizer_engine(state: &Path) -> String {
    match nowsub_state::get(state, RECOGNIZER_KEY)
        .and_then(|value| value.as_str().map(str::to_owned))
        .as_deref()
    {
        Some("tencent") => "tencent".to_owned(),
        _ => "sensevoice".to_owned(),
    }
}

/// 设置页保存的密钥优先，环境变量作为开发时的后备。
pub fn tencent_credentials(state: &Path) -> (Option<String>, Option<String>) {
    let read = |key: &str, env: &str| {
        nowsub_state::get(state, key)
            .and_then(|value| value.as_str().map(|value| value.trim().to_owned()))
            .filter(|value| !value.is_empty())
            .or_else(|| {
                std::env::var(env)
                    .ok()
                    .map(|value| value.trim().to_owned())
                    .filter(|value| !value.is_empty())
            })
    };
    (
        read(TENCENT_SECRET_ID_KEY, "NOWSUB_TENCENT_SECRET_ID"),
        read(TENCENT_SECRET_KEY_KEY, "NOWSUB_TENCENT_SECRET_KEY"),
    )
}

#[derive(Clone)]
pub struct Paths {
    pub runtime: PathBuf,
    pub state: PathBuf,
}

pub struct Services {
    paths: Paths,
    port: u16,
    pcm: Option<String>,
    report: Reporter,
    closing: AtomicBool,
    /// 切换引擎时递增；准备模型的旧任务发现代次过期后不会登记进程。
    core_epoch: AtomicU64,
    core: Mutex<Option<Child>>,
    engines: [Mutex<Option<Child>>; PROVIDERS.len()],
}

#[derive(Clone, Copy)]
struct Provider {
    direction: &'static str,
    key: &'static str,
    port: u16,
}

const PROVIDERS: [Provider; 5] = [
    Provider {
        direction: "zh-ja",
        key: "ZH_JA",
        port: 8090,
    },
    Provider {
        direction: "ja-zh",
        key: "JA_ZH",
        port: 8091,
    },
    Provider {
        direction: "yue-zh",
        key: "YUE_ZH",
        port: 8085,
    },
    Provider {
        direction: "zh-en",
        key: "ZH_EN",
        port: 8092,
    },
    Provider {
        direction: "en-zh",
        key: "EN_ZH",
        port: 8093,
    },
];

impl Provider {
    fn bergamot(self) -> bool {
        matches!(self.direction, "zh-en" | "en-zh")
    }

    fn supplied(self) -> Option<PathBuf> {
        if self.direction == "yue-zh" || self.bergamot() {
            return None;
        }
        std::env::var(format!("NOWSUB_{}_HOME", self.key))
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
    }
    fn executable(self, paths: &Paths) -> PathBuf {
        if self.direction == "yue-zh" {
            return paths.state.join("llama/llama-server.exe");
        }
        if self.bergamot() {
            return self.bundled_executable(paths);
        }
        let name = format!("{}-onnx.exe", self.direction);
        if let Some(home) = self.supplied() {
            return home.join(name);
        }
        let installed = paths.state.join("modules").join(&name);
        if installed.is_file() {
            return installed;
        }
        self.bundled_executable(paths)
    }
    fn bundled_executable(self, paths: &Paths) -> PathBuf {
        let name = if self.bergamot() {
            "nowsub-translate-bergamot.exe".into()
        } else {
            format!("{}-onnx.exe", self.direction)
        };
        paths.runtime.join("modules").join(name)
    }
    fn engine_present(self, paths: &Paths) -> bool {
        let executable = self.executable(paths);
        executable.is_file()
            && (!self.bergamot() || executable.with_file_name("bergamot.dll").is_file())
    }
    fn work(self, paths: &Paths) -> PathBuf {
        paths.state.join(format!(".{}", self.direction))
    }
}

impl Services {
    pub fn new(paths: Paths, port: u16, pcm: Option<String>, report: Reporter) -> Arc<Self> {
        Arc::new(Self {
            paths,
            port,
            pcm,
            report,
            closing: AtomicBool::new(false),
            core_epoch: AtomicU64::new(0),
            core: Mutex::new(None),
            engines: std::array::from_fn(|_| Mutex::new(None)),
        })
    }
    pub fn start_core(
        self: &Arc<Self>,
        complete: impl FnOnce(Result<u16>) + Send + 'static,
    ) {
        let epoch = self.core_epoch.load(Ordering::SeqCst);
        self.start_core_at(epoch, complete);
    }
    fn start_core_at(
        self: &Arc<Self>,
        epoch: u64,
        complete: impl FnOnce(Result<u16>) + Send + 'static,
    ) {
        let service = Arc::clone(self);
        thread::spawn(move || {
            if service.closing.load(Ordering::Relaxed) {
                return;
            }
            match service.launch_core(epoch) {
                Ok(Some(output)) => complete(read_core_ready(output)),
                Ok(None) => {}
                Err(error) => {
                    log::error("service", format_args!("launch_failed io_kind={:?}", error.downcast_ref::<io::Error>().map(io::Error::kind)));
                    complete(Err(error));
                }
            }
        });
    }
    /// 切换识别引擎时先停掉旧服务，再按新设置启动。
    pub fn restart_core(
        self: &Arc<Self>,
        complete: impl FnOnce(Result<u16>) + Send + 'static,
    ) {
        // 代次在停掉当前进程之前递增：仍在准备模型的旧任务随后会自行放弃。
        let epoch = self.core_epoch.fetch_add(1, Ordering::SeqCst) + 1;
        {
            let mut core = self.core.lock().unwrap();
            stop(&mut core);
        }
        self.start_core_at(epoch, complete);
    }
    fn launch_core(&self, epoch: u64) -> Result<Option<ChildStdout>> {
        let program = std::env::current_exe()?;
        let engine = recognizer_engine(&self.paths.state);
        let models = models::recognition_for(&engine);
        if !download::present_cached(&self.paths.state, &models) {
            (self.report)("recognitionPreparing");
            download::run_cached(
                &self.paths.state,
                &models,
                &|_| (self.report)("recognitionDownloading"),
                &self.closing,
                &|_, _| {},
            )?;
        }
        // sherpa-onnx uses narrow Windows file APIs. Keep Unicode in the child's
        // working directory and pass only the ASCII cache filenames to the library.
        let model_directory = self.paths.state.join("assets");
        let model_filename = |name| -> Result<PathBuf> {
            Ok(self.model_path(&models, name)?.strip_prefix(&model_directory)?.to_owned())
        };
        let mut core = self.core.lock().unwrap();
        if self.closing.load(Ordering::Relaxed) {
            return Ok(None);
        }
        if epoch != self.core_epoch.load(Ordering::SeqCst) {
            log::info("service", "core_epoch_superseded");
            return Ok(None);
        }
        let mut command = hidden(&program);
        command
            .current_dir(&model_directory)
            .args([
                "--service",
                "--live-language",
                "--num-threads",
                "1",
                "--port",
                &self.port.to_string(),
            ]);
        if engine == "tencent" {
            ensure!(
                self.paths.runtime.join("modules/tencent.asr.nowsub").is_file(),
                "缺少腾讯云识别组件"
            );
            let (secret_id, secret_key) = tencent_credentials(&self.paths.state);
            let secret_id = secret_id.context("请先在设置中填写腾讯云 SecretId")?;
            let secret_key = secret_key.context("请先在设置中填写腾讯云 SecretKey")?;
            command
                .arg("--recognizer")
                .arg("tencent")
                .env("NOWSUB_TENCENT_SECRET_ID", secret_id)
                .env("NOWSUB_TENCENT_SECRET_KEY", secret_key);
        } else {
            command
                .arg("--model")
                .arg(model_filename("sense-voice/model.int8.onnx")?)
                .arg("--tokens")
                .arg(model_filename("sense-voice/tokens.txt")?);
        }
        command
            .arg("--vad-model")
            .arg(model_filename("silero_vad.onnx")?)
            .arg("--runtime")
            .arg(&self.paths.runtime)
            .env("NOWSUB_STATE_DIR", &self.paths.state)
            .env("NOWSUB_DESKTOP_SEGMENTATION_STATE", &self.paths.state)
            .env("NOWSUB_NOTIFY_READY", "1")
            .stdout(Stdio::piped());
        if let Some(pcm) = &self.pcm {
            command.args(["--pcm-shared", pcm]);
        } else {
            command.env("NOWSUB_DESKTOP_INPUT_STATE", &self.paths.state);
        }
        let mut child = command.spawn().context("无法启动 NowSub 识别服务")?;
        if epoch != self.core_epoch.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            log::info("service", "core_epoch_discarded");
            return Ok(None);
        }
        log::info("service", format_args!("spawned child_pid={} start_port={}", child.id(), self.port));
        let output = child.stdout.take().expect("识别服务已配置输出管道");
        *core = Some(child);
        Ok(Some(output))
    }
    fn model_path(&self, models: &[models::Asset], key: &str) -> Result<PathBuf> {
        models.iter().find(|model| model.path == key)
            .and_then(|model| download::cached_path(&self.paths.state, model))
            .with_context(|| format!("缺少已校验的模型 {key}"))
    }
    pub fn warm_japanese(&self, cancel: &AtomicBool) -> Result<()> {
        for (index, provider) in PROVIDERS[..2].iter().enumerate() {
            let _gate = self.engines[index].lock().unwrap();
            self.prepare_models(*provider, cancel)?;
        }
        Ok(())
    }
    pub fn check_translation(&self, directions: &[String]) -> Result<()> {
        let cancel = AtomicBool::new(false);
        for direction in directions {
            let index = PROVIDERS
                .iter()
                .position(|provider| provider.direction == direction)
                .with_context(|| format!("无效的翻译方向：{direction}"))?;
            if !self.external_translation(index) {
                self.manage_translation(index, true, |_| {})?;
            }
            self.prepare(index, &cancel)?;
        }
        Ok(())
    }
    fn prepare_models(&self, provider: Provider, cancel: &AtomicBool) -> Result<()> {
        let supplied = provider.supplied();
        let assets =
            models::translation(provider.direction, &self.paths.runtime, &self.paths.state);
        let report = |msg: String| {
            if msg.contains('块') {
                (self.report)("translationDownloading");
            }
        };
        if let Some(home) = supplied {
            download::run(&home.join("onnx-int8"), &assets, &report, cancel)
        } else {
            download::run_cached(&self.paths.state, &assets, &report, cancel, &|_, _| {})
        }
    }
    pub fn external_translation(&self, index: usize) -> bool {
        PROVIDERS[index].supplied().is_some()
    }
    pub fn translation_installed(&self, index: usize) -> bool {
        let provider = PROVIDERS[index];
        let supplied = provider.supplied();
        let assets =
            models::translation(provider.direction, &self.paths.runtime, &self.paths.state);
        provider.engine_present(&self.paths) && if let Some(home) = supplied {
            download::present(&home.join("onnx-int8"), &assets)
        } else {
            download::present_cached(&self.paths.state, &assets)
        }
    }
    pub fn manage_translation(
        &self,
        index: usize,
        install: bool,
        progress: impl Fn(u8) + Sync,
    ) -> Result<()> {
        let provider = PROVIDERS[index];
        ensure!(
            !self.external_translation(index),
            "外部翻译模块由其原目录管理"
        );
        log::info("translation", format_args!("module_change_started direction={} install={install}", provider.direction));
        let mut child = self.engines[index].lock().unwrap();
        let mut assets =
            models::translation(provider.direction, &self.paths.runtime, &self.paths.state);
        if !install {
            stop(&mut child);
            let shared: std::collections::HashSet<_> = PROVIDERS.iter().enumerate()
                .filter(|(other, _)| *other != index && self.translation_installed(*other))
                .flat_map(|(_, other)| models::translation(other.direction, &self.paths.runtime, &self.paths.state))
                .map(|asset| asset.hash).collect();
            assets.retain(|asset| !shared.contains(asset.hash));
            if provider.direction == "yue-zh" {
                assets.push(models::cantonese_engine());
            }
            download::remove_cached(&self.paths.state, &assets, &self.closing)?;
            if provider.direction == "yue-zh" {
                remove_directory(&self.paths.state.join("llama"))?;
            } else if !provider.bergamot() {
                let executable = self.paths.state.join("modules").join(format!("{}-onnx.exe", provider.direction));
                if executable.is_file() {
                    fs::remove_file(executable)?;
                }
            }
            remove_directory(&provider.work(&self.paths))?;
            return Ok(());
        }

        let needs_engine =
            provider.direction == "yue-zh" && !provider.engine_present(&self.paths);
        if provider.bergamot() {
            ensure!(
                provider.engine_present(&self.paths),
                "缺少中英翻译程序，请从完整的 NowSub 运行目录启动。"
            );
        }
        let total = assets.iter().map(|asset| asset.size).sum::<u64>()
            + if needs_engine {
                models::cantonese_engine().size
            } else {
                0
            };
        let files = Mutex::new(std::collections::HashMap::new());
        let update = |file, bytes| {
            let mut files = files.lock().unwrap();
            files.insert(file, bytes);
            let percent = files.values().sum::<u64>() * 100 / total;
            // 完成校验和引擎解包之前，进度条保留最后一格。
            progress(percent.min(99) as u8);
        };
        progress(0);
        download::run_cached(&self.paths.state, &assets, &|_| {}, &self.closing, &update)?;
        if provider.direction == "yue-zh" {
            self.cantonese_engine(&self.closing, &update)?;
        } else if provider.direction != "yue-zh" && !provider.bergamot() {
            let dir = self.paths.state.join("modules");
            let source = provider.bundled_executable(&self.paths);
            let target = dir.join(source.file_name().unwrap());
            if !target.is_file() {
                fs::create_dir_all(&dir)?;
                let staging = target.with_extension("installing");
                fs::copy(&source, &staging).context("无法复制翻译引擎")?;
                fs::rename(&staging, &target).context("无法安装翻译引擎")?;
            }
        }
        ensure!(
            provider.engine_present(&self.paths),
            "缺少 {} 翻译程序",
            provider.direction
        );
        Ok(())
    }
    pub fn prepare(&self, index: usize, cancel: &AtomicBool) -> Result<()> {
        let mut current = self.engines[index].lock().unwrap();
        let provider = PROVIDERS[index];
        let port = std::env::var(format!("NOWSUB_{}_PORT", provider.key))
            .ok()
            .and_then(|value| value.parse::<u16>().ok())
            .filter(|port| *port > 0)
            .unwrap_or(provider.port);
        log::info("translation", format_args!("prepare_started direction={}", provider.direction));
        let agent = ureq::AgentBuilder::new()
            .try_proxy_from_env(false)
            .redirects(0)
            .timeout(Duration::from_secs(1))
            .build();
        let health = || {
            let result = agent.get(&format!("http://127.0.0.1:{port}/health")).call();
            result.is_ok_and(|response| {
                !provider.bergamot()
                    || response.header("X-NowSub-Translation") == Some(provider.direction)
            })
        };
        if health() {
            log::info("translation", format_args!("service_reused direction={}", provider.direction));
            return Ok(());
        }
        ensure!(
            self.translation_installed(index),
            "请先安装 {} 翻译模块",
            provider.direction
        );
        let supplied = provider.supplied();
        let assets = models::translation(provider.direction, &self.paths.runtime, &self.paths.state);
        let yue = provider.direction == "yue-zh";
        if yue {
            self.cantonese_engine(cancel, &|_, _| {})?;
        }
        let executable = provider.executable(&self.paths);
        if health() {
            return Ok(());
        }
        if self.closing.load(Ordering::Relaxed) || cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        let mut command = hidden(&executable);
        if yue {
            command.arg("--model").arg(self.model_path(&assets, models::HY_FILE)?).args([
                "--alias",
                "local-small-chat",
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
                "--device",
                "none",
                "--n-gpu-layers",
                "0",
                "--threads",
                "2",
                "--threads-batch",
                "2",
                "--ctx-size",
                "2048",
                "--parallel",
                "1",
                "--jinja",
                "--no-webui",
            ]);
        } else {
            let dir = if let Some(home) = supplied {
                home.join("onnx-int8")
            } else {
                stop(&mut current);
                self.model_workspace(provider, &assets)?
            };
            if provider.bergamot() {
                command.current_dir(&dir).arg(provider.direction).arg(port.to_string());
            } else {
                command.arg("--model-dir").arg(&dir).args(["--port", &port.to_string(), "--threads", "1"]);
            }
        }
        stop(&mut current);
        let mut child = command
            .spawn()
            .with_context(|| format!("启动 {} 翻译服务", provider.direction))?;
        log::info("translation", format_args!("service_spawned direction={} child_pid={}", provider.direction, child.id()));
        for _ in 0..60 {
            if let Some(status) = child.try_wait()? {
                log::warn("translation", format_args!("service_exited direction={} code={:?}", provider.direction, status.code()));
                break;
            }
            if self.closing.load(Ordering::Relaxed) || cancel.load(Ordering::Relaxed) {
                log::info("translation", format_args!("prepare_cancelled direction={}", provider.direction));
                break;
            }
            if health() {
                log::info("translation", format_args!("service_ready direction={}", provider.direction));
                *current = Some(child);
                return Ok(());
            }
            thread::sleep(Duration::from_millis(250));
        }
        let _ = child.kill();
        let _ = child.wait();
        log::warn("translation", format_args!("service_not_ready direction={}", provider.direction));
        anyhow::bail!("{} 翻译服务未能启动", provider.direction)
    }
    fn model_workspace(&self, provider: Provider, assets: &[models::Asset]) -> Result<PathBuf> {
        let dir = provider.work(&self.paths);
        remove_directory(&dir)?;
        fs::create_dir(&dir)?;
        // 旧翻译程序要求固定文件名，在运行目录使用硬链接，不复制权重。
        for model in assets {
            let path = self.model_path(assets, model.path)?;
            let alias = dir.join(model.path);
            fs::hard_link(&path, &alias).or_else(|_| fs::copy(&path, &alias).map(|_| ()))?;
        }
        Ok(dir)
    }
    fn cantonese_engine(
        &self,
        cancel: &AtomicBool,
        progress: download::Progress<'_>,
    ) -> Result<PathBuf> {
        let parent = &self.paths.state;
        let home = parent.join("llama");
        let server = home.join("llama-server.exe");
        if server.is_file() {
            return Ok(server);
        }
        let archive = models::cantonese_engine();
        download::run_cached(
            parent,
            std::slice::from_ref(&archive),
            &|_| {},
            cancel,
            progress,
        )?;
        let staging = parent.join(format!(".llama-{}", std::process::id()));
        fs::create_dir(&staging)?;
        let result = (|| {
            let mut zip = zip::ZipArchive::new(File::open(self.model_path(&[archive], models::LLAMA_ARCHIVE)?)?)?;
            for i in 0..zip.len() {
                ensure!(!cancel.load(Ordering::Relaxed), "模型下载已取消");
                let mut file = zip.by_index(i)?;
                let Some(path) = file.enclosed_name() else {
                    continue;
                };
                let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                    continue;
                };
                let keep = name.starts_with("LICENSE")
                    || (name.starts_with("ggml-cpu-") && name.ends_with(".dll"))
                    || matches!(
                        name,
                        "llama-server.exe"
                            | "llama-server-impl.dll"
                            | "ggml.dll"
                            | "ggml-base.dll"
                            | "libomp.dll"
                            | "llama.dll"
                            | "llama-common.dll"
                            | "mtmd.dll"
                    );
                if keep && file.is_file() {
                    io::copy(&mut file, &mut File::create_new(staging.join(name))?)?;
                }
            }
            ensure!(
                staging.join("llama-server.exe").is_file(),
                "粤语翻译引擎文件缺失"
            );
            if let Err(error) = fs::rename(&staging, &home) {
                if !server.is_file() {
                    return Err(error.into());
                }
            }
            Ok(server)
        })();
        if staging.is_dir() {
            let _ = fs::remove_dir_all(staging);
        }
        result
    }
    pub fn shutdown(&self) {
        log::info("service", "shutdown_started");
        self.closing.store(true, Ordering::Relaxed);
        stop(&mut self.core.lock().unwrap());
        for (slot, provider) in self.engines.iter().zip(PROVIDERS) {
            let mut child = slot.lock().unwrap();
            stop(&mut child);
            let _ = remove_directory(&provider.work(&self.paths));
        }
        log::info("service", "shutdown_complete");
    }
}

pub fn ensure_module(paths: &Paths) -> Result<()> {
    ensure!(
        paths.runtime.join("modules/local.tr.nowsub").is_file()
            || paths.state.join("modules/local.tr.nowsub").is_file(),
        "缺少本地翻译组件"
    );
    Ok(())
}

fn remove_directory(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn read_core_ready(output: impl io::Read) -> Result<u16> {
    let mut output = BufReader::new(output);
    let mut line = Vec::new();
    while output
        .read_until(b'\n', &mut line)
        .context("无法读取识别服务的启动状态")?
        != 0
    {
        if let Some(port) = line.strip_prefix(b"NOWSUB_READY ") {
            let port = std::str::from_utf8(port)?.trim_end().parse::<u16>()?;
            ensure!(port != 0, "识别服务返回了无效端口");
            return Ok(port);
        }
        line.clear();
    }
    anyhow::bail!("识别服务在模型加载完成前退出")
}

fn hidden(program: &Path) -> Command {
    let mut result = Command::new(program);
    if let Some(home) = program.parent() {
        result.current_dir(home);
    }
    result.creation_flags(CREATE_NO_WINDOW);
    result
}

fn stop(child: &mut Option<Child>) {
    if let Some(mut child) = child.take() {
        let _ = child.kill();
        let status = child.wait().ok().and_then(|status| status.code());
        log::info("service", format_args!("child_stopped child_pid={} code={status:?}", child.id()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_port_reported_by_the_service() -> Result<()> {
        assert_eq!(read_core_ready(&b"model log\nNOWSUB_READY 45262\n"[..])?, 45262);
        assert!(read_core_ready(&b"NOWSUB_READY 0\n"[..]).is_err());
        Ok(())
    }

    #[test]
    fn uninstall_removes_only_the_requested_direction() -> Result<()> {
        let root = std::env::temp_dir().join(format!("nowsub-uninstall-{}", std::process::id()));
        fs::create_dir(&root)?;
        let paths = Paths {
            runtime: root.join("runtime"),
            state: root.join("state"),
        };
        let other = PROVIDERS[0];
        let remove = PROVIDERS[2];
        let owned = [
            paths.state.join("llama"),
            remove.work(&paths),
            other.work(&paths),
        ];
        for folder in &owned {
            fs::create_dir_all(folder)?;
            fs::write(folder.join("installed"), b"test")?;
        }
        let service = Services::new(paths, 45261, None, Arc::new(|_| {}));
        service.manage_translation(2, false, |_| unreachable!())?;
        assert!(!owned[0].exists() && !owned[1].exists());
        assert!(owned[2].join("installed").is_file());
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
