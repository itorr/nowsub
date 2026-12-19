use crate::audio::{AudioStream, InputModule};
use nowsub_state::log;
use serde_json::{json, Value};
use std::{path::Path, sync::mpsc::SyncSender, time::{Duration, Instant}};

const PREFERENCE: &str = "voice-input";
pub const DEFAULT_OUTPUT: &str = "loopback:default";
const EFFECT_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const EFFECT_OFFLINE_GRACE: Duration = Duration::from_secs(1);

pub fn audcore_source(name: &str) -> bool {
    name.strip_prefix("nowsub-fx-v").or_else(|| name.strip_prefix("nowsub-vst3-v")).is_some_and(|suffix| {
        name.len() <= 64 && suffix.split('-').count() == 6
            && suffix.split('-').all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
    })
}

pub struct Request {
    pub selection: Option<String>,
    pub lock: bool,
    pub reply: SyncSender<Value>,
}

struct Lock {
    previous: Option<String>,
    offline_at: Option<Instant>,
}

impl Lock {
    fn offline(&mut self, available: bool, now: Instant) -> bool {
        if available {
            self.offline_at = None;
            return false;
        }
        now >= *self.offline_at.get_or_insert(now + EFFECT_OFFLINE_GRACE)
    }
}

#[derive(Default)]
pub struct Inputs {
    devices: Vec<(String, String)>,
    shared: Vec<(String, String)>,
    active_shared: Option<String>,
    lock: Option<Lock>,
    revision: u64,
}

