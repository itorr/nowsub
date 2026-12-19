use serde_json::{json, Map, Value};
use std::{
    io,
    net::TcpStream,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::Receiver,
        Arc,
    },
    thread,
    time::Duration,
};
use tungstenite::{stream::MaybeTlsStream, Message};
use url::Url;
use nowsub_state::log;

#[derive(Default)]
pub struct PendingDsp {
    edits: std::collections::BTreeMap<&'static str, (u64, Value)>,
    awaiting_save: Option<u64>,
}

impl PendingDsp {
    pub fn remember(&mut self, command: &Value) {
        // Only replay persistent controls, never a one-shot noise capture.
        for key in ["gateDb", "gainDb", "denoise"] {
            if let Some(value) = command.get(key) {
                let id = command["editId"].as_u64().unwrap_or_default();
                self.edits.insert(key, (id, value.clone()));
            }
        }
    }

    pub fn acknowledge(&mut self, message: &Value) {
        let Some(ack) = message["ack"].as_u64() else {
            return;
        };
        self.awaiting_save = (message["savePending"] == true).then_some(ack);
        let unsaved = self.awaiting_save.is_some() || message["saveFailed"] == true;
        self.edits.retain(|key, (id, value)| *id > ack || (unsaved && message[*key] == *value));
    }

    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    pub fn changes(&self) -> Map<String, Value> {
        self.edits.iter().map(|(key, (_, value))| ((*key).into(), value.clone())).collect()
    }

    fn replay(&self) -> Option<Value> {
        let latest = self.edits.values().map(|(id, _)| *id).max()?;
        let mut message = json!({"type":"set_input_dsp","editId":latest});
        for (key, (id, value)) in &self.edits {
            if self.awaiting_save.is_some_and(|ack| *id <= ack) {
                // An accepted edit may have been superseded while disconnected.
                message["flush"] = json!(true);
            } else {
                message[*key] = value.clone();
            }
        }
        Some(message)
    }
}

