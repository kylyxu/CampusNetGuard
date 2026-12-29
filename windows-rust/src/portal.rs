use crate::http::{self, Session};
use crate::{adapter, config::Params, direct_probe};
use form_urlencoded::Serializer;
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::Instant;

const DEFAULT_AC: &str = "TSXY-HX-18007";
const DEFAULT_NAS: &str = "10.191.0.1";
const REDIRECT_URL: &str = "http://www.msftconnecttest.com/redirect";
const SNIFF_URL: &str = "http://1.1.1.1/";

// 与 Python NetworkCore 对应，线程间共享 session、last_token 和 custom_params。
pub struct CoreShared {
    pub last_token: String,
    pub custom_params: Params,
}

#[derive(Clone)]
pub struct Client {
    session: Arc<Session>,
    pub shared: Arc<Mutex<CoreShared>>,
}

impl Client {
    pub fn new_shared() -> Arc<Mutex<CoreShared>> {
        Arc::new(Mutex::new(CoreShared {
            last_token: "未获取".into(),
            custom_params: Params::default(),
        }))
    }

    pub fn with_shared(shared: Arc<Mutex<CoreShared>>, session: Arc<Session>) -> Self {
        Self { session, shared }
    }

    pub fn check(
        &self,
        target_url: &str,
        timeout_secs: f64,
        target_gw: &str,
        log: &mut impl FnMut(&str),
    ) -> (bool, String) {
        let ms = if timeout_secs.is_finite() && timeout_secs > 0.0 {
            (timeout_secs * 1000.0).round().clamp(1.0, i32::MAX as f64) as i32
        } else if timeout_secs.is_finite() && timeout_secs >= 0.0 {
            // requests timeout=0 会被 urllib3 拒绝为 ValueError，走通用异常分支
            log("[失败] 检测错误: Timeout value connect was Timeout(connect=0.0, read=0.0), but it must be an int, float or None.");
            return (false, "检测错误".into());
        } else {
            3000
        };
        if let Some(fake_ip) = direct_probe::clash_fake_ip(target_url) {
            log(&format!(
                "[检测] 路由: 发现 Clash/Mihomo TUN fake-IP {fake_ip}，本次检测绕过 TUN"
            ));
            let local_ip = match adapter::local_ip(target_gw) {
                Ok(ip) => ip,
                Err(error) => {
                    log(&format!("[检测] 获取校园网本地IP失败: {error}"));
                    return (false, "ConnectionError".into());
                }
            };
            log(&format!(
                "[检测] 直连探测: HEAD {target_url} | 绑定校园网IP={local_ip} | 真实DNS=223.5.5.5/119.29.29.29 | 超时={ms}ms"
            ));
            let started = Instant::now();
            match direct_probe::probe(target_url, &local_ip, ms.max(1) as u64) {
                Ok(response) => {
                    let headers = response
                        .headers
                        .replace(['\r', '\n'], " | ")
                        .chars()
                        .take(600)
                        .collect::<String>();
                    log(&format!(
                        "[检测] 直连结果: {} | HTTP状态={} | 本地IP={local_ip} | 远端IP={} | 耗时={}ms | 响应头={headers}",
                        response.reason,
                        response
                            .status
                            .map_or_else(|| "TCP".to_string(), |status| status.to_string()),
                        response.remote_ip,
                        started.elapsed().as_millis()
                    ));
                    if response.online {
                        return (true, response.reason);
                    }
                    return (false, response.reason);
                }
                Err(error) => {
                    log(&format!(
                        "[检测] 直连失败: {error} | 本地IP={local_ip} | 耗时={}ms",
                        started.elapsed().as_millis()
                    ));
                    return (false, "ConnectionError".into());
                }
            }
        }
        let session = match Session::with_timeout(ms) {
            Ok(s) => s,
            Err(e) => {
                log(&format!("[失败] 检测错误: {e}"));
                return (false, e);
            }
        };
        let route = if http::proxy_for_url(target_url).is_some() {
            "代理"
        } else {
            "直连"
        };
        log(&format!(
            "[检测] 开始: HEAD {target_url} | 超时={ms}ms | 路由={route}"
        ));
        let started = Instant::now();
        match session.head(target_url) {
            Ok(info) if info.status < 400 => {
                let status = info.status;
                log(&format!(
                    "[检测] 结果: 在线 | HTTP {status} | Location={} | Content-Type={} | 耗时={}ms",
                    info.location.as_deref().unwrap_or("无"),
                    info.content_type.as_deref().unwrap_or("无"),
                    started.elapsed().as_millis()
                ));
                (true, format!("HTTP {status}"))
            }
            Ok(info) => {
                let status = info.status;
                log(&format!("[失败] 连接异常 (HTTP {status})"));
                log(&format!(
                    "[检测] 结果: 离线 | HTTP {status} | Location={} | Content-Type={} | 耗时={}ms",
                    info.location.as_deref().unwrap_or("无"),
                    info.content_type.as_deref().unwrap_or("无"),
                    started.elapsed().as_millis()
                ));
                (false, format!("HTTP {status}"))
            }
            Err(e) => {
                log(&format!(
                    "[检测] 请求失败: {e} | 耗时={}ms",
                    started.elapsed().as_millis()
                ));
                if e.contains("超时") || e.contains("Timeout") {
                    log(&format!("[失败] 连接超时: {target_url}"));
                    (false, "Timeout".into())
                } else if e.contains("无法解析")
                    || e.contains("无法连接")
                    || e.contains("HTTP连接错误")
                {
                    log("[失败] 连接被拒绝/无法解析");
                    (false, "ConnectionError".into())
                } else {
                    log(&format!("[失败] 检测错误: {e}"));
                    (false, e)
                }
            }
        }
    }

