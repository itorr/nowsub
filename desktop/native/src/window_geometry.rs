use serde_json::{json, Value};

#[derive(Debug, PartialEq)]
pub struct WindowGeometry {
    pub monitor: i32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub device: String,
}

pub const STATE_KEY: &str = "caption-window-geometry";

pub fn parse(value: &Value) -> Option<WindowGeometry> {
    let integer = |key: &str, min: i64, max: i64| {
        value[key]
            .as_i64()
            .filter(|n| (min..=max).contains(n))
            .map(|n| n as i32)
    };
    let device = match value.get("device") {
        None | Some(Value::Null) => "",
        Some(Value::String(device)) if device.len() <= 128 && !device.contains('\0') => device,
        _ => return None,
    };
    Some(WindowGeometry {
        monitor: integer("monitor", 0, 31)?,
        x: integer("x", -32768, 32768)?,
        y: integer("y", -32768, 32768)?,
        width: integer("width", 1, 32768)?,
        height: integer("height", 1, 32768)?,
        device: device.to_owned(),
    })
}

pub fn saved(value: &Value) -> Value {
    json!({"monitor":value["monitor"],"device":value["device"],"x":value["x"],
        "y":value["y"],"width":value["width"],"height":value["height"]})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_monitor_relative_physical_rectangles() {
        let value =
            json!({"monitor":1,"device":"\\\\.\\DISPLAY2","x":-20,"y":0,"width":2560,"height":140});
        let rect = parse(&value).unwrap();
        assert_eq!(
            (rect.monitor, rect.x, rect.width, rect.height),
            (1, -20, 2560, 140)
        );
        let mut snapshot = value.clone();
        snapshot["monitors"] = json!([{"id":1}]);
        assert_eq!(saved(&snapshot), value);
    }

    #[test]
    fn rejects_invalid_dimensions_and_ffi_strings() {
        let base = json!({"monitor":0,"x":0,"y":0,"width":900,"height":300});
        for (key, bad) in [
            ("width", json!(0)),
            ("height", json!(-1)),
            ("monitor", json!(32)),
            ("x", json!(0.5)),
            ("y", json!(32769)),
            ("device", json!("display\0name")),
        ] {
            let mut value = base.clone();
            value[key] = bad;
            assert!(parse(&value).is_none(), "{key}");
        }
        assert!(parse(&base).is_some());
    }
}
