use crate::{
    adapter,
    config::{self, Config},
    http::Session,
    portal, theme,
    tray::{self, Tray},
    worker,
    worker::{LiveSettings, UiEvent, Worker},
};
use std::{
    cell::RefCell,
    os::windows::ffi::OsStrExt,
    ptr::null_mut,
    sync::{atomic::Ordering, Arc},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        System::{LibraryLoader::GetModuleHandleW, Registry::*, SystemInformation::GetLocalTime},
        UI::{
            Controls::{EM_REPLACESEL, EM_SCROLLCARET, EM_SETSEL},
            Shell::IsUserAnAdmin,
            WindowsAndMessaging::*,
        },
    },
};

const START: i32 = 205;
const LOG: i32 = 122;

struct App {
    hwnd: HWND,
    tray: Tray,
    worker: Worker,
    running: bool,
}
thread_local! {static APP: RefCell<Option<App>>=const {RefCell::new(None)};}

pub fn run() {
    unsafe {
        let result = DialogBoxParamW(
            GetModuleHandleW(null_mut()),
            100 as *const u16,
            null_mut(),
            Some(dialog),
            0,
        );
        if result == -1 {
            MessageBoxW(
                null_mut(),
                w!("无法创建主窗口"),
                w!("校园网守护"),
                MB_ICONERROR,
            );
        }
        APP.with(|slot| {
            if let Some(app) = slot.borrow_mut().take() {
                app.worker.set_running_flag(false);
            }
        });
        theme::release();
    }
}

unsafe extern "system" fn dialog(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == WM_INITDIALOG {
        theme::install(hwnd);
        let app = App::new(hwnd);
        APP.with(|slot| *slot.borrow_mut() = Some(app));
        SendMessageW(hwnd, WM_NEXTDLGCTL, GetDlgItem(hwnd, 103) as usize, 1);
        return 0;
    }
    if let Some(result) = theme::message(hwnd, msg, wp, lp) {
        return result;
    }
    APP.with(|slot| {
        let Ok(mut state) = slot.try_borrow_mut() else {
            return 0;
        };
        let Some(app) = state.as_mut() else {
            return 0;
        };
        match msg {
            WM_CLOSE => app.tray.hide(),
            WM_COMMAND => {
                let notify_code = (wp >> 16) as u32;
                if (notify_code == 0 || notify_code == 0x0300 || notify_code == 0x0100)
                    && wp & 0xffff != 114
                {
                    app.sync_settings();
                }
                if notify_code == 0 {
                    app.command(wp & 0xffff);
                }
            }
            worker::READY => app.drain(),
            tray::NOTIFY => match lp as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => app.tray.show(),
                WM_RBUTTONUP | WM_CONTEXTMENU => app.tray.menu(),
                _ => return 0,
            },
            _ if msg == app.tray.restarted && msg != 0 => app.tray.restore(),
            _ => return 0,
        }
        1
    })
}

impl App {
    fn new(hwnd: HWND) -> Self {
        let (c, loaded_ok) = config::load();
        let session = Arc::new(Session::new().expect("WinHttpOpen"));
        let shared = portal::Client::new_shared();
        shared.lock().unwrap().custom_params = c.sniffed.clone();
        let worker = Worker::new(hwnd, shared, session);
        let mut tray = Tray::new(hwnd);
        tray.set_color("gray");
        let app = Self {
            hwnd,
            tray,
            worker,
            running: false,
        };

        app.set(101, &c.gw);
        app.set(102, &c.ssid);
        app.set(103, &c.u);
        app.set(104, &c.p);
        // Python 原版从不把 ip 写入 config，加载时 ent_ip 留空
        app.set(105, "");
        app.set(106, &c.mac);
        app.set(107, &c.t_val);
        app.set(108, &c.d_gap);
        app.set(109, &c.d_timeout);
        app.set(110, &c.d_url);
        app.check(111, c.t_on);
        app.check(112, c.d_double);
        app.check(113, c.d_on);
        app.check(114, c.auto);
        app.set(121, "未获取");
        app.show_params(
            &c.sniffed.wlanacname,
            !c.sniffed.wlanacname.is_empty() || !c.sniffed.nasip.is_empty(),
        );
        if loaded_ok {
            app.log("[系统] 配置已加载");
        }
        app.sync_settings();
        app
    }

    fn set(&self, id: i32, text: &str) {
        unsafe {
            let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
            SetDlgItemTextW(self.hwnd, id, wide.as_ptr());
        }
    }
    fn text(&self, id: i32) -> String {
        unsafe {
            let ctrl = GetDlgItem(self.hwnd, id);
            let n = GetWindowTextLengthW(ctrl) + 1;
            let mut buf = vec![0; (n + 1) as usize];
            let count = GetWindowTextW(ctrl, buf.as_mut_ptr(), n);
            String::from_utf16_lossy(&buf[..count.max(0) as usize])
        }
    }
    fn check(&self, id: i32, checked: bool) {
        theme::set_checked(id, checked);
        unsafe {
            windows_sys::Win32::Graphics::Gdi::InvalidateRect(
                GetDlgItem(self.hwnd, id),
                null_mut(),
                0,
            )
        };
    }

