use std::ptr::{null, null_mut};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
};

pub const NOTIFY: u32 = WM_APP + 1;
pub const SHOW: usize = 301;
pub const QUIT: usize = 302;

#[derive(Clone, Copy, PartialEq)]
pub enum Status {
    Idle,
    Busy,
    Online,
    Failed,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Self::Idle => "已停止",
            Self::Busy => "处理中…",
            Self::Online => "已连接",
            Self::Failed => "连接失败",
        }
    }
    pub fn color_name(self) -> &'static str {
        match self {
            Self::Idle => "gray",
            Self::Busy => "yellow",
            Self::Online => "green",
            Self::Failed => "red",
        }
    }
}

pub struct Tray {
    data: NOTIFYICONDATAW,
    pub status: Status,
    pub restarted: u32,
    installed: bool,
}

impl Tray {
    pub fn new(hwnd: HWND) -> Self {
        let mut tray = Self {
            data: NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
                uCallbackMessage: NOTIFY,
                ..Default::default()
            },
            status: Status::Idle,
            restarted: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
            installed: false,
        };
        tray.set(Status::Idle);
        tray
    }

    pub fn restore(&mut self) {
        self.installed = unsafe { Shell_NotifyIconW(NIM_ADD, &self.data) != 0 };
    }

    pub fn set_color(&mut self, color_name: &str) {
        let status = match color_name {
            "green" => Status::Online,
            "red" => Status::Failed,
            "yellow" => Status::Busy,
            _ => Status::Idle,
        };
        self.set(status);
        unsafe {
            let text: Vec<_> = status.label().encode_utf16().chain([0]).collect();
            SetDlgItemTextW(self.data.hWnd, 123, text.as_ptr());
        }
    }

    pub fn set(&mut self, status: Status) {
        if self.status == status && self.installed {
            return;
        }
        self.status = status;
        let color = match status.color_name() {
            // CreateIcon expects a top-down 32-bit BGRA buffer. On little-endian
            // Windows, 0xAARRGGBB therefore produces bytes BB GG RR AA.
            "green" => 0xff4caf50,
            "red" => 0xfff44336,
            "yellow" => 0xffffc107,
            _ => 0xff9e9e9e,
        };
        let mut pixels = [0u32; 64 * 64];
        let mut mask = [255u8; (64 * 64) / 8];
        for y in 0..64i32 {
            for x in 0..64i32 {
                let dx = x - 31;
                let dy = y - 31;
                let idx = (y * 64 + x) as usize;
                // 与 Python PIL ellipse((4,4,60,60)) 外径一致
                if dx * dx + dy * dy <= 29 * 29 {
                    pixels[idx] = color;
                    mask[idx / 8] &= !(128 >> (idx % 8));
                }
            }
        }
        let tip = format!("校园网守护 · {}", status.label());
        for (out, ch) in self
            .data
            .szTip
            .iter_mut()
            .zip(tip.encode_utf16().chain([0]))
        {
            *out = ch;
        }
        unsafe {
            let icon = CreateIcon(
                null_mut(),
                64,
                64,
                1,
                32,
                mask.as_ptr(),
                pixels.as_ptr().cast(),
            );
            if icon.is_null() {
                return;
            }
            let old = std::mem::replace(&mut self.data.hIcon, icon);
            for size in [ICON_SMALL, ICON_BIG] {
                SendMessageW(self.data.hWnd, WM_SETICON, size as usize, icon as isize);
            }
            if !self.installed || Shell_NotifyIconW(NIM_MODIFY, &self.data) == 0 {
                self.restore();
            }
            if !old.is_null() {
                DestroyIcon(old);
            }
        }
    }

    pub fn hide(&mut self) {
        if !self.installed {
            self.restore();
        }
        unsafe {
            ShowWindow(
                self.data.hWnd,
                if self.installed { SW_HIDE } else { SW_MINIMIZE },
            );
        }
    }
    pub fn show(&self) {
        unsafe {
            ShowWindow(self.data.hWnd, SW_RESTORE);
            SetForegroundWindow(self.data.hWnd);
        }
    }
    pub fn menu(&self) {
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            AppendMenuW(menu, MF_STRING, SHOW, w!("显示"));
            AppendMenuW(menu, MF_STRING, QUIT, w!("退出"));
            let mut pt = POINT::default();
            GetCursorPos(&mut pt);
            SetForegroundWindow(self.data.hWnd);
            let id = TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
                pt.x,
                pt.y,
                0,
                self.data.hWnd,
                null(),
            );
            if id != 0 {
                PostMessageW(self.data.hWnd, WM_COMMAND, id as usize, 0);
            }
            PostMessageW(self.data.hWnd, crate::worker::READY, 0, 0);
            PostMessageW(self.data.hWnd, WM_NULL, 0, 0);
            DestroyMenu(menu);
        }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &self.data);
            if !self.data.hIcon.is_null() {
                DestroyIcon(self.data.hIcon);
            }
        }
    }
}
