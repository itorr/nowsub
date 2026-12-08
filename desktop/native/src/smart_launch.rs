use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use url::Url;
pub const KEY: &str = "personal-smart-launch";
pub fn default_rule() -> String {
    serde_json::to_string_pretty(&json!({"程序":"msedge.exe","满足任一":[
        {"网址匹配任一":["https://live.bilibili.com/blanc/695841","https://live.bilibili.com/695841"]},
        {"标题包含全部":["示例主播","直播"]}]}))
    .unwrap()
}
pub fn profile() -> Value {
    json!({"id":"rule-1","name":"规则 1","enabled":false,"exitDelay":0,"ruleText":default_rule(),
        "geometry":{"monitor":0,"x":100,"y":100,"width":1000,"height":160},
        "window":{"background":"transparent","backgroundOpacity":100,"textOpacity":100},
        "layout":{"anchorOffsetVersion":2,"rows":2,"order":"history-first","gap":2,
            "previousSize":100,"currentSize":100,"historyAlign":"center","currentAlign":"center",
            "historyPosition":0,"currentPosition":0,"historyOffsetPx":0,"currentOffsetPx":0},"style":{}})
}
pub fn defaults() -> Value {
    json!({"version":2,"selected":"rule-1","profiles":[profile()]})
}
pub fn migrate(old: Value) -> Value {
    if old["version"] == 2 {
        return old;
    }
    let mut first = profile();
    for key in ["enabled", "geometry", "window", "layout", "style"] {
        if let Some(value) = old.get(key) {
            first[key] = value.clone();
        }
    }
    json!({"version":2,"selected":"rule-1","profiles":[first]})
}
pub fn normalize_url(text: &str) -> Result<String> {
    let text = text.trim();
    ensure!(!text.is_empty(), "网址不能为空");
    let full = if text.contains("://") {
        text.to_owned()
    } else {
        format!("https://{text}")
    };
    let mut url = Url::parse(&full)?;
    ensure!(
        matches!(url.scheme(), "http" | "https") && url.host_str().is_some(),
        "网址必须是 HTTP 或 HTTPS 地址"
    );
    ensure!(
        url.username().is_empty() && url.password().is_none(),
        "网址不能包含用户名或密码"
    );
    url.set_query(None);
    url.set_fragment(None);
    Ok(url.to_string().trim_end_matches('/').to_owned())
}
#[derive(Debug)]
pub struct Rule {
    program: String,
    branches: Vec<Branch>,
}
#[derive(Debug)]
enum Branch {
    Urls(Vec<String>),
    Title(Vec<String>),
}
impl Rule {
    pub fn parse(text: &str) -> Result<Self> {
        ensure!(text.len() <= 16384, "规则文本过长");
        let value: Value = serde_json::from_str(text).context("规则 JSON 格式错误")?;
        let object = value.as_object().context("规则必须是 JSON 对象")?;
        ensure!(
            object.len() == 2 && object.contains_key("程序") && object.contains_key("满足任一"),
            "规则只接受“程序”和“满足任一”字段"
        );
        let program = value["程序"]
            .as_str()
            .context("“程序”必须是进程文件名")?
            .trim()
            .to_lowercase();
        ensure!(
            program.ends_with(".exe")
                && program.len() <= 128
                && !program.contains(['/', '\\', '\0']),
            "程序必须是进程文件名，例如 msedge.exe"
        );
        let items = value["满足任一"]
            .as_array()
            .context("“满足任一”必须是数组")?;
        ensure!(
            !items.is_empty() && items.len() <= 32,
            "需要 1–32 组匹配条件"
        );
        let mut branches = vec![];
        for item in items {
            let branch = item.as_object().context("每组条件必须是对象")?;
            ensure!(
                branch.len() == 1,
                "每组只填写“网址匹配任一”或“标题包含全部”其中一项"
            );
            let (key, values) = branch.iter().next().unwrap();
            let values = values.as_array().context("匹配内容必须是字符串数组")?;
            ensure!(
                !values.is_empty() && values.len() <= 32,
                "需要 1–32 项匹配内容"
            );
            let words: Vec<String> = values
                .iter()
                .map(|v| {
                    let word = v.as_str().context("匹配内容必须是字符串")?.trim();
                    ensure!(
                        !word.is_empty() && word.len() <= 2048,
                        "匹配内容不能为空或过长"
                    );
                    Ok(word.to_owned())
                })
                .collect::<Result<_>>()?;
            branches.push(match key.as_str() {
                "网址匹配任一" => Branch::Urls(
                    words
                        .iter()
                        .map(|v| normalize_url(v))
                        .collect::<Result<_>>()?,
                ),
                "标题包含全部" => {
                    Branch::Title(words.into_iter().map(|v| v.to_lowercase()).collect())
                }
                _ => anyhow::bail!("不支持的匹配字段：{key}"),
            });
        }
        Ok(Self { program, branches })
    }
    pub fn matches(&self, focus: &Value) -> bool {
        if focus["program"].as_str().unwrap_or("").to_lowercase() != self.program {
            return false;
        }
        let title = focus["title"].as_str().unwrap_or("").to_lowercase();
        let url = normalize_url(focus["url"].as_str().unwrap_or("")).ok();
        self.branches.iter().any(|b| match b {
            Branch::Urls(items) => url.as_ref().is_some_and(|u| items.contains(u)),
            Branch::Title(words) => words.iter().all(|w| title.contains(w)),
        })
    }
    pub fn description(&self) -> String {
        let groups = self
            .branches
            .iter()
            .map(|b| match b {
                Branch::Urls(items) => format!("网址为 {}", items.join(" 或 ")),
                Branch::Title(words) => format!("标题同时包含 {}", words.join("、")),
            })
            .collect::<Vec<_>>()
            .join("；或者 ");
        format!("前台程序为 {}，并且满足：{}", self.program, groups)
    }
}
pub fn validate(config: &Value) -> Result<()> {
    ensure!(
        config["version"] == 2 && config.to_string().len() <= 1048576,
        "配置版本无效或过大"
    );
    let profiles = config["profiles"].as_array().context("缺少规则页")?;
    ensure!(
        !profiles.is_empty() && profiles.len() <= 32,
        "规则页数量必须为 1–32"
    );
    let mut ids = std::collections::HashSet::new();
    for p in profiles {
        let id = p["id"].as_str().context("缺少规则 ID")?;
        ensure!(
            !id.is_empty() && id.len() <= 64 && ids.insert(id),
            "规则 ID 重复或无效"
        );
        ensure!(
            p["name"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty() && s.len() <= 128),
            "规则名称无效"
        );
        ensure!(
            p["enabled"].is_boolean()
                && p["exitDelay"]
                    .as_f64()
                    .is_some_and(|n| n.is_finite() && (n == -1.0 || (0.0..=86400.0).contains(&n))),
            "退出延迟必须为 -1 或 0–86400 秒"
        );
        ensure!(
            crate::window_geometry::parse(&p["geometry"]).is_some()
                && p["style"].is_object()
                && p["layout"].is_object(),
            "窗体或排版配置无效"
        );
        ensure!(
            matches!(
                p["window"]["background"].as_str(),
                Some("transparent" | "green" | "blue" | "black")
            ) && ["backgroundOpacity", "textOpacity"]
                .iter()
                .all(|key| p["window"][key].as_u64().is_some_and(|n| n <= 100)),
            "窗体外观配置无效"
        );
        Rule::parse(p["ruleText"].as_str().context("缺少规则文本")?)?;
    }
    ensure!(
        config["selected"]
            .as_str()
            .is_some_and(|id| ids.contains(id)),
        "选中的规则页不存在"
    );
    Ok(())
}
pub fn find<'a>(config: &'a Value, id: &str) -> Option<&'a Value> {
    config["profiles"]
        .as_array()?
        .iter()
        .find(|p| p["id"] == id)
}
// Toggle only the requested profile, preserving selection and all profile settings.
pub fn toggle_profile(config: &Value, id: &str) -> Result<Value> {
    let mut config = config.clone();
    let profile = config["profiles"]
        .as_array_mut()
        .context("缺少规则页")?
        .iter_mut()
        .find(|p| p["id"] == id)
        .context("规则页不存在")?;
    profile["enabled"] = json!(!profile["enabled"].as_bool().context("规则开关无效")?);
    Ok(config)
}
#[derive(Default)]
pub struct Scheduler {
    pub active: Option<String>,
    lost_since: Option<f64>,
}
impl Scheduler {
    pub fn choose(
        &mut self,
        config: &Value,
        focus: &Value,
        preview: bool,
        now: f64,
    ) -> Option<String> {
        let profiles = config["profiles"].as_array().unwrap();
        let preview_id = preview
            .then(|| config["selected"].as_str())
            .flatten()
            .filter(|id| find(config, id).is_some_and(|p| p["enabled"] == true));
        let candidate = preview_id
            .or_else(|| {
                profiles
                    .iter()
                    .find(|p| {
                        p["enabled"] == true
                            && Rule::parse(p["ruleText"].as_str().unwrap_or(""))
                                .is_ok_and(|r| r.matches(focus))
                    })
                    .and_then(|p| p["id"].as_str())
            })
            .map(str::to_owned);
        if let Some(active) = self.active.as_deref().and_then(|id| find(config, id)) {
            if active["enabled"] == true && preview_id.is_none() {
                let matches = Rule::parse(active["ruleText"].as_str().unwrap_or(""))
                    .is_ok_and(|r| r.matches(focus));
                if !matches && candidate.is_none() {
                    let since = *self.lost_since.get_or_insert(now);
                    let delay = active["exitDelay"].as_f64().unwrap_or(0.0);
                    if delay == -1.0 || now - since < delay {
                        return self.active.clone();
                    }
                } else {
                    self.lost_since = None;
                }
            }
        }
        self.active = candidate;
        self.lost_since = None;
        self.active.clone()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn config() -> Value {
        let mut c = defaults();
        c["profiles"][0]["enabled"] = json!(true);
        c
    }
    fn focus() -> Value {
        json!({"program":"msedge.exe","title":"示例主播 的直播"})
    }
    #[test]
    fn migration_preserves_old_settings() {
        let mut old = profile();
        old["geometry"]["x"] = json!(321);
        old["enabled"] = json!(true);
        let c = migrate(old);
        validate(&c).unwrap();
        assert_eq!(c["profiles"][0]["geometry"]["x"], 321);
        assert_eq!(c["profiles"][0]["enabled"], true);
        assert_eq!(migrate(c.clone()), c);
    }
    #[test]
    fn rules_enforce_process_and_boolean_groups() {
        let r = Rule::parse(&default_rule()).unwrap();
        assert!(r.matches(&focus()));
        assert!(!r.matches(&json!({"program":"other.exe","title":"示例主播 直播"})));
        assert!(!r.matches(&json!({"program":"msedge.exe","title":"示例主播"})));
        assert!(r.matches(
            &json!({"program":"MSEdge.exe","url":"https://LIVE.bilibili.com/695841/?a=1#x"})
        ));
        assert!(
            !r.matches(&json!({"program":"msedge.exe","url":"https://live.bilibili.com/6958411"}))
        );
        assert!(!r.matches(
            &json!({"program":"msedge.exe","url":"https://live.bilibili.com.evil/695841"})
        ));
        for text in [
            "{}",
            "{",
            r#"{"程序":"msedge.exe","满足任一":[]}"#,
            r#"{"程序":"msedge.exe","满足任一":[{"标题包含全部":[]}]}"#,
        ] {
            assert!(Rule::parse(text).is_err());
        }
    }
    #[test]
    fn delay_cancels_on_return_and_disabled_exits_immediately() {
        let mut c = config();
        c["profiles"][0]["exitDelay"] = json!(2.5);
        let mut s = Scheduler::default();
        assert_eq!(
            s.choose(&c, &focus(), false, 0.0).as_deref(),
            Some("rule-1")
        );
        assert!(s.choose(&c, &Value::Null, false, 1.0).is_some());
        assert!(s.choose(&c, &focus(), false, 3.0).is_some());
        assert!(s.choose(&c, &Value::Null, false, 4.0).is_some());
        assert!(s.choose(&c, &Value::Null, false, 6.49).is_some());
        assert!(s.choose(&c, &Value::Null, false, 6.5).is_none());
        s.choose(&c, &focus(), false, 7.0);
        c["profiles"][0]["enabled"] = json!(false);
        assert!(s.choose(&c, &Value::Null, false, 7.1).is_none());
    }
    #[test]
    fn priority_delay_and_preview() {
        let mut c = config();
        let mut second = profile();
        second["id"] = json!("rule-2");
        second["enabled"] = json!(true);
        second["ruleText"] =
            json!(r#"{"程序":"other.exe","满足任一":[{"标题包含全部":["测试"]}]}"#);
        c["profiles"].as_array_mut().unwrap().push(second);
        c["profiles"][0]["exitDelay"] = json!(2);
        let mut s = Scheduler::default();
        s.choose(&c, &focus(), false, 0.0);
        assert_eq!(
            s.choose(&c, &Value::Null, false, 0.5).as_deref(),
            Some("rule-1")
        );
        let other = json!({"program":"other.exe","title":"测试"});
        assert_eq!(s.choose(&c, &other, false, 1.0).as_deref(), Some("rule-2"));
        assert_eq!(s.choose(&c, &other, false, 3.0).as_deref(), Some("rule-2"));
        c["selected"] = json!("rule-1");
        assert_eq!(
            s.choose(&c, &Value::Null, true, 4.0).as_deref(),
            Some("rule-1")
        );
        c["profiles"][0]["enabled"] = json!(false);
        assert!(s.choose(&c, &Value::Null, true, 5.0).is_none());
        c["profiles"][0]["exitDelay"] = json!(-1);
        assert!(validate(&c).is_ok());
    }
    #[test]
    fn indefinite_delay_and_validation() {
        let mut c = config();
        for delay in [-1.0, 0.0, 0.1, 86400.0] {
            c["profiles"][0]["exitDelay"] = json!(delay);
            assert!(validate(&c).is_ok());
        }
        for delay in [-2.0, -0.5, 86400.1] {
            c["profiles"][0]["exitDelay"] = json!(delay);
            assert!(validate(&c).is_err());
        }
        c["profiles"][0]["exitDelay"] = json!(-1);
        let mut second = profile();
        second["id"] = json!("rule-2");
        second["enabled"] = json!(true);
        second["exitDelay"] = json!(2.5);
        second["ruleText"] =
            json!(r#"{"程序":"other.exe","满足任一":[{"标题包含全部":["测试"]}]}"#);
        c["profiles"].as_array_mut().unwrap().push(second);
        let mut s = Scheduler::default();
        s.choose(&c, &focus(), false, 0.0);
        assert_eq!(
            s.choose(&c, &Value::Null, false, 1.0).as_deref(),
            Some("rule-1")
        );
        assert_eq!(
            s.choose(&c, &Value::Null, false, 1000000.0).as_deref(),
            Some("rule-1")
        );
        let other = json!({"program":"other.exe","title":"测试"});
        assert_eq!(
            s.choose(&c, &other, false, 1000001.0).as_deref(),
            Some("rule-2")
        );
        assert_eq!(
            s.choose(&c, &Value::Null, false, 1000002.0).as_deref(),
            Some("rule-2")
        );
        assert_eq!(
            s.choose(&c, &Value::Null, false, 1000004.49).as_deref(),
            Some("rule-2")
        );
        assert!(s.choose(&c, &Value::Null, false, 1000004.5).is_none());
        s.choose(&c, &focus(), false, 1000005.0);
        c["profiles"][0]["enabled"] = json!(false);
        assert!(s.choose(&c, &Value::Null, false, 1000006.0).is_none());
    }
    #[test]
    fn tray_toggle_preserves_selection_and_other_profile_settings() {
        let mut c = config();
        c["profiles"][0]["exitDelay"] = json!(-1);
        let mut second = profile();
        second["id"] = json!("rule-2");
        second["name"] = json!("直播 & 会议");
        c["profiles"].as_array_mut().unwrap().push(second);
        let toggled = toggle_profile(&c, "rule-2").unwrap();
        let mut expected = c.clone();
        expected["profiles"][1]["enabled"] = json!(true);
        assert_eq!(toggled, expected);
        validate(&toggled).unwrap();
        assert_eq!(toggle_profile(&toggled, "rule-2").unwrap(), c);
        assert!(toggle_profile(&c, "missing-rule").is_err());
        let mut scheduler = Scheduler::default();
        scheduler.choose(&c, &focus(), false, 0.0);
        let disabled = toggle_profile(&c, "rule-1").unwrap();
        assert!(scheduler
            .choose(&disabled, &Value::Null, false, 1.0)
            .is_none());
    }
}