    fn checked(&self, id: i32) -> bool {
        theme::is_checked(id)
    }

    fn show_params(&self, ac: &str, has: bool) {
        if has {
            self.set(120, &format!("当前参数: 已手动适配 ({ac})"));
        } else {
            self.set(120, "当前参数: 默认配置");
        }
    }

    fn sync_settings(&self) {
        *self.worker.settings.write().unwrap() = LiveSettings {
            ip: self.text(105),
            mac: self.text(106),
            gw: self.text(101),
            u: self.text(103),
            p: self.text(104),
            t_val: self.text(107),
            d_gap: self.text(108),
            d_timeout: self.text(109),
            d_url: self.text(110),
            ssid: self.text(102),
            t_on: self.checked(111),
            d_double: self.checked(112),
            d_on: self.checked(113),
        };
    }

    fn save(&self) {
        self.sync_settings();
        let s = self.worker.settings.read().unwrap();
        let params = self.worker.params();
        let c = Config {
            u: s.u.clone(),
            p: s.p.clone(),
            gw: s.gw.clone(),
            t_val: s.t_val.clone(),
            t_on: s.t_on,
            d_url: s.d_url.clone(),
            d_on: s.d_on,
            d_gap: s.d_gap.clone(),
            d_timeout: s.d_timeout.clone(),
            d_double: s.d_double,
            auto: self.checked(114),
            sniffed: params,
            ssid: s.ssid.clone(),
            mac: s.mac.clone(),
        };
        if let Err(e) = config::save(&c) {
            self.log(&e);
        }
    }

    fn log(&self, message: &str) {
        unsafe {
            let mut t = SYSTEMTIME::default();
            GetLocalTime(&mut t);
            let edit = GetDlgItem(self.hwnd, LOG);
            let separator = if GetWindowTextLengthW(edit) == 0 {
                ""
            } else {
                "\r\n"
            };
            let msg = message.replace(['\r', '\n'], " ");
            let line = format!(
                "{separator}[{:02}:{:02}:{:02}] {msg}",
                t.wHour, t.wMinute, t.wSecond
            );

            let text: Vec<u16> = line.encode_utf16().chain([0]).collect();
            let end = GetWindowTextLengthW(edit);
            SendMessageW(edit, EM_SETSEL, end as usize, end as isize);
            SendMessageW(edit, EM_REPLACESEL, 1, text.as_ptr() as isize);
            // Keep only the newest 50 lines. Detailed diagnostics remain in
            // the rotating guard.log file.
            const MAX_LOG_LINES: usize = 50;
            let total_chars = GetWindowTextLengthW(edit).max(0) as usize;
            let mut text = vec![0u16; total_chars + 1];
            let copied = GetWindowTextW(edit, text.as_mut_ptr(), text.len() as i32).max(0) as usize;
            let remove_chars = log_chars_to_remove(&text[..copied], MAX_LOG_LINES);
            if remove_chars > 0 {
                let empty = [0u16];
                SendMessageW(edit, EM_SETSEL, 0, remove_chars as isize);
                SendMessageW(edit, EM_REPLACESEL, 0, empty.as_ptr() as isize);
            }
            // The log is a read-only edit control. Keep its caret and scroll
            // position pinned to the newest line after every append or trim.
            let end = GetWindowTextLengthW(edit).max(0);
            SendMessageW(edit, EM_SETSEL, end as usize, end as isize);
            SendMessageW(edit, WM_VSCROLL, SB_BOTTOM as usize, 0);
            SendMessageW(edit, EM_SCROLLCARET, 0, 0);
        }
    }

    fn drain(&mut self) {
        for ev in self.worker.take_events() {
            match ev {
                UiEvent::Log(msg) => self.log(&msg),
                UiEvent::Icon(color) => self.tray.set_color(color),
                UiEvent::Token(token) => self.set(121, &token),
                UiEvent::ParamsText(text) => {
                    let has = !text.contains("获取失败") && !text.contains("默认");
                    let ac = self.worker.params().wlanacname;
                    self.show_params(&ac, has);
                }
                UiEvent::SaveConfig => self.save(),
                UiEvent::IpUpdated(ip) => {
                    self.set(105, &ip);
                    self.save();
                }
            }
        }
    }

    fn fetch_ip(&mut self) {
        let gw = self.text(101);
        match adapter::local_ip(&gw) {
            Ok(ip) => {
                self.set(105, &ip);
                self.log(&format!("[IP] 获取成功: {ip}"));
                self.save();
            }
            Err(e) => {
                self.log(&format!("[警告] {e}"));
                self.log("[IP] 获取失败，请检查网络连接");
            }
        }
    }

