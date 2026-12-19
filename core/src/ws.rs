use std::cell::Cell;
use std::collections::VecDeque;
use std::io::ErrorKind;
use std::net::{TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::json;
use tungstenite::handshake::server::{Callback, ErrorResponse, Request, Response, ServerHandshake};
use tungstenite::handshake::{HandshakeError, MidHandshake};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Error, Message, WebSocket};

use crate::caption_style::{StyleState, MAX_STYLE_MESSAGE};
use crate::cli::LIVE_LANGUAGES;
use crate::control::{self, Command, TranslationRequest};
use crate::dsp::{DspSettings, DspState, InputLevel, NoiseSample};
use crate::input_control::Request as InputRequest;

const QUEUE_CAP: usize = 128;
/// 未完成握手的本机连接最长保留时间。
const IO_TIMEOUT: Duration = Duration::from_secs(5);
/// 丢弃 final 的告警汇总间隔，避免逐条刷屏。
const WARN_EVERY: Duration = Duration::from_secs(2);

pub struct LanguageSelection(AtomicUsize);

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct LanguageState(usize);

impl LanguageState {
    pub fn index(self) -> usize {
        self.0 & 7
    }
}

impl LanguageSelection {
    pub fn new(code: &str) -> Self {
        Self(AtomicUsize::new(Self::index(code).unwrap_or(0)))
    }

    fn index(code: &str) -> Option<usize> {
        LIVE_LANGUAGES.iter().position(|&language| language == code)
    }

    pub fn get(&self) -> LanguageState {
        LanguageState(self.0.load(Ordering::Acquire))
    }

    fn select(&self, index: usize) {
        let previous = self.get();
        if previous.index() != index {
            // 把序号与语种合在一次原子更新内，切回刚才的语种也能识别旧字幕。
            let revision = (previous.0 & !7).wrapping_add(8);
            self.0.store(revision | index, Ordering::Release);
        }
    }
}

/// 一条待发送的广播
#[derive(Debug, Clone)]
pub struct Broadcast {
    pub translation: Option<serde_json::Value>,
    pub text: String,
    pub lang: Option<String>,
    pub final_: bool,
    pub emotion: Option<String>,
    pub event: Option<String>,
    pub t0: Option<i64>,
    pub dur: Option<i64>,
}

struct QueuedCaption {
    caption: Broadcast,
    language: Option<LanguageState>,
}

enum Outbound {
    Caption(QueuedCaption),
    Inputs(serde_json::Value),
    Noise(NoiseSample),
}

/// 丢弃 final 的限流计数：避免连续丢弃时逐条刷屏，按时间窗汇总成一行。
struct DropWarn {
    last: Instant,
    count: u64,
}

/// 发送端句柄。pipeline 持有它往外发。
#[derive(Clone)]
pub struct WsHandle {
    tx: SyncSender<Outbound>,
    warn: Arc<Mutex<DropWarn>>,
    input_peak: Arc<Mutex<Option<InputLevel>>>,
    input_dsp: Arc<Mutex<DspSettings>>,
}

impl WsHandle {
    pub fn dsp_settings(&self) -> DspSettings {
        self.input_dsp.lock().unwrap().clone()
    }

    pub fn try_dsp_settings(&self) -> Option<DspSettings> {
        self.input_dsp
            .try_lock()
            .ok()
            .map(|settings| settings.clone())
    }

    pub fn finish_learning(&self, sample: NoiseSample) {
        // A full queue expires the learning request without replacing the old profile.
        let _ = self.tx.try_send(Outbound::Noise(sample));
    }

    pub(crate) fn observe_input(&self, level: InputLevel, reset: bool) {
        // 没有客户端测试时跳过采样；电平显示不能阻塞识别。
        let Ok(mut meter) = self.input_peak.try_lock() else {
            return;
        };
        if let Some(previous) = meter.as_mut() {
            if reset {
                *previous = level;
            } else {
                previous.peak = previous.peak.max(level.peak);
                previous.blocked_peak = previous.blocked_peak.max(level.blocked_peak);
            }
        }
    }

    /// 非阻塞发送：队列满时丢弃。final 丢弃累计计数，最多每 WARN_EVERY 汇总打一行。
    pub fn send(&self, caption: Broadcast, language: Option<LanguageState>) {
        let is_final = caption.final_;
        match self
            .tx
            .try_send(Outbound::Caption(QueuedCaption { caption, language }))
        {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                if is_final {
                    if let Ok(mut w) = self.warn.lock() {
                        w.count += 1;
                        if w.last.elapsed() >= WARN_EVERY {
                            nowsub_state::log::warn("api", format_args!(
                                "caption_queue_full dropped_finals={} elapsed_ms={}",
                                w.count, w.last.elapsed().as_millis()
                            ));
                            w.last = Instant::now();
                            w.count = 0;
                        }
                    }
                }
            }
            Err(TrySendError::Disconnected(_)) => {}
        }
    }

    pub fn send_inputs(&self, snapshot: serde_json::Value) -> bool {
        !matches!(
            self.tx.try_send(Outbound::Inputs(snapshot)),
            Err(TrySendError::Full(_))
        )
    }
}

