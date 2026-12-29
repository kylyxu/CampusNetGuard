use crate::{adapter, config::Params, guard, http::Session, portal};
use std::ffi::c_void;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{channel, Receiver, Sender},
    Arc, Mutex, OnceLock, RwLock,
};
use std::thread;
use windows_sys::Win32::{
    Foundation::SYSTEMTIME,
    System::SystemInformation::GetLocalTime,
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};

pub const READY: u32 = WM_APP + 2;
type HwndHandle = *mut c_void;
static LOG_FILE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn should_show_in_ui(message: &str) -> bool {
    const IMPORTANT_PREFIXES: [&str; 9] = [
        "[暂停]",
        "[错误]",
        "[警告] 触发重连:",
        "[成功]",
        "[失败] 断网检测",
        "[失败] 定时续命",
        "[重试]",
        "[修正]",
        "[自动修复]",
    ];
    IMPORTANT_PREFIXES
        .iter()
        .any(|prefix| message.starts_with(prefix))
}

fn diagnostic_log_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("xiaoyuanwang").join("guard.log"))
}

fn write_diagnostic_log(message: &str) {
    let Some(path) = diagnostic_log_path() else {
        return;
    };
    let lock = LOG_FILE_LOCK.get_or_init(|| Mutex::new(()));
    let _guard = lock.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(parent) = path.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    if std::fs::metadata(&path).is_ok_and(|metadata| metadata.len() > 1024 * 1024) {
        let backup = path.with_extension("log.1");
        let _ = std::fs::remove_file(&backup);
        let _ = std::fs::rename(&path, backup);
    }
    let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) else {
        return;
    };
    let mut time = SYSTEMTIME::default();
    unsafe {
        GetLocalTime(&mut time);
    }
    let _ = writeln!(
        file,
        "[{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}] {message}",
        time.wYear,
        time.wMonth,
        time.wDay,
        time.wHour,
        time.wMinute,
        time.wSecond,
        time.wMilliseconds
    );
}

#[derive(Clone, Default)]
pub struct LiveSettings {
    pub ip: String,
    pub mac: String,
    pub gw: String,
    pub u: String,
    pub p: String,
    pub t_val: String,
    pub d_gap: String,
    pub d_timeout: String,
    pub d_url: String,
    pub ssid: String,
    pub t_on: bool,
    pub d_double: bool,
    pub d_on: bool,
}

struct ArcReader(Arc<RwLock<LiveSettings>>);
impl guard::LiveSettings for ArcReader {
    fn d_timeout(&self) -> String {
        self.0.read().unwrap().d_timeout.clone()
    }
    fn ssid(&self) -> String {
        self.0.read().unwrap().ssid.clone()
    }
    fn d_on(&self) -> bool {
        self.0.read().unwrap().d_on
    }
    fn d_url(&self) -> String {
        self.0.read().unwrap().d_url.clone()
    }
    fn t_on(&self) -> bool {
        self.0.read().unwrap().t_on
    }
    fn t_val(&self) -> String {
        self.0.read().unwrap().t_val.clone()
    }
    fn d_double(&self) -> bool {
        self.0.read().unwrap().d_double
    }
    fn u(&self) -> String {
        self.0.read().unwrap().u.clone()
    }
    fn p(&self) -> String {
        self.0.read().unwrap().p.clone()
    }
    fn d_gap(&self) -> String {
        self.0.read().unwrap().d_gap.clone()
    }
}