    pub fn sniff(&self) -> Result<String, String> {
        let fresh = Session::new().map_err(|e| format!("嗅探失败: {e}"))?;
        match fresh.redirected(SNIFF_URL) {
            Ok(url) => {
                if url.contains("wlanacname") || url.contains("nasip") {
                    let params = extract_params(&url);
                    let ac = params.wlanacname.clone();
                    self.shared.lock().unwrap().custom_params = params;
                    Ok(format!("成功获取: {ac}"))
                } else {
                    Err("未检测到特定重定向".into())
                }
            }
            Err(e) => Err(format!("嗅探失败: {e}")),
        }
    }

    pub fn login(
        &self,
        user: &str,
        pwd: &str,
        ip: &str,
        mac: &str,
        base_url: &str,
        log: &mut impl FnMut(&str),
    ) -> Result<String, String> {
        let (ac, nas, ssid) = {
            let p = self.shared.lock().unwrap().custom_params.clone();
            (
                if p.wlanacname.is_empty() {
                    DEFAULT_AC.into()
                } else {
                    p.wlanacname
                },
                if p.nasip.is_empty() {
                    DEFAULT_NAS.into()
                } else {
                    p.nasip
                },
                p.ssid,
            )
        };
        let qs = format!("wlanuserip={ip}&wlanacname={ac}&ssid={ssid}&nasip={nas}&mac={mac}&t=wireless-v2-plain&url={REDIRECT_URL}");
        let body = Serializer::new(String::new())
            .append_pair("userId", user)
            .append_pair("password", pwd)
            .append_pair("service", "internet")
            .append_pair("queryString", &qs)
            .append_pair("passwordEncrypt", "false")
            .finish();

        let login_url = format!("{base_url}/eportal/InterFace.do?method=login");
        log(&format!("[请求] 发送认证 -> IP:{ip} MAC:{mac}"));

        let (_status, bytes) = self
            .session
            .post_raw(&login_url, &body, "", true)
            .map_err(|e| format!("网络错误: {e}"))?;
        let text = http::decode_login(bytes);
        let res: Value = serde_json::from_str(&text).map_err(|e| format!("网络错误: {e}"))?;
        let msg = json_str_display(res.get("message"));
        log(&format!("[响应] 服务器消息: {msg}"));

        let token = match res.get("userIndex") {
            Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
            Some(v) if truthy_json(v) => Some(
                v.as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| v.to_string()),
            ),
            _ => None,
        };
        match token {
            Some(t) => {
                self.shared.lock().unwrap().last_token = t.clone();
                let switch_url = format!("{base_url}/eportal/InterFace.do?method=switchService");
                let switch_headers =
                    format!("Referer: {base_url}/eportal/success.jsp\r\nOrigin: {base_url}\r\n");
                let switch_body = Serializer::new(String::new())
                    .append_pair("userIndex", &t)
                    .append_pair("serviceName", "internet")
                    .finish();
                // Python 只捕获请求异常，不检查 switchService 的 HTTP 状态码。
                self.session
                    .post_raw(&switch_url, &switch_body, &switch_headers, true)
                    .map_err(|e| format!("网络错误: {e}"))?;
                Ok(t)
            }
            None => Err(format!("失败: {}", json_opt_str(res.get("message")))),
        }
    }
}

fn truthy_json(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn json_str_display(v: Option<&Value>) -> String {
    match v {
        None => "无消息".into(),
        Some(Value::Null) => "None".into(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => {
            if *b {
                "True".into()
            } else {
                "False".into()
            }
        }
        Some(other) => other.to_string(),
    }
}

fn json_opt_str(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => "None".into(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => {
            if *b {
                "True".into()
            } else {
                "False".into()
            }
        }
        Some(other) => other.to_string(),
    }
}

fn extract_params(url: &str) -> Params {
    let mut p = Params::default();
    let Some((_, rest)) = url.split_once('?') else {
        return p;
    };
    let query = rest.split('#').next().unwrap_or(rest);
    for (k, v) in form_urlencoded::parse(query.as_bytes()) {
        match k.as_ref() {
            "wlanacname" if p.wlanacname.is_empty() => p.wlanacname = v.into_owned(),
            "nasip" if p.nasip.is_empty() => p.nasip = v.into_owned(),
            "ssid" if p.ssid.is_empty() => p.ssid = v.into_owned(),
            _ => {}
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_params_from_redirect() {
        let url = "http://1.1.1.1/?wlanacname=AC%201&nasip=10.0.0.1&ssid=Campus%2BWiFi&x=1";
        let p = extract_params(url);
        assert_eq!(p.wlanacname, "AC 1");
        assert_eq!(p.nasip, "10.0.0.1");
        assert_eq!(p.ssid, "Campus+WiFi");
    }
}