fn to_json(channel: &str, b: &Broadcast) -> String {
    let mut data = serde_json::Map::new();
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    data.insert("at".into(), json!(at));
    data.insert("text".into(), json!(b.text));
    data.insert("final".into(), json!(b.final_));
    data.insert("lang".into(), json!(b.lang));
    if let Some(value) = &b.translation {
        data.insert("translation".into(), value.clone());
    }
    if let Some(e) = &b.emotion {
        data.insert("emotion".into(), json!(e));
    }
    if let Some(e) = &b.event {
        data.insert("event".into(), json!(e));
    }
    if let Some(t) = b.t0 {
        data.insert("t0".into(), json!(t));
    }
    if let Some(d) = b.dur {
        data.insert("dur".into(), json!(d));
    }

    let mut msg = serde_json::Map::new();
    msg.insert("type".into(), json!("caption"));
    msg.insert("channel".into(), json!(channel));
    msg.insert("data".into(), serde_json::Value::Object(data));
    if !b.final_ {
        msg.insert("transient".into(), json!(true));
    }
    serde_json::Value::Object(msg).to_string()
}

/// 构造发送句柄（客户端 / 独立服务共用）。
fn make_handle(tx: SyncSender<Outbound>) -> WsHandle {
    WsHandle {
        tx,
        input_peak: Arc::default(),
        input_dsp: Arc::default(),
        warn: Arc::new(Mutex::new(DropWarn {
            last: Instant::now(),
            count: 0,
        })),
    }
}

fn bind_listener(start: u16) -> anyhow::Result<TcpListener> {
    for port in start..=u16::MAX {
        match TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)) {
            Ok(listener) => return Ok(listener),
            // Windows can return WSAEACCES for a reserved or exclusively bound port.
            Err(error) if port != 0 && (error.kind() == ErrorKind::AddrInUse
                || (cfg!(windows) && error.raw_os_error() == Some(10013))) => continue,
            Err(error) => return Err(anyhow::anyhow!("无法监听 127.0.0.1:{port}：{error}")),
        }
    }
    anyhow::bail!("从端口 {start} 到 65535 没有可用的字幕端口")
}

pub fn serve(
    channel: String,
    stop: Arc<AtomicBool>,
    language: Option<Arc<LanguageSelection>>,
    commands: Option<SyncSender<Command>>,
    port: u16,
) -> anyhow::Result<(WsHandle, u16, thread::JoinHandle<()>)> {
    let listener = bind_listener(port).map_err(|error| {
        nowsub_state::log::error("api", format_args!("listen_failed port={port} {error}"));
        error
    })?;
    listener.set_nonblocking(true)?;
    let address = listener.local_addr()?;
    nowsub_state::log::info("api", format_args!("listening port={}", address.port()));
    eprintln!("NowSub API: ws://{address}/v1/captions");
    let (tx, rx) = sync_channel(QUEUE_CAP);
    let dsp = DspState::load();
    let handle = make_handle(tx);
    *handle.input_dsp.lock().unwrap() = dsp.settings();
    let input_peak = handle.input_peak.clone();
    let input_dsp = handle.input_dsp.clone();
    let worker = thread::Builder::new()
        .name("ws-standalone".into())
        .spawn(move || {
            run_standalone_server(
                listener,
                &channel,
                &rx,
                &stop,
                language.as_deref(),
                commands.as_ref(),
                &input_peak,
                &input_dsp,
                StyleState::load(),
                dsp,
            )
        })?;
    Ok((handle, address.port(), worker))
}

struct CaptionEndpoint {
    port: u16,
    writable: Rc<Cell<bool>>,
}

