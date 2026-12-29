use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Params {
    pub wlanacname: String,
    pub nasip: String,
    pub ssid: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Config {
    pub u: String,
    pub p: String,
    pub gw: String,
    pub t_val: String,
    pub t_on: bool,
    pub d_url: String,
    pub d_on: bool,
    pub d_gap: String,
    pub d_timeout: String,
    pub d_double: bool,
    pub auto: bool,
    pub sniffed: Params,
    pub ssid: String,
    pub mac: String,
}

pub fn load() -> (Config, bool) {
    let Ok(p) = path() else {
        return (Config::default(), false);
    };
    let Ok(bytes) = std::fs::read(&p) else {
        return (Config::default(), false);
    };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return (Config::default(), false);
    };
    let mut c = Config::default();

    if let Some(s) = get_str(&value, "u") {
        c.u = s;
    }
    if let Some(s) = get_str(&value, "p") {
        c.p = s;
    }
    c.gw = get_str(&value, "gw").unwrap_or_else(|| "http://10.224.1.2".into());
    c.t_val = get_str(&value, "t_val").unwrap_or_else(|| "30".into());
    c.t_on = get_bool(&value, "t_on").unwrap_or(true);
    c.d_url = get_str(&value, "d_url").unwrap_or_else(|| "http://www.baidu.com".into());
    c.d_on = get_bool(&value, "d_on").unwrap_or(true);
    c.d_gap = get_str(&value, "d_gap").unwrap_or_else(|| "5".into());
    c.d_timeout = get_str(&value, "d_timeout").unwrap_or_else(|| "3".into());
    c.d_double = get_bool(&value, "d_double").unwrap_or(true);
    c.auto = get_bool(&value, "auto").unwrap_or(false);
    c.ssid = get_str(&value, "ssid").unwrap_or_default();
    if let Some(m) = get_str(&value, "mac") {
        if !m.is_empty() {
            c.mac = m;
        }
    }
    if let Some(sn) = value.get("sniffed").and_then(|v| v.as_object()) {
        c.sniffed.wlanacname = sn.get("wlanacname").map(py_str).unwrap_or_default();
        c.sniffed.nasip = sn.get("nasip").map(py_str).unwrap_or_default();
        c.sniffed.ssid = sn.get("ssid").map(py_str).unwrap_or_default();
    }
    (c, true)
}

fn path() -> Result<std::path::PathBuf, String> {
    let base = std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .ok_or("找不到本地应用数据目录")?;
    Ok(std::path::PathBuf::from(base)
        .join("xiaoyuanwang")
        .join("config.json"))
}

fn get_str(v: &serde_json::Value, key: &str) -> Option<String> {
    v.get(key).map(py_str)
}
fn get_bool(v: &serde_json::Value, key: &str) -> Option<bool> {
    match v.get(key)? {
        serde_json::Value::Bool(b) => Some(*b),
        serde_json::Value::String(s) => match s.to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Some(true),
            "0" | "false" | "no" | "off" | "" => Some(false),
            _ => None,
        },
        serde_json::Value::Number(n) => n.as_f64().map(|f| f != 0.0),
        _ => None,
    }
}
fn py_str(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Bool(b) => {
            if *b {
                "True".into()
            } else {
                "False".into()
            }
        }
        serde_json::Value::Null => "".into(),
        serde_json::Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

pub fn save(c: &Config) -> Result<(), String> {
    let target = path()?;
    std::fs::create_dir_all(target.parent().unwrap())
        .map_err(|e| format!("创建配置目录失败: {e}"))?;
    let value = serde_json::json!({
        "u": c.u,
        "p": c.p,
        "gw": c.gw,
        "t_val": c.t_val,
        "t_on": c.t_on,
        "d_url": c.d_url,
        "d_on": c.d_on,
        "d_gap": c.d_gap,
        "d_timeout": c.d_timeout,
        "d_double": c.d_double,
        "auto": c.auto,
        "sniffed": c.sniffed,
        "ssid": c.ssid,
        "mac": c.mac,
    });
    let mut s = serde_json::to_string(&value).map_err(|e| e.to_string())?;
    if !s.is_ascii() {
        let mut out = String::with_capacity(s.len());
        for u in s.encode_utf16() {
            if u < 128 {
                out.push(u as u8 as char);
            } else {
                use std::fmt::Write;
                let _ = write!(out, "\\u{u:04x}");
            }
        }
        s = out;
    }
    std::fs::write(&target, s).map_err(|e| format!("保存配置失败: {e}"))
}

impl Default for Config {
    fn default() -> Self {
        // Matches main.py setup_ui defaults before load_config().
        Self {
            u: String::new(),
            p: String::new(),
            gw: "http://10.224.1.2".into(),
            t_val: "30".into(),
            t_on: true,
            d_url: "http://www.baidu.com".into(),
            d_on: true,
            d_gap: "5".into(),
            d_timeout: "3".into(),
            d_double: true,
            auto: false,
            sniffed: Params::default(),
            ssid: String::new(),
            mac: String::new(),
        }
    }
}