impl Inputs {
    pub fn restore<'a>(
        &mut self,
        state: &Path,
        source: &'a InputModule,
        aud_io: Option<&'a InputModule>,
    ) -> Option<AudioStream<'a>> {
        let saved = nowsub_state::get(state, PREFERENCE)?;
        let id = saved.as_str()?;
        self.devices = source.list().unwrap_or_default();
        let selector = if id == "default" || id == DEFAULT_OUTPUT || id.starts_with("aud-io:") {
            Some(id)
        } else {
            find_device(id, &self.devices)
        }?
        .to_owned();
        let restored = if selector == "default" { self.open_default(source) }
            else { self.open(&selector, source, aud_io) };
        if restored.is_err() {
            log::warn("input", "saved_selection_unavailable");
        }
        restored.ok()
    }

    fn open<'a>(
        &mut self,
        id: &str,
        source: &'a InputModule,
        aud_io: Option<&'a InputModule>,
    ) -> anyhow::Result<AudioStream<'a>> {
        if let Some(id) = id.strip_prefix("aud-io:") {
            let stream = aud_io
                .ok_or_else(|| anyhow::anyhow!("Aud-IO 输入模块不可用"))?
                .open(id)?;
            self.active_shared = Some(id.into());
            return Ok(stream);
        }
        let stream = source.open(id)?;
        self.active_shared = None;
        Ok(stream)
    }

    fn open_default<'a>(&mut self, source: &'a InputModule) -> anyhow::Result<AudioStream<'a>> {
        self.open("default", source, None)
            .or_else(|_| self.open(DEFAULT_OUTPUT, source, None))
    }

    fn lock_effect<'a>(
        &mut self,
        id: &str,
        source: &'a InputModule,
        aud_io: Option<&'a InputModule>,
        input: &mut Option<AudioStream<'a>>,
    ) -> anyhow::Result<bool> {
        if self.lock.is_some() && self.active_shared.as_deref() == id.strip_prefix("aud-io:") {
            return Ok(false);
        }
        let previous = self.lock.as_ref().map(|lock| lock.previous.clone()).unwrap_or_else(|| {
            self.active_shared.as_ref().map(|id| format!("aud-io:{id}"))
                .or_else(|| input.as_ref().map(|stream| stream.selector.clone()))
        });
        let stream = self.open(id, source, aud_io)?;
        self.lock = Some(Lock { previous, offline_at: Some(Instant::now() + EFFECT_CONNECT_TIMEOUT) });
        *input = Some(stream);
        Ok(true)
    }

    pub fn apply<'a>(
        &mut self,
        request: Request,
        source: &'a InputModule,
        aud_io: Option<&'a InputModule>,
        input: &mut Option<AudioStream<'a>>,
        state: Option<&Path>,
    ) -> bool {
        if !source.selectable() {
            let _ = request.reply.try_send(json!({
                "type":"inputs", "selectable":false, "inputMeter":input.is_some(),
                "devices":[], "active":null, "selection":request.selection
            }));
            return false;
        }
        let mut changed = false;
        let result = match request.selection.as_deref() {
            None => source.list().map(|devices| self.devices = devices),
            Some(id) if id.strip_prefix("aud-io:").is_some_and(audcore_source) => {
                self.lock_effect(id, source, aud_io, input).map(|locked| changed = locked)
            }
            Some(_) if request.lock => Err(anyhow::anyhow!("无效的声核效果器音源")),
            Some(_) if self.lock.is_some() => Err(anyhow::anyhow!("当前输入已锁定到声核效果器")),
            Some(id)
                if id == "default"
                    || id == DEFAULT_OUTPUT
                    || id.starts_with("aud-io:")
                    || self.devices.iter().any(|(key, _)| key == id) =>
            {
                (|| {
                    let current = input.as_ref().is_some_and(|stream| {
                        if let Some(shared) = &self.active_shared {
                            id.strip_prefix("aud-io:") == Some(shared.as_str())
                        } else {
                            stream.selector == id
                        }
                    });
                    if !current {
                        let opened = if id == "default" && state.is_some() {
                            self.open_default(source)
                        } else {
                            self.open(id, source, aud_io)
                        }?;
                        *input = Some(opened);
                        changed = true;
                    }
                    if let Some(state) = state {
                        nowsub_state::set(state, PREFERENCE, json!(id))?;
                    }
                    Ok(())
                })()
            }
            Some(_) => Err(anyhow::anyhow!("设备列表已变化")),
        };
        if let Some(selection) = request.selection.as_deref() {
            let kind = if selection.starts_with("aud-io:") {
                "aud-io"
            } else if selection.starts_with("loopback:") {
                "loopback"
            } else {
                "device"
            };
            if result.is_ok() {
                log::info("input", format_args!("selection_opened kind={kind}"));
            } else {
                log::warn("input", format_args!("selection_failed kind={kind}"));
            }
        } else if result.is_err() {
            log::warn("input", "enumeration_failed");
        }
        let mut snapshot = self.snapshot(input, result.err().map(|error| error.to_string()));
        if let Some(selection) = request.selection {
            snapshot["selection"] = json!(selection);
        }
        let _ = request.reply.try_send(snapshot);
        changed
    }

    pub fn refresh_shared<'a>(
        &mut self,
        source: &'a InputModule,
        aud_io: Option<&'a InputModule>,
        input: &mut Option<AudioStream<'a>>,
        auto_lock: bool,
    ) -> (bool, bool) {
        let Some(devices) = aud_io.and_then(|module| module.list().ok()) else {
            return (false, false);
        };
        let new_effect = if auto_lock && self.lock.is_none() {
            devices.iter().find(|(id, _)| {
                audcore_source(id) && !self.shared.iter().any(|(old, _)| old == id)
            }).map(|(id, _)| format!("aud-io:{id}"))
        } else {
            None
        };
        let devices_changed = self.shared != devices;
        self.shared = devices;
        if let Some(id) = new_effect {
            match self.lock_effect(&id, source, aud_io, input) {
                Ok(changed) => return (devices_changed, changed),
                Err(_) => log::warn("input", "effect_auto_lock_failed"),
            }
        }
        (devices_changed, self.restore_unlocked(source, aud_io, input))
    }

    fn restore_unlocked<'a>(
        &mut self,
        source: &'a InputModule,
        aud_io: Option<&'a InputModule>,
        input: &mut Option<AudioStream<'a>>,
    ) -> bool {
        let Some(lock) = self.lock.as_mut() else { return false };
        let available = self.active_shared.as_ref().is_some_and(|selected| self.shared.iter().any(|(id, _)| id == selected));
        if !lock.offline(available, Instant::now()) {
            return false;
        }
        let previous = self.lock.take().unwrap().previous;
        self.active_shared = None;
        if let Ok(devices) = source.list() {
            self.devices = devices;
        }
        *input = previous.and_then(|previous| {
            let previous = find_device(&previous, &self.devices).unwrap_or(&previous).to_owned();
            self.open(&previous, source, aud_io).or_else(|_| self.open_default(source)).ok()
        });
        true
    }

    pub fn snapshot(&mut self, input: &Option<AudioStream<'_>>, error: Option<String>) -> Value {
        self.revision += 1;
        let active = input.as_ref().map(|stream| {
            if let Some(id) = &self.active_shared {
                format!("aud-io:{id}")
            } else if stream.selector == "default"
                || stream.selector.starts_with("loopback:")
                || self.devices.iter().any(|(id, _)| *id == stream.selector)
            {
                stream.selector.clone()
            } else {
                stream.name.clone()
            }
        });
        let devices = std::iter::once(json!({"id":"default","name":null}))
            .chain(
                self.devices
                    .iter()
                    .map(|(id, name)| json!({"id":id,"name":name})),
            )
            .chain(self.shared.iter().map(|(id, label)| json!({"id":format!("aud-io:{id}"),"name":label})))
            .chain(self.active_shared.iter().filter(|id| !self.shared.iter().any(|(key, _)| key == *id))
                .map(|id| json!({"id":format!("aud-io:{id}"),"name":format!("Aud-IO · {id}（等待音源）")})))
            .collect::<Vec<_>>();
        let effect_ready = self.lock.is_some() && self.active_shared.as_ref().is_some_and(|selected| {
            self.shared.iter().any(|(id, _)| id == selected)
        });
        json!({"type":"inputs","selectable":self.lock.is_none(),"locked":self.lock.is_some(),"effectReady":effect_ready,
            "inputMeter":true,"devices":devices,"active":active,"error":error,"revision":self.revision})
    }
}