pub enum UiEvent {
    Log(String),
    Icon(&'static str),
    Token(String),
    ParamsText(String),
    SaveConfig,
    IpUpdated(String),
}

pub struct Worker {
    hwnd: usize,
    tx: Sender<UiEvent>,
    rx: Receiver<UiEvent>,
    pub session: Arc<Session>,
    pub shared: Arc<Mutex<portal::CoreShared>>,
    pub settings: Arc<RwLock<LiveSettings>>,
    pub running: Arc<AtomicBool>,
    pub stop: Arc<AtomicBool>,
}
unsafe impl Send for Worker {}
unsafe impl Sync for Worker {}

impl Worker {
    pub fn new(
        hwnd: HwndHandle,
        shared: Arc<Mutex<portal::CoreShared>>,
        session: Arc<Session>,
    ) -> Self {
        let (tx, rx) = channel();
        Self {
            hwnd: hwnd as usize,
            tx,
            rx,
            session,
            shared,
            settings: Arc::new(RwLock::new(LiveSettings::default())),
            running: Arc::new(AtomicBool::new(false)),
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn set_running_flag(&self, value: bool) {
        self.running.store(value, Ordering::Release);
        if !value {
            self.stop.store(true, Ordering::Release);
        }
    }

    pub fn sniff(&self) {
        let tx = self.tx.clone();
        let hwnd_usize = self.hwnd;
        let client = portal::Client::with_shared(self.shared.clone(), self.session.clone());
        thread::spawn(move || {
            let hwnd = hwnd_usize as *mut c_void;
            let send = |ev: UiEvent| {
                let _ = tx.send(ev);
                unsafe {
                    PostMessageW(hwnd, READY, 0, 0);
                }
            };
            send(UiEvent::Log("[识别] 开始手动识别参数...".into()));
            send(UiEvent::Icon("yellow"));
            match client.sniff() {
                Ok(msg) => {
                    send(UiEvent::Log(format!("[成功] {msg}")));
                    let ac = client
                        .shared
                        .lock()
                        .unwrap()
                        .custom_params
                        .wlanacname
                        .clone();
                    send(UiEvent::ParamsText(format!("当前参数: 已手动适配 ({ac})")));
                    send(UiEvent::SaveConfig);
                    send(UiEvent::Icon("gray"));
                }
                Err(e) => {
                    send(UiEvent::Log(format!("[警告] {e}")));
                    send(UiEvent::ParamsText("获取失败 (未检测到重定向)".into()));
                    send(UiEvent::Icon("gray"));
                }
            }
        });
    }

    pub fn manual(&self) {
        let s = self.settings.read().unwrap().clone();
        let tx = self.tx.clone();
        let hwnd_usize = self.hwnd;
        let client = portal::Client::with_shared(self.shared.clone(), self.session.clone());
        thread::spawn(move || {
            let hwnd = hwnd_usize as *mut c_void;
            let send = |ev: UiEvent| {
                let _ = tx.send(ev);
                unsafe {
                    PostMessageW(hwnd, READY, 0, 0);
                }
            };
            send(UiEvent::Log("[系统] 手动认证中...".into()));
            send(UiEvent::Icon("yellow"));
            let ip = match adapter::local_ip(&s.gw) {
                Ok(ip) => {
                    send(UiEvent::Log(format!("[IP] 手动认证前已更新: {ip}")));
                    send(UiEvent::IpUpdated(ip.clone()));
                    ip
                }
                Err(error) => {
                    send(UiEvent::Log(format!(
                        "[警告] 手动认证前刷新IP失败: {error}"
                    )));
                    if s.ip.trim().is_empty() {
                        send(UiEvent::Log(
                            "[失败] 无法获取当前校园网IP，已停止手动认证".into(),
                        ));
                        send(UiEvent::Icon("red"));
                        return;
                    }
                    send(UiEvent::Log(format!(
                        "[警告] 将使用界面中已有IP继续手动认证: {}",
                        s.ip
                    )));
                    s.ip.clone()
                }
            };
            let mut sink = |m: &str| {
                write_diagnostic_log(m);
                if should_show_in_ui(m) {
                    send(UiEvent::Log(m.to_string()));
                }
            };
            match client.login(&s.u, &s.p, &ip, &s.mac, &s.gw, &mut sink) {
                Ok(_) => {
                    let token = client.shared.lock().unwrap().last_token.clone();
                    send(UiEvent::Log("[成功] 手动认证完成".into()));
                    send(UiEvent::Token(token));
                    send(UiEvent::Icon("green"));
                }
                Err(m) => {
                    send(UiEvent::Log(format!("[失败] 认证失败: {m}")));
                    send(UiEvent::Icon("red"));
                }
            }
        });
    }

    pub fn start_monitor(&self) {
        self.stop.store(false, Ordering::Release);
        let stop = self.stop.clone();
        let s = self.settings.read().unwrap().clone();
        let live = self.settings.clone();
        let tx = self.tx.clone();
        let hwnd_usize = self.hwnd;
        let client = portal::Client::with_shared(self.shared.clone(), self.session.clone());
        thread::spawn(move || {
            let hwnd = hwnd_usize as *mut c_void;
            guard::monitor_loop(
                &ArcReader(live),
                &s.ip,
                &s.mac,
                &s.gw,
                &stop,
                &client,
                &mut |m: &str| {
                    write_diagnostic_log(m);
                    if should_show_in_ui(m) {
                        let _ = tx.send(UiEvent::Log(m.to_string()));
                        unsafe {
                            PostMessageW(hwnd, READY, 0, 0);
                        }
                    }
                },
                &mut |_label: &str, color: &str| {
                    // 图标状态字符串在闭包外转换为静态串
                    let c: &'static str = match color {
                        "green" => "green",
                        "red" => "red",
                        "yellow" => "yellow",
                        _ => "gray",
                    };
                    let _ = tx.send(UiEvent::Icon(c));
                    unsafe {
                        PostMessageW(hwnd, READY, 0, 0);
                    }
                },
                &mut |ip: &str| {
                    let _ = tx.send(UiEvent::IpUpdated(ip.to_string()));
                    unsafe {
                        PostMessageW(hwnd, READY, 0, 0);
                    }
                },
            );
        });
    }

    pub fn take_events(&self) -> Vec<UiEvent> {
        self.rx.try_iter().collect()
    }

    pub fn params(&self) -> Params {
        self.shared.lock().unwrap().custom_params.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::should_show_in_ui;

    #[test]
    fn ui_log_keeps_only_important_events() {
        assert!(should_show_in_ui("[警告] 触发重连: 断网检测"));
        assert!(should_show_in_ui("[成功] 断网检测成功"));
        assert!(should_show_in_ui("[失败] 断网检测失败: timeout"));
        assert!(!should_show_in_ui("[检测] 直连探测: HEAD"));
        assert!(!should_show_in_ui("[守护 #8] 本轮参数"));
        assert!(!should_show_in_ui("[WiFi] 匹配"));
        assert!(!should_show_in_ui("[请求] 发送认证"));
        assert!(!should_show_in_ui("[登录] 响应"));
    }
}