pub fn start(
    endpoint: Url,
    language: String,
    commands: Receiver<Value>,
    shutdown: Arc<AtomicBool>,
    notify: impl Fn(Value) + Send + 'static,
) {
    thread::spawn(move || {
        let mut desired = [json!({"type":"set_language","lang":language}), Value::Null];
        let mut selected_input = None;
        let mut audcore_input = None;
        let mut input_dsp = PendingDsp::default();
        let mut style = Map::new();
        let mut list_inputs = false;
        let mut connection_failed = false;
        const RETRY: Duration = Duration::from_millis(350);
        while !shutdown.load(Ordering::Relaxed) {
            if let Ok((mut socket, _)) = tungstenite::connect(endpoint.as_str()) {
                connection_failed = false;
                log::info("connection", "caption_api_connected");
                let stream: &TcpStream = match socket.get_ref() {
                    MaybeTlsStream::Plain(raw) => raw,
                    MaybeTlsStream::Rustls(tls) => &tls.sock,
                    _ => break,
                };
                let _ = stream.set_read_timeout(Some(Duration::from_millis(65)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                let initial = desired
                    .iter()
                    .filter(|value| !value.is_null())
                    .cloned()
                    .chain(list_inputs.then(|| json!({"type":"get_inputs"})))
                    .chain(selected_input.iter().cloned())
                    .chain(audcore_input.iter().cloned())
                    .chain(input_dsp.replay())
                    .chain((!style.is_empty()).then(|| json!({"type":"set_style","data":style})));
                if initial
                    .into_iter()
                    .all(|item| socket.send(Message::Text(item.to_string())).is_ok())
                {
                    let mut saw_audcore = false;
                    'connected: while !shutdown.load(Ordering::Relaxed) {
                        for item in commands.try_iter().take(64) {
                            remember(
                                &item,
                                &mut desired,
                                &mut selected_input,
                                &mut audcore_input,
                                &mut input_dsp,
                                &mut style,
                                &mut list_inputs,
                            );
                            if socket.send(Message::Text(item.to_string())).is_err() {
                                break 'connected;
                            }
                        }
                        match socket.read() {
                            Ok(Message::Text(text)) if text.len() <= 65536 => {
                                if let Ok(value) = serde_json::from_str(&text) {
                                    let value: Value = value;
                                    if value["type"] == "inputDsp" {
                                        input_dsp.acknowledge(&value);
                                    }
                                    if value["type"] == "inputs" {
                                        if value["locked"] == true {
                                            saw_audcore = true;
                                        } else if saw_audcore && value["locked"] == false {
                                            audcore_input = None;
                                            saw_audcore = false;
                                        }
                                    }
                                    notify(value);
                                }
                            }
                            Ok(Message::Close(_)) => break,
                            Ok(_) => {}
                            Err(tungstenite::Error::Io(e))
                                if matches!(
                                    e.kind(),
                                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                                ) => {}
                            Err(_) => break,
                        }
                    }
                }
                let _ = socket.close(None);
                if !shutdown.load(Ordering::Relaxed) {
                    log::warn("connection", "caption_api_disconnected");
                    if list_inputs {
                        notify(json!({"type":"inputs","offline":true}));
                    }
                }
            } else if !connection_failed {
                log::warn("connection", "caption_api_waiting");
                connection_failed = true;
            }
            if let Ok(command) = commands.recv_timeout(RETRY) {
                remember(
                    &command,
                    &mut desired,
                    &mut selected_input,
                    &mut audcore_input,
                    &mut input_dsp,
                    &mut style,
                    &mut list_inputs,
                );
            }
            for item in commands.try_iter().take(64) {
                remember(
                    &item,
                    &mut desired,
                    &mut selected_input,
                    &mut audcore_input,
                    &mut input_dsp,
                    &mut style,
                    &mut list_inputs,
                );
            }
        }
    });
}

fn remember(
    item: &Value,
    desired: &mut [Value; 2],
    input: &mut Option<Value>,
    audcore: &mut Option<Value>,
    input_dsp: &mut PendingDsp,
    style: &mut Map<String, Value>,
    list: &mut bool,
) {
    match item["type"].as_str() {
        Some("set_language") => desired[0] = item.clone(),
        Some("set_translation") => desired[1] = item.clone(),
        Some("set_input" | "lock_audcore_input") => {
            if item["id"].as_str().and_then(|id| id.strip_prefix("aud-io:")).is_some_and(nowsub_core::audcore_source) {
                *audcore = Some(item.clone());
            } else if item["type"] == "set_input" && audcore.is_none() {
                *input = Some(item.clone());
            }
        }
        Some("set_input_dsp") => input_dsp.remember(item),
        Some("get_inputs") => *list = true,
        Some("set_style") => {
            if let Some(data) = item["data"].as_object() {
                style.extend(data.clone());
            }
        }
        _ => {}
    }
}

#[test]
fn reconnect_checks_accepted_edits_and_replays_only_newer_controls() {
    let mut pending = PendingDsp::default();
    pending.remember(&json!({"editId":1, "gainDb":7}));
    pending.acknowledge(&json!({"ack":1, "gainDb":7, "savePending":true}));
    pending.remember(&json!({"editId":2, "gateDb":-26}));
    let reconnect = pending.replay().unwrap();
    assert_eq!(reconnect, json!({"type":"set_input_dsp","editId":2,"gateDb":-26,"flush":true}));
    pending.acknowledge(&json!({"ack":2, "gainDb":8, "gateDb":-26}));
    assert!(pending.is_empty());
}

#[test]
fn only_unsaved_winning_edits_survive_until_flush() {
    let mut pending = PendingDsp::default();
    pending.remember(&json!({"editId":4, "gainDb":10, "gateDb":-30}));
    pending.acknowledge(&json!({"ack":4, "gainDb":10, "gateDb":-25, "savePending":true}));
    assert_eq!(Value::Object(pending.changes()), json!({"gainDb":10}));
    pending.acknowledge(&json!({"ack":4, "gainDb":10, "gateDb":-25, "savePending":false}));
    assert!(pending.changes().is_empty());
}

#[test]
fn failed_save_replays_controls_but_never_learning() {
    let mut pending = PendingDsp::default();
    pending.remember(&json!({"editId":1, "gainDb":10}));
    pending.remember(&json!({"editId":2, "learnNoise":true}));
    pending.acknowledge(&json!({"ack":2, "gainDb":10, "saveFailed":true}));
    assert_eq!(pending.replay().unwrap(), json!({"type":"set_input_dsp","gainDb":10,"editId":1}));
    pending.acknowledge(&json!({"ack":1, "gainDb":10, "saveFailed":false}));
    assert!(pending.replay().is_none());
}

#[test]
fn superseded_controls_do_not_replay_on_reconnect_or_quit() {
    let mut pending = PendingDsp::default();
    pending.remember(&json!({"editId":1, "gateDb":-30, "gainDb":7}));
    pending.remember(&json!({"editId":2, "gainDb":8}));
    pending.remember(&json!({"editId":3, "gainDb":7}));
    pending.acknowledge(&json!({"ack":1, "gateDb":-34, "gainDb":7}));
    assert_eq!(pending.replay().unwrap(), json!({"type":"set_input_dsp","editId":3,"gainDb":7}));
    pending.acknowledge(&json!({"ack":3, "gateDb":-34, "gainDb":10}));
    assert!(pending.replay().is_none());
    assert!(pending.changes().is_empty());
}