fn find_device<'a>(saved: &str, devices: &'a [(String, String)]) -> Option<&'a str> {
    if let Some((id, _)) = devices.iter().find(|(id, _)| id == saved) {
        return Some(id);
    }
    let loopback = saved.starts_with("loopback:");
    let (_, name) = saved
        .strip_prefix("loopback:")
        .unwrap_or(saved)
        .split_once(':')?;
    let mut matches = devices
        .iter()
        .filter(|(id, label)| id.starts_with("loopback:") == loopback && label == name);
    let (id, _) = matches.next()?;
    matches.next().is_none().then_some(id.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effect_lock_requires_confirmed_absence() {
        let now = Instant::now();
        let mut lock = Lock {
            previous: Some("default".into()),
            offline_at: Some(now + EFFECT_CONNECT_TIMEOUT),
        };
        assert!(!lock.offline(false, now + EFFECT_OFFLINE_GRACE));
        assert!(!lock.offline(true, now + EFFECT_CONNECT_TIMEOUT));

        let missing = now + EFFECT_CONNECT_TIMEOUT * 2;
        assert!(!lock.offline(false, missing));
        assert!(!lock.offline(true, missing + EFFECT_OFFLINE_GRACE / 2));
        let removed = missing + EFFECT_OFFLINE_GRACE;
        assert!(!lock.offline(false, removed));
        assert!(lock.offline(false, removed + EFFECT_OFFLINE_GRACE));
    }

    #[test]
    fn restores_reordered_devices_only_when_the_name_and_kind_match() {
        let mut devices = vec![
            ("0:Speakers".into(), "Speakers".into()),
            ("loopback:2:Speakers".into(), "Speakers".into()),
            ("1:Microphone".into(), "Microphone".into()),
        ];
        assert_eq!(
            find_device("loopback:0:Speakers", &devices),
            Some("loopback:2:Speakers")
        );
        assert_eq!(find_device("2:Microphone", &devices), Some("1:Microphone"));
        assert_eq!(find_device("loopback:2:Microphone", &devices), None);
        devices.push(("3:Microphone".into(), "Microphone".into()));
        assert_eq!(find_device("2:Microphone", &devices), None);
    }
}