    fn fetch_mac(&mut self) {
        match adapter::local_mac() {
            Ok(mac) => {
                self.set(106, &mac);
                self.log(&format!("[MAC] 获取成功: {mac}"));
                self.save();
            }
            Err(e) => {
                self.log(&format!("[警告] {e}"));
                self.log("[MAC] 获取失败");
            }
        }
    }

    fn warn(&self, title: &str, msg: &str) {
        unsafe {
            MessageBoxW(
                self.hwnd,
                wide_ptr(msg),
                wide_ptr(title),
                MB_ICONWARNING | MB_OK,
            );
        }
    }

    fn command(&mut self, id: usize) {
        match id {
            tray::SHOW => self.tray.show(),
            tray::QUIT => {
                self.worker.set_running_flag(false);
                unsafe {
                    EndDialog(self.hwnd, 0);
                }
            }
            2 => self.tray.hide(),
            111..=113 => {
                let next = !self.checked(id as i32);
                self.check(id as i32, next);
                self.sync_settings();
            }
            114 => {
                self.check(114, !self.checked(114));
                self.set_autostart();
            }
            201 => {
                self.worker.sniff();
            }
            202 => self.fetch_ip(),
            203 => self.fetch_mac(),
            204 => {
                self.sync_settings();
                self.worker.manual();
            }
            205 => self.toggle_run(),
            _ => {}
        }
    }

    fn toggle_run(&mut self) {
        if self.running {
            self.running = false;
            self.worker.set_running_flag(false);
            self.set(START, "启动守护");
            self.log("[系统] 服务已终止");
            self.tray.set_color("gray");
            return;
        }
        let u = self.text(103);
        if u.is_empty() {
            self.warn("提示", "账号不能为空");
            return;
        }
        if self.text(105).is_empty() {
            self.fetch_ip();
            if self.text(105).is_empty() {
                self.warn("提示", "请先获取本机IP");
                return;
            }
        }
        self.save();
        self.sync_settings();
        self.running = true;
        self.worker.running.store(true, Ordering::Release);
        self.set(START, "停止守护");
        self.worker.start_monitor();
        self.log("[系统] 守护启动，锁定当前IP监测...");
        self.tray.set_color("green");
    }

    fn set_autostart(&mut self) {
        let enable = self.checked(114);
        if unsafe { IsUserAnAdmin() } == 0 {
            self.check(114, false);
            self.warn("权限", "修改自启需要管理员权限");
            return;
        }
        if autostart(enable).is_ok() {
            self.save();
        }
    }
}

fn log_chars_to_remove(text: &[u16], max_lines: usize) -> usize {
    let newline_count = text.iter().filter(|&&ch| ch == b'\n' as u16).count();
    let line_count = if text.is_empty() {
        0
    } else {
        newline_count + 1
    };
    if line_count <= max_lines {
        return 0;
    }

    let remove_lines = line_count - max_lines;
    let mut seen = 0;
    for (index, ch) in text.iter().enumerate() {
        if *ch == b'\n' as u16 {
            seen += 1;
            if seen == remove_lines {
                return index + 1;
            }
        }
    }
    0
}

fn wide_ptr(s: &str) -> *const u16 {
    let v: Vec<u16> = s.encode_utf16().chain([0]).collect();
    Box::leak(v.into_boxed_slice()).as_ptr()
}

fn autostart(enable: bool) -> std::io::Result<()> {
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    let name = w!("CampusNetGuard");
    let status = if enable {
        let exe = std::env::current_exe()?;
        let quoted: Vec<u16> = std::iter::once(34)
            .chain(exe.as_os_str().encode_wide())
            .chain([34, 0])
            .collect();
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key,
                name,
                REG_SZ,
                quoted.as_ptr().cast(),
                (quoted.len() * 2) as u32,
            )
        }
    } else {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, name) }
    };
    if status == ERROR_SUCCESS || (!enable && status == ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(std::io::Error::from_raw_os_error(status as i32))
    }
}

#[cfg(test)]
mod tests {
    use super::log_chars_to_remove;

    #[test]
    fn live_log_is_trimmed_to_fifty_lines() {
        let lines = (0..51)
            .map(|index| format!("line {index}"))
            .collect::<Vec<_>>()
            .join("\r\n");
        let wide = lines.encode_utf16().collect::<Vec<_>>();
        let remove = log_chars_to_remove(&wide, 50);
        let remaining = String::from_utf16_lossy(&wide[remove..]);
        assert!(remaining.starts_with("line 1\r\n"));
        assert_eq!(remaining.lines().count(), 50);
        assert_eq!(
            log_chars_to_remove(&remaining.encode_utf16().collect::<Vec<_>>(), 50),
            0
        );
    }
}