impl Callback for CaptionEndpoint {
    fn on_request(self, request: &Request, response: Response) -> Result<Response, ErrorResponse> {
        let headers = request.headers();
        let mut hosts = headers.get_all("host").iter();
        let local_host = hosts
            .next()
            .and_then(|host| host.to_str().ok())
            .is_some_and(|host| {
                let (name, port) = host
                    .split_once(':')
                    .map_or((host, Some(80)), |(name, port)| {
                        (
                            name,
                            port.bytes()
                                .all(|byte| byte.is_ascii_digit())
                                .then(|| port.parse::<u16>().ok())
                                .flatten(),
                        )
                    });
                port == Some(self.port)
                    && (name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost"))
            })
            && hosts.next().is_none();
        let mut origins = headers.get_all("origin").iter();
        let origin = origins.next();
        let allowed_origin = origins.next().is_none()
            && origin.is_none_or(|value| {
                value.as_bytes() == b"https://nowsub.magiconch.com"
                    || value.as_bytes() == b"https://app.nowsub.invalid"
            });
        if request.uri().path() != "/v1/captions" || !local_host || !allowed_origin {
            return Err(tungstenite::http::Response::builder()
                .status(tungstenite::http::StatusCode::FORBIDDEN)
                .body(None)
                .unwrap());
        }
        self.writable.set(origin.is_none());
        Ok(response)
    }
}

type ServerSocket = WebSocket<TcpStream>;
type PendingHandshake = MidHandshake<ServerHandshake<TcpStream, CaptionEndpoint>>;

type CommandReplies = VecDeque<Receiver<serde_json::Value>>;

struct Client {
    socket: ServerSocket,
    writable: bool,
    input_meter: bool,
    dsp_ack: Option<u64>,
    dsp_reply: bool,
    input_revision: Option<u64>,
    pending: CommandReplies,
}

struct LatestCaption {
    payload: String,
    received: Instant,
    language: Option<LanguageState>,
}

impl Client {
    fn subscribe(
        mut socket: ServerSocket,
        writable: bool,
        styles: &StyleState,
        latest: Option<&LatestCaption>,
        language: Option<LanguageState>,
    ) -> Option<Self> {
        if writable {
            socket.set_config(|config| {
                config.max_message_size = Some(MAX_STYLE_MESSAGE);
                config.max_frame_size = Some(MAX_STYLE_MESSAGE);
            });
        }
        if !keep_socket(socket.send(Message::Text(styles.snapshot()))) {
            return None;
        }
        if let Some(latest) = latest.filter(|latest| {
            latest.language == language && latest.received.elapsed() < styles.hold()
        }) {
            if !keep_socket(socket.send(Message::Text(latest.payload.clone()))) {
                return None;
            }
        }
        Some(Self {
            socket,
            writable,
            input_meter: false,
            dsp_ack: None,
            dsp_reply: false,
            input_revision: None,
            pending: CommandReplies::default(),
        })
    }
}

fn keep_socket(result: tungstenite::Result<()>) -> bool {
    result.is_ok() || matches!(result, Err(Error::Io(err)) if err.kind() == ErrorKind::WouldBlock)
}

fn service_client(
    client: &mut Client,
    language: Option<&LanguageSelection>,
    commands: Option<&SyncSender<Command>>,
    styles: &mut StyleState,
    style_changed: &mut bool,
    dsp: &mut DspState,
) -> bool {
    let Client {
        socket,
        pending,
        writable,
        input_meter,
        dsp_ack,
        dsp_reply,
        input_revision,
    } = client;
    while let Some(reply) = pending.front() {
        match reply.try_recv() {
            Ok(mut snapshot) => {
                pending.pop_front();
                if snapshot["type"] == "inputs" {
                    if !accept_inputs(input_revision, &snapshot, true) {
                        if snapshot["selection"].is_string() {
                            let reply = json!({"type":"inputSelection","selection":snapshot["selection"],
                                "active":snapshot["active"],"error":snapshot["error"]});
                            if !keep_socket(socket.write(Message::Text(reply.to_string()))) {
                                return false;
                            }
                        }
                        continue;
                    }
                    dsp.attach(&mut snapshot);
                }
                if !keep_socket(socket.write(Message::Text(snapshot.to_string()))) {
                    return false;
                }
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                pending.pop_front();
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => break,
        }
    }
    for _ in 0..8 {
        match socket.read() {
            Ok(Message::Text(text)) => {
                let message: serde_json::Value = match serde_json::from_str(&text) {
                    Ok(message) => message,
                    Err(_) => continue,
                };
                if message["type"] == "get_style" {
                    if !keep_socket(socket.write(Message::Text(styles.snapshot()))) {
                        return false;
                    }
                    continue;
                }
                // 网页源和框内页面只订阅；宿主用无 Origin 的本机客户端发送控制命令。
                if !*writable {
                    continue;
                }
                if message["type"] == "set_style" {
                    if styles.apply(&message["data"]) {
                        *style_changed = true;
                    } else if !keep_socket(socket.write(Message::Text(styles.snapshot()))) {
                        return false;
                    }
                    continue;
                }
                if message["type"] == "set_input_meter" {
                    *input_meter = message["enabled"] == true;
                    continue;
                }
                if message["type"] == "set_input_dsp" {
                    dsp.apply(&message);
                    *dsp_reply = true;
                    if let Some(id) = message["editId"].as_u64() {
                        // Ordered per connection. A later writer can win this same pass.
                        *dsp_ack = Some(id);
                    }
                    continue;
                }
                if language.is_some() || commands.is_some() {
                    if let Some(language) = language.filter(|_| message["type"] == "set_language") {
                        if let Some(index) =
                            message["lang"].as_str().and_then(LanguageSelection::index)
                        {
                            if language.get().index() != index {
                                nowsub_state::log::info("recognition", format_args!("language_applied code={}", LIVE_LANGUAGES[index]));
                            }
                            language.select(index);
                            let applied =
                                json!({"type": "language", "lang": LIVE_LANGUAGES[index]});
                            if !keep_socket(socket.write(Message::Text(applied.to_string()))) {
                                return false;
                            }
                        }
                    }
                    if let Some(commands) = commands {
                        let (reply, response) = sync_channel(1);
                        let (command, response_type) = match message["type"].as_str() {
                            Some("get_inputs") => {
                                (
                                    Command::Input(InputRequest {
                                        selection: None,
                                        lock: false,
                                        reply,
                                    }),
                                    "inputs",
                                )
                            }
                            Some("set_input" | "lock_audcore_input") => {
                                let Some(id) = message["id"].as_str() else {
                                    continue;
                                };
                                (
                                    Command::Input(InputRequest {
                                        selection: Some(id.into()),
                                        lock: message["type"] == "lock_audcore_input",
                                        reply,
                                    }),
                                    "inputs",
                                )
                            }
                            Some("get_translation") => (
                                Command::Translation(TranslationRequest {
                                    enabled: None,
                                    direction: None,
                                    reply,
                                }),
                                "translation",
                            ),
                            Some("set_translation") => {
                                let Some(enabled) = message["enabled"].as_bool() else {
                                    continue;
                                };
                                let direction = if let Some(requested) = message.get("directions") {
                                    let Some(requested) = requested.as_array().filter(|list| {
                                        !list.is_empty()
                                            && list.iter().all(|item| {
                                                item.as_str().is_some_and(|mode| {
                                                    control::TRANSLATION_DIRECTIONS.contains(&mode)
                                                })
                                            })
                                    }) else {
                                        continue;
                                    };
                                    let selected = control::TRANSLATION_DIRECTIONS
                                        .iter()
                                        .copied()
                                        .filter(|mode| requested.iter().any(|item| item == *mode))
                                        .collect::<Vec<_>>();
                                    Some(selected.join(","))
                                } else {
                                    message["direction"]
                                        .as_str()
                                        .filter(|mode| {
                                            *mode == "auto"
                                                || control::TRANSLATION_DIRECTIONS.contains(mode)
                                        })
                                        .map(str::to_owned)
                                };
                                (
                                    Command::Translation(TranslationRequest {
                                        enabled: Some(enabled),
                                        direction,
                                        reply,
                                    }),
                                    "translation",
                                )
                            }
                            _ => continue,
                        };
                        if pending.len() < control::QUEUE_CAP && commands.try_send(command).is_ok()
                        {
                            pending.push_back(response);
                        } else if !keep_socket(socket.write(Message::Text(
                            json!({
                                "type":response_type,
                                "selection":message["id"],
                                "error":if response_type == "inputs" {"Input control busy"} else {"翻译控制忙，请重试"}
                            })
                            .to_string(),
                        ))) {
                            return false;
                        }
                    }
                }
            }
            Ok(Message::Close(_)) => {
                let _ = socket.flush();
                return false;
            }
            Ok(_) => {}
            Err(Error::Io(err)) if err.kind() == ErrorKind::WouldBlock => break,
            Err(_) => return false,
        }
    }
    keep_socket(socket.flush())
}

fn run_standalone_server(
    listener: TcpListener,
    channel: &str,
    rx: &Receiver<Outbound>,
    stop: &AtomicBool,
    language: Option<&LanguageSelection>,
    commands: Option<&SyncSender<Command>>,
    input_peak: &Mutex<Option<InputLevel>>,
    input_dsp: &Mutex<DspSettings>,
    mut styles: StyleState,
    mut dsp: DspState,
) {
    let port = listener
        .local_addr()
        .expect("local WS listener address")
        .port();
    let mut clients = Vec::new();
    let mut pending: VecDeque<(PendingHandshake, Instant, Rc<Cell<bool>>)> = VecDeque::new();
    let mut latest = None;
    let config = WebSocketConfig {
        max_write_buffer_size: 256 * 1024,
        max_message_size: Some(4096),
        max_frame_size: Some(4096),
        ..Default::default()
    };

    let mut client_count = 0;
    let mut clients_reported = Instant::now();
    let mut last_level = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        for _ in 0..16 {
            match listener.accept() {
                Ok((stream, _)) => {
                    if clients.len() + pending.len() >= 32 || stream.set_nonblocking(true).is_err()
                    {
                        continue;
                    }
                    let writable = Rc::new(Cell::new(false));
                    let callback = CaptionEndpoint {
                        port,
                        writable: writable.clone(),
                    };
                    match tungstenite::accept_hdr_with_config(stream, callback, Some(config)) {
                        Ok(socket) => {
                            clients.extend(Client::subscribe(
                                socket,
                                writable.get(),
                                &styles,
                                latest.as_ref(),
                                language.map(LanguageSelection::get),
                            ));
                        }
                        Err(HandshakeError::Interrupted(handshake)) => {
                            pending.push_back((handshake, Instant::now(), writable))
                        }
                        Err(HandshakeError::Failure(_)) => {}
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) => {
                    nowsub_state::log::warn("api", format_args!("accept_failed kind={:?}", e.kind()));
                    break;
                }
            }
        }

        for _ in 0..pending.len() {
            let (handshake, started, writable) = pending.pop_front().unwrap();
            if started.elapsed() >= IO_TIMEOUT {
                continue;
            }
            match handshake.handshake() {
                Ok(socket) => clients.extend(Client::subscribe(
                    socket,
                    writable.get(),
                    &styles,
                    latest.as_ref(),
                    language.map(LanguageSelection::get),
                )),
                Err(HandshakeError::Interrupted(handshake)) => {
                    pending.push_back((handshake, started, writable));
                }
                Err(HandshakeError::Failure(_)) => {}
            }
        }
        let mut style_changed = false;
        clients.retain_mut(|client| {
            service_client(
                client,
                language,
                commands,
                &mut styles,
                &mut style_changed,
                &mut dsp,
            )
        });
        if style_changed {
            broadcast(&mut clients, &styles.snapshot());
        }
        let changed = dsp.flush_changes(false);
        if changed {
            *input_dsp.lock().unwrap() = dsp.settings();
        }
        clients.retain_mut(|client| {
            let reply = std::mem::take(&mut client.dsp_reply);
            !client.writable || (!changed && !reply)
                || keep_socket(client.socket.send(Message::Text(dsp.snapshot(client.dsp_ack))))
        });
        if last_level.elapsed() >= Duration::from_millis(60) {
            last_level = Instant::now();
            let enabled = clients.iter().any(|client| client.input_meter);
            let level = std::mem::replace(
                &mut *input_peak.lock().unwrap(),
                enabled.then(InputLevel::default),
            );
            if enabled {
                let level = level.unwrap_or_default();
                let mut message = json!({"type":"inputLevel","peak":level.peak});
                if level.blocked_peak > 0.0 {
                    message["blockedPeak"] = json!(level.blocked_peak);
                }
                let message = message.to_string();
                clients.retain_mut(|client| {
                    !client.input_meter
                        || keep_socket(client.socket.send(Message::Text(message.clone())))
                });
            }
        }
        if clients.len() != client_count && clients_reported.elapsed() >= Duration::from_secs(1) {
            client_count = clients.len();
            clients_reported = Instant::now();
            nowsub_state::log::info("api", format_args!("subscribers={client_count}"));
        }
        styles.save_pending(false);

        match rx.recv_timeout(Duration::from_millis(15)) {
            Ok(Outbound::Caption(message))
                if message.language == language.map(LanguageSelection::get) =>
            {
                let payload = to_json(channel, &message.caption);
                broadcast(&mut clients, &payload);
                latest = Some(LatestCaption {
                    payload,
                    received: Instant::now(),
                    language: message.language,
                });
            }
            Ok(Outbound::Noise(sample)) => dsp.finish(sample),
            Ok(Outbound::Inputs(mut snapshot)) => {
                dsp.attach(&mut snapshot);
                let message = snapshot.to_string();
                clients.retain_mut(|client| {
                    !client.writable
                        || !accept_inputs(&mut client.input_revision, &snapshot, false)
                        || keep_socket(client.socket.send(Message::Text(message.clone())))
                });
            }
            Ok(_) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    styles.save_pending(true);
    dsp.flush_changes(true);
    for client in &mut clients {
        let _ = client.socket.close(None);
    }
}

fn accept_inputs(current: &mut Option<u64>, snapshot: &serde_json::Value, reply: bool) -> bool {
    if !reply && current.is_none() {
        return false;
    }
    let Some(revision) = snapshot["revision"].as_u64() else {
        return reply;
    };
    if current.is_some_and(|seen| revision <= seen) {
        return false;
    }
    *current = Some(revision);
    true
}

fn broadcast(clients: &mut Vec<Client>, payload: &str) {
    clients.retain_mut(|client| keep_socket(client.socket.send(Message::Text(payload.into()))));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_listeners_skip_occupied_ports() {
        let occupied = bind_listener(0).unwrap();
        let start = occupied.local_addr().unwrap().port();
        let (first, second) = thread::scope(|scope| {
            let first = scope.spawn(|| bind_listener(start).unwrap());
            let second = bind_listener(start).unwrap();
            (first.join().unwrap(), second)
        });
        let first = first.local_addr().unwrap().port();
        let second = second.local_addr().unwrap().port();
        assert!(first > start && second > start);
        assert_ne!(first, second);
    }
    use tungstenite::client::IntoClientRequest;

    #[test]
    fn input_notifications_cannot_replace_a_newer_selection() {
        let mut current = None;
        let before = json!({"revision": 1});
        let selected = json!({"revision": 2});
        let after = json!({"revision": 3});
        assert!(!accept_inputs(&mut current, &before, false));
        assert!(accept_inputs(&mut current, &selected, true));
        assert!(!accept_inputs(&mut current, &before, false));
        assert!(!accept_inputs(&mut current, &selected, false));
        assert!(accept_inputs(&mut current, &after, false));
        assert!(accept_inputs(&mut current, &json!({"error":"busy"}), true));
    }

    fn caption(text: &str) -> Broadcast {
        Broadcast {
            translation: None,
            text: text.into(),
            lang: Some("zh".into()),
            final_: true,
            emotion: None,
            event: None,
            t0: Some(123),
            dur: Some(456),
        }
    }

    fn connect(addr: std::net::SocketAddr) -> ServerSocket {
        let mut client = connect_request(addr, None, None).unwrap();
        assert_eq!(receive(&mut client)["type"], "style");
        client
    }

    fn connect_request(
        addr: std::net::SocketAddr,
        origin: Option<&str>,
        host: Option<&str>,
    ) -> tungstenite::Result<ServerSocket> {
        let stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut request = format!("ws://{addr}/v1/captions")
            .into_client_request()
            .unwrap();
        if let Some(origin) = origin {
            request
                .headers_mut()
                .insert("origin", origin.parse().unwrap());
        }
        if let Some(host) = host {
            request.headers_mut().insert("host", host.parse().unwrap());
        }
        tungstenite::client(request, stream)
            .map(|(socket, _)| socket)
            .map_err(|error| match error {
                HandshakeError::Failure(error) => error,
                HandshakeError::Interrupted(_) => unreachable!("blocking test client"),
            })
    }

    fn receive(client: &mut ServerSocket) -> serde_json::Value {
        serde_json::from_str(&client.read().unwrap().into_text().unwrap()).unwrap()
    }

    #[test]
    fn input_meter_accumulates_processed_and_blocked_peaks_only_while_enabled() {
        let handle = make_handle(sync_channel(1).0);
        let level = |peak, blocked_peak| InputLevel { peak, blocked_peak };
        handle.observe_input(level(1.0, 0.1), false);
        assert_eq!(*handle.input_peak.lock().unwrap(), None);
        *handle.input_peak.lock().unwrap() = Some(InputLevel::default());
        handle.observe_input(level(0.75, 0.0), true);
        handle.observe_input(level(0.1, 0.02), false);
        assert_eq!(*handle.input_peak.lock().unwrap(), Some(level(0.75, 0.02)));
        handle.observe_input(level(1.0, 0.01), false);
        assert_eq!(*handle.input_peak.lock().unwrap(), Some(level(1.0, 0.02)));
        handle.observe_input(level(0.25, 0.0), true);
        assert_eq!(*handle.input_peak.lock().unwrap(), Some(level(0.25, 0.0)));
    }

    #[test]
    fn input_meter_only_reaches_subscribed_native_clients() {
        let (handle, addr, server) = isolated_server();
        let mut client = connect(addr);
        let mut observer = connect(addr);
        let mut browser =
            connect_request(addr, Some("https://nowsub.magiconch.com"), None).unwrap();
        assert_eq!(receive(&mut browser)["type"], "style");
        let subscribe = |socket: &mut ServerSocket, enabled: bool| {
            let command = json!({"type":"set_input_meter","enabled":enabled});
            socket.send(Message::Text(command.to_string())).unwrap();
        };
        subscribe(&mut browser, true);
        subscribe(&mut client, true);
        assert_eq!(
            receive(&mut client),
            json!({"type":"inputLevel","peak":0.0})
        );
        handle.send(caption("测试"), None);
        assert_eq!(receive(&mut browser)["type"], "caption");
        assert_eq!(receive(&mut observer)["type"], "caption");

        subscribe(&mut client, false);
        client
            .send(Message::Text(r#"{"type":"get_style"}"#.into()))
            .unwrap();
        assert!((0..32).any(|_| receive(&mut client)["type"] == "style"));
        subscribe(&mut observer, true);
        assert_eq!(receive(&mut observer)["type"], "inputLevel");
        handle.send(caption("已停止"), None);
        assert_eq!(receive(&mut client)["type"], "caption");
        drop(handle);
        server.join().unwrap();
    }

    #[test]
    fn input_dsp_updates_handle_and_broadcasts_only_to_native_clients() {
        let (handle, addr, server) = isolated_server();
        let mut client = connect(addr);
        let mut browser =
            connect_request(addr, Some("https://nowsub.magiconch.com"), None).unwrap();
        assert_eq!(receive(&mut browser)["type"], "style");

        let cmd = json!({"type":"set_input_dsp","gateDb":-36.0,"gainDb":6.0});
        browser.send(Message::Text(cmd.to_string())).unwrap();
        client.send(Message::Text(cmd.to_string())).unwrap();
        assert_eq!(
            receive(&mut client),
            json!({"type":"inputDsp","gateDb":-36.0,"gainDb":6.0,
                "denoise":false,"hasNoiseProfile":false,"learning":false,
                "learnFailed":false,"saveFailed":false,"savePending":false})
        );
        assert_eq!(handle.dsp_settings().gate_db, -36.0);
        assert_eq!(handle.dsp_settings().gain_db, 6.0);
        handle.send(caption("ok"), None);
        assert_eq!(receive(&mut browser)["type"], "caption");
        drop(handle);
        server.join().unwrap();
    }

    fn isolated_server() -> (WsHandle, std::net::SocketAddr, thread::JoinHandle<()>) {
        test_server(DspState::default())
    }

    fn test_server(dsp: DspState) -> (WsHandle, std::net::SocketAddr, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let (tx, rx) = sync_channel(4);
        let handle = make_handle(tx);
        let settings = handle.input_dsp.clone();
        let peak = handle.input_peak.clone();
        let server = thread::spawn(move || {
            run_standalone_server(
                listener,
                "speech",
                &rx,
                &AtomicBool::new(false),
                None,
                None,
                &peak,
                &settings,
                StyleState::default(),
                dsp,
            )
        });
        (handle, addr, server)
    }

    #[test]
    fn desktop_exit_flushes_another_controllers_last_edit() -> std::io::Result<()> {
        let root = std::env::temp_dir().join(format!("nowsub-dsp-quit-{}", std::process::id()));
        std::fs::create_dir(&root)?;
        let (handle, addr, server) = test_server(DspState::at_path(Some(root.clone())));
        let mut desktop = connect(addr);
        let mut controller = connect(addr);
        let edit = json!({"type":"set_input_dsp","gainDb":8,"editId":1});
        controller.send(Message::Text(edit.to_string())).unwrap();
        assert_eq!(receive(&mut desktop)["savePending"], true);
        let quit = json!({"type":"set_input_dsp","flush":true,"editId":u64::MAX});
        desktop.send(Message::Text(quit.to_string())).unwrap();
        let mut reply = receive(&mut desktop);
        if reply["ack"].is_null() {
            reply = receive(&mut desktop);
        }
        assert_eq!(reply["ack"], u64::MAX);
        assert_eq!(reply["savePending"], false);
        assert_eq!(DspState::at_path(Some(root.clone())).settings().gain_db, 8.0);
        drop(handle);
        server.join().unwrap();
        std::fs::remove_file(root.join("nowsub.json"))?;
        std::fs::remove_file(root.join(".nowsub-lock"))?;
        std::fs::remove_dir(root)
    }

    #[test]
    fn input_dsp_ack_is_private_and_includes_unchanged_edits() {
        let (handle, addr, server) = isolated_server();
        let mut a = connect(addr);
        let mut b = connect(addr);
        let edit = |socket: &mut ServerSocket, id, gain, gate| {
            let cmd = json!({"type":"set_input_dsp","editId":id,"gainDb":gain,"gateDb":gate});
            socket.send(Message::Text(cmd.to_string())).unwrap();
        };
        edit(&mut a, 17, 7, -30);
        edit(&mut b, 42, 8, -32);
        for (socket, id) in [(&mut a, 17), (&mut b, 42)] {
            let mut reply = receive(socket);
            if reply["ack"].is_null() {
                reply = receive(socket);
            }
            assert_eq!(reply["ack"], id);
        }
        edit(&mut b, 43, 10, -35);
        for (socket, id) in [(&mut a, 17), (&mut b, 43)] {
            let mut reply = receive(socket);
            if reply["gainDb"] != 10.0 {
                reply = receive(socket);
            }
            assert_eq!(reply["ack"], id);
            assert_eq!(reply["gainDb"], 10.0);
            assert_eq!(reply["gateDb"], -35.0);
        }
        edit(&mut a, 18, 10, -35);
        assert_eq!(receive(&mut a)["ack"], 18);
        drop(handle);
        server.join().unwrap();
    }

    #[test]
    fn standalone_broadcasts_recognition_json() {
        let (handle, addr, server) = isolated_server();

        let mut client = connect(addr);
        handle.send(caption("测试语音"), None);

        let value = receive(&mut client);
        assert_eq!(value["type"], "caption");
        assert_eq!(value["channel"], "speech");
        assert_eq!(value["data"]["text"], "测试语音");
        assert_eq!(value["data"]["final"], true);
        assert_eq!(value["data"]["t0"], 123);
        assert_eq!(value["data"]["dur"], 456);
        assert!(value["data"]["at"].as_u64().unwrap() > 0);

        drop(handle);
        server.join().unwrap();
    }

    #[test]
    fn language_switch_rejects_stale_captions_and_input_requests_keep_order() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let (tx, rx) = sync_channel(4);
        let (input_tx, input_rx) = sync_channel(control::QUEUE_CAP);
        let language = Arc::new(LanguageSelection::new("zh"));
        let server_language = language.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let server_stop = stop.clone();
        let server = thread::spawn(move || {
            run_standalone_server(
                listener,
                "speech",
                &rx,
                &server_stop,
                Some(&server_language),
                Some(&input_tx),
                &Mutex::default(),
                &Mutex::default(),
                StyleState::default(),
                DspState::default(),
            )
        });
        let mut client = connect(addr);
        let old_language = language.get();
        for request in [
            json!({"type":"get_inputs"}),
            json!({"type":"set_input","id":"device-2"}),
            json!({"type":"set_language","lang":"ja"}),
            json!({"type":"set_language","lang":"zh"}),
        ] {
            client.send(Message::Text(request.to_string())).unwrap();
        }
        assert_eq!(receive(&mut client), json!({"type":"language","lang":"ja"}));
        assert_eq!(receive(&mut client), json!({"type":"language","lang":"zh"}));
        let timeout = Duration::from_secs(2);
        let Command::Input(first) = input_rx.recv_timeout(timeout).unwrap() else {
            panic!("expected input query");
        };
        let Command::Input(second) = input_rx.recv_timeout(timeout).unwrap() else {
            panic!("expected input selection");
        };
        assert_eq!(first.selection, None);
        assert_eq!(second.selection.as_deref(), Some("device-2"));
        first
            .reply
            .send(json!({"type":"inputs","active":"First microphone"}))
            .unwrap();
        second
            .reply
            .send(json!({"type":"inputs","active":"Second microphone"}))
            .unwrap();
        assert_eq!(receive(&mut client)["active"], "First microphone");
        assert_eq!(receive(&mut client)["active"], "Second microphone");

        let handle = make_handle(tx);
        handle.send(caption("旧字幕"), Some(old_language));
        handle.send(caption("新字幕"), Some(language.get()));
        assert_eq!(receive(&mut client)["data"]["text"], "新字幕");
        stop.store(true, Ordering::SeqCst);
        server.join().unwrap();
    }

    #[test]
    fn translation_controls_share_the_v1_socket_and_acknowledge_the_applied_state() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let (_caption_tx, captions) = sync_channel(1);
        let (command_tx, commands) = sync_channel(control::QUEUE_CAP);
        let stop = Arc::new(AtomicBool::new(false));
        let server_stop = stop.clone();
        let server = thread::spawn(move || {
            run_standalone_server(
                listener,
                "speech",
                &captions,
                &server_stop,
                None,
                Some(&command_tx),
                &Mutex::default(),
                &Mutex::default(),
                StyleState::default(),
                DspState::default(),
            )
        });
        let mut client = connect(addr);
        let mut stage = None;
        let mut direction = "auto".to_owned();
        for (message, expected, selected) in [
            (json!({"type":"get_translation"}), false, None),
            (json!({"type":"set_translation","enabled":true}), true, None),
            (
                json!({"type":"set_translation","enabled":true,"direction":"yue-zh"}),
                true,
                Some("yue-zh"),
            ),
            (json!({"type":"get_translation"}), true, Some("yue-zh")),
            (
                json!({"type":"set_translation","enabled":true,"direction":"zh-en"}),
                true,
                Some("zh-en"),
            ),
            (
                json!({"type":"set_translation","enabled":true,"direction":"en-zh"}),
                true,
                Some("en-zh"),
            ),
            (
                json!({"type":"set_translation","enabled":false}),
                false,
                None,
            ),
        ] {
            client.send(Message::Text(message.to_string())).unwrap();
            let Command::Translation(request) =
                commands.recv_timeout(Duration::from_secs(2)).unwrap()
            else {
                panic!("expected translation request");
            };
            request.apply(&mut stage, &mut direction, |_, _| Ok(()));
            let mut reply = json!({"type":"translation","enabled":expected});
            if let Some(selected) = selected {
                reply["direction"] = json!(selected);
            }
            assert_eq!(receive(&mut client), reply);
        }
        stop.store(true, Ordering::SeqCst);
        server.join().unwrap();
    }

    #[test]
    fn browser_sources_can_read_styles_and_captions_but_cannot_control_the_core() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let (tx, rx) = sync_channel(4);
        let stop = Arc::new(AtomicBool::new(false));
        let server_stop = stop.clone();
        let server = thread::spawn(move || {
            run_standalone_server(
                listener,
                "speech",
                &rx,
                &server_stop,
                None,
                None,
                &Mutex::default(),
                &Mutex::default(),
                StyleState::default(),
                DspState::default(),
            )
        });
        let browser_source = "https://nowsub.magiconch.com";
        let mut native = connect(addr);
        let mut web = connect_request(addr, Some(browser_source), None).unwrap();
        assert_eq!(receive(&mut web)["data"]["size"], 50.0);
        for (origin, host) in [
            (Some("https://nowsub.magiconch.com.evil.test"), None),
            (None, Some("not-loopback.test")),
        ] {
            let error = connect_request(addr, origin, host).unwrap_err();
            assert!(matches!(error, Error::Http(response) if response.status().as_u16() == 403));
        }
        for request in [
            r#"{"type":"set_style","data":{"size":90}}"#,
            r#"{"type":"get_style"}"#,
        ] {
            web.send(Message::Text(request.into())).unwrap();
        }
        assert_eq!(receive(&mut web)["data"]["size"], 50.0);

        let background = format!("data:image/png;base64,{}", "AbCd".repeat(8000));
        let font = "https://example.com/caption.woff2";
        native
            .send(Message::Text(
                json!({"type":"set_style","data":{
                    "size":80,"font":"Caption","fontFile":font,"backgroundImage":background
                }})
                .to_string(),
            ))
            .unwrap();
        for client in [&mut native, &mut web] {
            let style = receive(client);
            assert_eq!(style["data"]["size"], 80.0);
            assert_eq!(style["data"]["fontFile"], font);
            assert_eq!(style["data"]["backgroundImage"], background);
        }

        let handle = make_handle(tx);
        handle.send(caption("字幕"), None);
        let active = receive(&mut web);
        assert_eq!(active["data"]["text"], "字幕");
        let mut embedded = connect_request(addr, Some("https://app.nowsub.invalid"), None).unwrap();
        assert_eq!(receive(&mut embedded)["data"]["size"], 80.0);
        assert_eq!(receive(&mut embedded), active);

        assert_eq!(receive(&mut native), active);
        native
            .send(Message::Text(
                r#"{"type":"set_style","data":{"hold":0.5}}"#.into(),
            ))
            .unwrap();
        assert_eq!(receive(&mut native)["data"]["hold"], 0.5);
        thread::sleep(Duration::from_millis(550));
        let mut reopened = connect(addr);
        reopened
            .send(Message::Text(r#"{"type":"get_style"}"#.into()))
            .unwrap();
        assert_eq!(receive(&mut reopened)["type"], "style");

        stop.store(true, Ordering::SeqCst);
        server.join().unwrap();
    }
}
