//! Replicates the original Python main.py ttkbootstrap (cosmo) layout and colors.
use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::LoadLibraryW,
        UI::{
            Controls::*, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::GetFocus,
            WindowsAndMessaging::*,
        },
    },
};

const WIDTH: i32 = 580;
const HEIGHT: i32 = 1300;

// ttkbootstrap cosmo palette
const BG: u32 = 0xffffff;
const FG: u32 = 0x373a3c;
const PRIMARY: u32 = 0x2780e3;
const SECONDARY_FG: u32 = 0x7e8081;
const SECONDARY_BG: u32 = 0xf8f9fa;
const SUCCESS: u32 = 0x3fb618;
const SUCCESS_HOVER: u32 = 0x52bd2f;
const SUCCESS_PRESS: u32 = 0x65c446;
const INFO: u32 = 0x9954bb;
const INFO_HOVER: u32 = 0xa365c1;
const INFO_PRESS: u32 = 0xad76c8;
const WARNING: u32 = 0xff7518;
const DANGER: u32 = 0xff0039;
const DANGER_HOVER: u32 = 0xff194c;
const DANGER_PRESS: u32 = 0xff3260;
const BORDER: u32 = 0xced4da;
const INPUT_BG: u32 = 0xfdfdfe;
const LOG_BG: u32 = 0xfdfdfd;
const TOGGLE_OFF_DOT: u32 = 0xb4b5b6;
const TOGGLE_OFF_LINE: u32 = 0xc7c8c9;

fn colorref(hex: u32) -> COLORREF {
    ((hex & 0xff) << 16) | (hex & 0xff00) | ((hex >> 16) & 0xff)
}

// Labelframes: (x, y, w, h, title)
const GROUPS: [(i32, i32, i32, i32, &str); 4] = [
    (20, 89, 540, 230, "认证环境"),
    (20, 329, 540, 272, "身份认证"),
    (20, 611, 540, 291, "守护模式"),
    (20, 912, 540, 310, "实时日志"),
];

// Labels: (x, y, w, h, text, kind) kind: 0 normal, 1 small hint
const LABELS: [(i32, i32, i32, i32, &str, u8); 11] = [
    (31, 131, 88, 28, "网关地址", 0),
    (31, 173, 88, 28, "指定WiFi", 0),
    (119, 208, 300, 25, "(选填，留空则不限制)", 1),
    (31, 371, 98, 28, "账号/学号", 0),
    (31, 413, 98, 28, "登录密码", 0),
    (31, 455, 98, 28, "本机 IP", 0),
    (31, 497, 98, 28, "网卡 MAC", 0),
    (31, 677, 142, 28, "刷新秒数", 0),
    (31, 772, 142, 28, "监测目标", 0),
    (31, 814, 142, 28, "检测频率", 0),
    (31, 856, 142, 28, "超时限制", 0),
];

// (id, x, y, w, h) — measured from the running Python App.
const EDITS: [(i32, i32, i32, i32, i32); 11] = [
    (101, 119, 126, 430, 38),
    (102, 119, 168, 430, 38),
    (103, 129, 366, 420, 38),
    (104, 129, 408, 420, 38),
    (105, 129, 450, 420, 38),
    (106, 129, 492, 325, 38),
    (107, 173, 672, 376, 38),
    (110, 173, 767, 376, 38),
    (108, 173, 809, 376, 38),
    (109, 173, 851, 376, 38),
    (121, 31, 977, 501, 37),
];

const TOGGLES: [(i32, i32, i32, i32, i32); 3] = [
    (111, 31, 646, 320, 24),
    (112, 31, 712, 320, 24),
    (113, 31, 741, 320, 24),
];

const BUTTONS: [(i32, i32, i32, i32, i32); 5] = [
    (201, 31, 243, 518, 38),
    (203, 459, 492, 90, 38),
    (202, 31, 542, 518, 38),
    (204, 298, 1242, 96, 38),
    (205, 399, 1242, 156, 38),
];

#[repr(C)]
struct GdiplusStartupInput {
    gdiplus_version: u32,
    debug_event_callback: *mut c_void,
    suppress_background_thread: i32,
    suppress_external_codecs: i32,
}

#[link(name = "gdiplus")]
extern "system" {
    fn GdiplusStartup(
        token: *mut usize,
        input: *const GdiplusStartupInput,
        output: *mut c_void,
    ) -> i32;
    fn GdipCreateFromHDC(hdc: HDC, graphics: *mut *mut c_void) -> i32;
    fn GdipDeleteGraphics(graphics: *mut c_void) -> i32;
    fn GdipSetSmoothingMode(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipCreateSolidFill(color: u32, brush: *mut *mut c_void) -> i32;
    fn GdipDeleteBrush(brush: *mut c_void) -> i32;
    fn GdipFillEllipseI(
        graphics: *mut c_void,
        brush: *mut c_void,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    ) -> i32;
    fn GdipCreatePen1(color: u32, width: f32, unit: i32, pen: *mut *mut c_void) -> i32;
    fn GdipDeletePen(pen: *mut c_void) -> i32;
    fn GdipDrawRectangleI(
        graphics: *mut c_void,
        pen: *mut c_void,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    ) -> i32;
    fn GdipCreatePath(fill_mode: i32, path: *mut *mut c_void) -> i32;
    fn GdipAddPathArcI(
        path: *mut c_void,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        start: f32,
        sweep: f32,
    ) -> i32;
    fn GdipAddPathLineI(path: *mut c_void, x1: i32, y1: i32, x2: i32, y2: i32) -> i32;
    fn GdipClosePathFigure(path: *mut c_void) -> i32;
    fn GdipFillPath(graphics: *mut c_void, brush: *mut c_void, path: *mut c_void) -> i32;
    fn GdipDrawPath(graphics: *mut c_void, pen: *mut c_void, path: *mut c_void) -> i32;
    fn GdipDeletePath(path: *mut c_void) -> i32;
}

fn monitor_dpi(hwnd: HWND) -> u32 {
    #[link(name = "shcore")]
    extern "system" {
        fn GetDpiForMonitor(
            monitor: *mut c_void,
            dpi_type: i32,
            dpi_x: *mut u32,
            dpi_y: *mut u32,
        ) -> i32;
    }
    unsafe {
        let mon = MonitorFromWindow(hwnd, 2); // MONITOR_DEFAULTTONEAREST
        let mut dx = 144u32;
        let mut dy = 144u32;
        if GetDpiForMonitor(mon, 0, &mut dx, &mut dy) == 0 && dx > 0 {
            dx
        } else {
            GetDpiForWindow(hwnd)
        }
    }
}
fn gdip_init() {
    unsafe {
        let _ = LoadLibraryW(w!("gdiplus.dll"));
        static TOKEN: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        TOKEN.get_or_init(|| {
            let mut token = 0usize;
            let input = GdiplusStartupInput {
                gdiplus_version: 1,
                debug_event_callback: null_mut(),
                suppress_background_thread: 0,
                suppress_external_codecs: 0,
            };
            GdiplusStartup(&mut token, &input, null_mut());
            token
        });
    }
}

fn argb(hex: u32) -> u32 {
    0xff00_0000 | hex
}

struct Theme {
    scale: f32,
    body: HFONT,
    small: HFONT,
    title: HFONT,
    token_font: HFONT,
    log_font: HFONT,
    brush_input: HBRUSH,
    brush_token: HBRUSH,
    brush_log: HBRUSH,
    brush_white: HBRUSH,
}

thread_local! {static STYLE: RefCell<Option<Theme>> = const { RefCell::new(None) };}
thread_local! {static CHECKED: std::cell::Cell<[bool; 4]> = const { std::cell::Cell::new([false; 4]) };}

pub fn set_checked(id: i32, on: bool) {
    if (111..=114).contains(&id) {
        CHECKED.with(|c| {
            let mut arr = c.get();
            arr[(id - 111) as usize] = on;
            c.set(arr);
        });
    }
}

pub fn is_checked(id: i32) -> bool {
    if (111..=114).contains(&id) {
        CHECKED.with(|c| c.get()[(id - 111) as usize])
    } else {
        false
    }
}

unsafe fn pt_font(dpi: u32, pt: i32, bold: bool, family: windows_sys::core::PCWSTR) -> HFONT {
    // Use -muldiv(pt, dpi, 72) point sizing like Tk.
    let px = (pt as f32 * dpi as f32 / 72.0).round() as i32;
    CreateFontW(
        -px,
        0,
        0,
        0,
        if bold { 700 } else { 400 },
        0,
        0,
        0,
        DEFAULT_CHARSET as u32,
        0,
        0,
        CLEARTYPE_QUALITY as u32,
        0,
        family,
    )
}

fn solid_bg(hex: u32) -> HBRUSH {
    unsafe { CreateSolidBrush(colorref(hex)) }
}

pub unsafe fn install(hwnd: HWND) {
    gdip_init();
    let dpi = monitor_dpi(hwnd).max(GetDpiForWindow(hwnd)).max(96);
    // Python main.py sets root.geometry("580x1300") in physical pixels regardless of DPI.
    let scale = 1.0_f32;

    let mut area = RECT::default();
    if SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut area).cast(), 0) == 0 {
        area.right = GetSystemMetrics(SM_CXSCREEN);
        area.bottom = GetSystemMetrics(SM_CYSCREEN);
    }
    let mut client = RECT::default();
    let mut outer = RECT::default();
    GetClientRect(hwnd, &mut client);
    GetWindowRect(hwnd, &mut outer);
    let frame_w = outer.right - outer.left - client.right;
    let frame_h = outer.bottom - outer.top - client.bottom;
    let outer_w = WIDTH + frame_w;
    let outer_h = HEIGHT + frame_h;
    let x = area.left + (area.right - area.left - outer_w) / 2;
    let mut y = area.top + 50;
    if y + outer_h > area.bottom {
        y = (area.bottom - outer_h).max(area.top);
    }
    SetWindowPos(
        hwnd,
        null_mut(),
        x,
        y,
        outer_w,
        outer_h,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );

    let theme = Theme {
        scale,
        body: pt_font(dpi, 9, false, w!("Microsoft YaHei UI")),
        small: pt_font(dpi, 8, false, w!("微软雅黑")),
        title: pt_font(dpi, 16, true, w!("Segoe UI")),
        token_font: pt_font(dpi, 10, false, w!("Consolas")),
        log_font: pt_font(dpi, 9, false, w!("Consolas")),
        brush_input: solid_bg(INPUT_BG),
        brush_token: solid_bg(SECONDARY_BG),
        brush_log: solid_bg(LOG_BG),
        brush_white: solid_bg(BG),
    };
    theme.layout(hwnd);
    STYLE.with(|slot| *slot.borrow_mut() = Some(theme));
}

pub fn release() {
    STYLE.with(|slot| slot.borrow_mut().take());
}

impl Drop for Theme {
    fn drop(&mut self) {
        unsafe {
            for font in [
                self.body,
                self.small,
                self.title,
                self.token_font,
                self.log_font,
            ] {
                DeleteObject(font);
            }
            for brush in [
                self.brush_input,
                self.brush_token,
                self.brush_log,
                self.brush_white,
            ] {
                DeleteObject(brush);
            }
        }
    }
}

unsafe fn caption(hwnd: HWND) -> String {
    let mut text = [0u16; 96];
    let n = GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32);
    String::from_utf16_lossy(&text[..n.max(0) as usize])
}

unsafe fn fill(dc: HDC, x: i32, y: i32, w: i32, h: i32, hex: u32) {
    let brush = solid_bg(hex);
    let rect = RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    };
    FillRect(dc, &rect, brush);
    DeleteObject(brush);
}

#[allow(clippy::too_many_arguments)]
unsafe fn text(
    dc: HDC,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    s: &str,
    font: HFONT,
    color: u32,
    align: u32,
) {
    let wide: Vec<u16> = s.encode_utf16().collect();
    SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, colorref(color));
    let mut rect = RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    };
    DrawTextW(
        dc,
        wide.as_ptr(),
        wide.len() as i32,
        &mut rect,
        DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | align,
    );
}

#[allow(clippy::too_many_arguments)]
unsafe fn pill(dc: HDC, x: i32, y: i32, w: i32, h: i32, hex: u32, border: u32, border_w: f32) {
    let mut g = null_mut();
    if GdipCreateFromHDC(dc, &mut g) != 0 || g.is_null() {
        return;
    }
    GdipSetSmoothingMode(g, 4);
    let r = (h / 2).max(1);
    let mut path = null_mut();
    GdipCreatePath(0, &mut path);
    GdipAddPathArcI(path, x, y, r * 2, h, 90.0, 180.0);
    GdipAddPathLineI(path, x + r, y, x + w - r, y);
    GdipAddPathArcI(path, x + w - r * 2, y, r * 2, h, 270.0, 180.0);
    GdipAddPathLineI(path, x + w - r, y + h, x + r, y + h);
    GdipClosePathFigure(path);
    if hex != 0 {
        let mut brush = null_mut();
        GdipCreateSolidFill(argb(hex), &mut brush);
        GdipFillPath(g, brush, path);
        GdipDeleteBrush(brush);
    }
    if border != 0 && border_w > 0.0 {
        let mut pen = null_mut();
        GdipCreatePen1(argb(border), border_w, 2, &mut pen);
        GdipDrawPath(g, pen, path);
        GdipDeletePen(pen);
    }
    GdipDeletePath(path);
    GdipDeleteGraphics(g);
}

unsafe fn circle(dc: HDC, x: i32, y: i32, d: i32, hex: u32) {
    let mut g = null_mut();
    if GdipCreateFromHDC(dc, &mut g) != 0 || g.is_null() {
        return;
    }
    GdipSetSmoothingMode(g, 4);
    let mut brush = null_mut();
    GdipCreateSolidFill(argb(hex), &mut brush);
    GdipFillEllipseI(g, brush, x, y, d, d);
    GdipDeleteBrush(brush);
    GdipDeleteGraphics(g);
}

unsafe fn outline_box(dc: HDC, x: i32, y: i32, w: i32, h: i32, hex: u32) {
    let mut g = null_mut();
    if GdipCreateFromHDC(dc, &mut g) != 0 || g.is_null() {
        return;
    }
    GdipSetSmoothingMode(g, 2); // SmoothingModeHighQuality (crisp thin lines for rects)
    let mut pen = null_mut();
    GdipCreatePen1(argb(hex), 1.0, 2, &mut pen);
    GdipDrawRectangleI(g, pen, x, y, w, h);
    GdipDeletePen(pen);
    GdipDeleteGraphics(g);
}

thread_local! {static PROCS: std::cell::RefCell<[usize; 4]> = const { std::cell::RefCell::new([0; 4]) };}

unsafe extern "system" fn check_proc(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    let cid = GetDlgCtrlID(hwnd);
    let slot = (cid as usize).saturating_sub(111).min(3);
    let old = PROCS.with(|p| p.borrow()[slot]);
    match msg {
        0x00F0 => return is_checked(cid) as isize, // BM_GETCHECK
        0x00F1 => {
            set_checked(cid, wp != 0);
            InvalidateRect(hwnd, null(), 1);
            return 0;
        }
        0x00F5 | 0x0202 => {
            SendMessageW(GetParent(hwnd), WM_COMMAND, cid as usize, hwnd as isize);
            return 0;
        }
        0x0002 => {
            SetWindowLongPtrW(hwnd, GWLP_WNDPROC, old as isize);
        }
        _ => {}
    }
    if old == 0 {
        return DefWindowProcW(hwnd, msg, wp, lp) as isize;
    }
    let f: unsafe extern "system" fn(HWND, u32, usize, isize) -> isize = std::mem::transmute(old);
    CallWindowProcW(Some(f), hwnd, msg, wp, lp)
}

unsafe fn attach_check_proc(ctrl: HWND, cid: i32) {
    let old = SetWindowLongPtrW(ctrl, GWLP_WNDPROC, check_proc as *const () as isize);
    let slot = (cid as usize).saturating_sub(111).min(3);
    PROCS.with(|p| {
        let mut arr = *p.borrow();
        arr[slot] = old as usize;
        *p.borrow_mut() = arr;
    });
}

impl Theme {
    fn px(&self, n: i32) -> i32 {
        (n as f32 * self.scale).round() as i32
    }

    unsafe fn layout(&self, hwnd: HWND) {
        for (id, x, y, w, h) in EDITS {
            let ctrl = GetDlgItem(hwnd, id);
            let style = GetWindowLongPtrW(ctrl, GWL_STYLE) as u32 & !WS_BORDER;
            SetWindowLongPtrW(ctrl, GWL_STYLE, style as isize);
            SetWindowPos(
                ctrl,
                null_mut(),
                self.px(x) + 2,
                // A borderless single-line EDIT paints its text from the top
                // of the control. Move the control down while keeping its
                // bottom edge fixed so the text is vertically centered in
                // the separately drawn input outline.
                self.px(y) + 5,
                self.px(w) - 4,
                self.px(h) - 6,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            let f = if id == 121 {
                self.token_font
            } else {
                self.body
            };
            SendMessageW(ctrl, WM_SETFONT, f as usize, 1);
        }
        let log_ctrl = GetDlgItem(hwnd, 122);
        SendMessageW(log_ctrl, EM_SETLIMITTEXT, 0, 0); // unlimited like tk.Text
        SendMessageW(log_ctrl, WM_SETFONT, self.log_font as usize, 1);
        SetWindowPos(
            log_ctrl,
            null_mut(),
            self.px(33),
            self.px(1024),
            self.px(515),
            self.px(185),
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );

        for (id, x, y, w, h) in BUTTONS {
            MoveWindow(
                GetDlgItem(hwnd, id),
                self.px(x),
                self.px(y),
                self.px(w),
                self.px(h),
                1,
            );
        }
        for (id, x, y, w, h) in TOGGLES {
            let ctrl = GetDlgItem(hwnd, id);
            attach_check_proc(ctrl, id);
            MoveWindow(ctrl, self.px(x), self.px(y), self.px(w), self.px(h), 1);
        }
        attach_check_proc(GetDlgItem(hwnd, 114), 114);
        MoveWindow(
            GetDlgItem(hwnd, 114),
            self.px(20),
            self.px(1245),
            self.px(110),
            self.px(28),
            1,
        );
        MoveWindow(
            GetDlgItem(hwnd, 120),
            self.px(31),
            self.px(283),
            self.px(500),
            self.px(25),
            1,
        );
        // Status label 123 kept for internal state text compatibility; hidden like Python UI.
        MoveWindow(
            GetDlgItem(hwnd, 123),
            self.px(-1000),
            self.px(-1000),
            1,
            1,
            0,
        );
        ShowWindow(GetDlgItem(hwnd, 123), SW_HIDE);
        InvalidateRect(hwnd, null(), 1);
    }

    unsafe fn background(&self, hwnd: HWND, dc: HDC) {
        fill(dc, 0, 0, self.px(WIDTH) + 4, self.px(HEIGHT) + 4, BG);

        text(
            dc,
            self.px(20),
            self.px(15),
            self.px(400),
            self.px(50),
            "网络守护 Pro",
            self.title,
            PRIMARY,
            DT_LEFT,
        );

        // Group boxes (ttk Labelframe: 1px #ced4da border, label breaking top border)
        for (x, y, w, h, title) in GROUPS {
            let (gx, gy, gw, gh) = (self.px(x), self.px(y), self.px(w), self.px(h));
            outline_box(dc, gx, gy, gw - 1, gh - 1, BORDER);
            fill(
                dc,
                gx + self.px(7),
                gy - self.px(12),
                self.px(86),
                self.px(24),
                BG,
            );
            text(
                dc,
                gx + self.px(9),
                gy - self.px(13),
                self.px(160),
                self.px(26),
                title,
                self.body,
                FG,
                DT_LEFT,
            );
        }

        // Labels
        for (x, y, w, h, label, kind) in LABELS {
            let font = if kind == 1 { self.small } else { self.body };
            let color = if kind == 1 { SECONDARY_FG } else { FG };
            text(
                dc,
                self.px(x),
                self.px(y),
                self.px(w),
                self.px(h),
                label,
                font,
                color,
                DT_LEFT,
            );
        }
        // Session Token label (matches original position)
        text(
            dc,
            self.px(31),
            self.px(947),
            self.px(200),
            self.px(28),
            "Session Token:",
            self.body,
            FG,
            DT_LEFT,
        );

        // Edit outlines
        let focus = GetFocus();
        for (id, x, y, w, h) in EDITS {
            if id == 121 {
                continue;
            }
            let color = if focus == GetDlgItem(hwnd, id) {
                PRIMARY
            } else {
                BORDER
            };
            let _ = color;
            outline_box(
                dc,
                self.px(x),
                self.px(y),
                self.px(w) - 1,
                self.px(h) - 1,
                BORDER,
            );
        }
        outline_box(
            dc,
            self.px(31),
            self.px(977),
            self.px(501) - 1,
            self.px(37) - 1,
            BORDER,
        );
        fill(
            dc,
            self.px(31),
            self.px(1022),
            self.px(518),
            self.px(189),
            BORDER,
        );
        fill(
            dc,
            self.px(32),
            self.px(1023),
            self.px(516),
            self.px(187),
            LOG_BG,
        );
    }

    unsafe fn draw_toggle(&self, draw: &DRAWITEMSTRUCT) {
        let dc = draw.hDC;
        let r = draw.rcItem;
        let w = r.right - r.left;
        let h = r.bottom - r.top;
        let state = SaveDC(dc);
        fill(dc, r.left, r.top, w, h, BG);
        let (rx, ry) = (r.left, r.top);
        let s = self.scale;
        let on = is_checked(draw.CtlID as i32);
        if draw.CtlID == 114 {
            let box_y = ry + (s * 5.0).round() as i32;
            outline_box(
                dc,
                rx,
                box_y,
                self.px(13) - 1,
                self.px(13) - 1,
                if on { INFO } else { BORDER },
            );
            if on {
                fill(
                    dc,
                    rx + 2,
                    box_y + 2,
                    self.px(13) - 4,
                    self.px(13) - 4,
                    INFO,
                );
            }
            let label = caption(draw.hwndItem);
            text(
                dc,
                rx + self.px(21),
                ry - 1,
                self.px(120),
                self.px(25),
                &label,
                self.body,
                FG,
                DT_LEFT,
            );
        } else {
            let py = ry + self.px(1);
            let pw = self.px(35);
            let ph = self.px(22);
            pill(
                dc,
                rx,
                py,
                pw,
                ph,
                if on { INFO } else { 0 },
                if on { 0 } else { TOGGLE_OFF_LINE },
                1.0,
            );
            let d = self.px(16);
            if on {
                circle(dc, rx + pw - self.px(19), py + self.px(3), d, BG);
            } else {
                circle(dc, rx + self.px(3), py + self.px(3), d, TOGGLE_OFF_DOT);
            }
            let label = caption(draw.hwndItem);
            text(
                dc,
                rx + self.px(43),
                ry - self.px(2),
                self.px(260),
                self.px(28),
                &label,
                self.body,
                FG,
                DT_LEFT,
            );
        }
        if draw.itemState & ODS_FOCUS != 0 {
            let f = RECT {
                left: rx,
                top: ry,
                right: rx + w,
                bottom: ry + h,
            };
            DrawFocusRect(dc, &f);
        }
        RestoreDC(dc, state);
    }

    unsafe fn button(&self, draw: &DRAWITEMSTRUCT) {
        let dc = draw.hDC;
        let id = draw.CtlID;
        let r = draw.rcItem;
        let (rx, ry) = (r.left, r.top);
        let w = r.right - r.left;
        let h = r.bottom - r.top;
        let label = caption(draw.hwndItem);
        let hot = draw.itemState & ODS_HOTLIGHT != 0;
        let pressed = draw.itemState & ODS_SELECTED != 0;
        let disabled = draw.itemState & ODS_DISABLED != 0;

        let (mut bg, mut fg, mut line) = match id {
            201 => (BG, WARNING, WARNING),
            202 | 203 => (BG, INFO, INFO),
            204 => (INFO, BG, INFO),
            205 => {
                if label == "停止守护" {
                    (DANGER, BG, DANGER)
                } else {
                    (SUCCESS, BG, SUCCESS)
                }
            }
            _ => (BG, FG, BORDER),
        };
        if disabled {
            bg = 0xebebeb;
            fg = 0xc3c3c4;
            line = 0xebebeb;
        } else if hot || pressed {
            match id {
                201 => {
                    bg = WARNING;
                    fg = BG;
                }
                202 | 203 => {
                    bg = INFO;
                    fg = BG;
                }
                204 => {
                    bg = if pressed { INFO_PRESS } else { INFO_HOVER };
                    line = bg;
                }
                205 => {
                    let danger = label == "停止守护";
                    bg = match (danger, pressed) {
                        (true, true) => DANGER_PRESS,
                        (true, false) => DANGER_HOVER,
                        (false, true) => SUCCESS_PRESS,
                        (false, false) => SUCCESS_HOVER,
                    };
                    line = bg;
                }
                _ => {}
            }
        }

        fill(dc, rx, ry, w, h, BG);
        outline_box(dc, rx, ry, w - 1, h - 1, line);
        fill(dc, rx + 1, ry + 1, w - 2, h - 2, bg);
        text(dc, rx, ry, w, h, &label, self.body, fg, DT_CENTER);
    }
}

pub unsafe fn message(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> Option<isize> {
    STYLE.with(|slot| {
        let style = slot.borrow();
        let theme = style.as_ref()?;
        match msg {
            WM_ERASEBKGND => Some(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut r = RECT::default();
                GetClientRect(hwnd, &mut r);
                let mem = CreateCompatibleDC(hdc);
                let bmp = CreateCompatibleBitmap(
                    hdc,
                    (r.right - r.left).max(1),
                    (r.bottom - r.top).max(1),
                );
                let old = SelectObject(mem, bmp);
                theme.background(hwnd, mem);
                BitBlt(
                    hdc,
                    0,
                    0,
                    r.right - r.left,
                    r.bottom - r.top,
                    mem,
                    0,
                    0,
                    SRCCOPY,
                );
                SelectObject(mem, old);
                DeleteObject(bmp);
                DeleteDC(mem);
                EndPaint(hwnd, &ps);
                Some(0)
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT => {
                let dc = wp as HDC;
                let id = GetDlgCtrlID(lp as HWND);
                let brush = match id {
                    121 => {
                        SetBkColor(dc, colorref(SECONDARY_BG));
                        SetTextColor(dc, colorref(SECONDARY_FG));
                        theme.brush_token
                    }
                    122 => {
                        SetBkColor(dc, colorref(LOG_BG));
                        SetTextColor(dc, colorref(FG));
                        theme.brush_log
                    }
                    120 => {
                        let txt = {
                            let mut b = [0u16; 256];
                            let n = GetWindowTextW(lp as HWND, b.as_mut_ptr(), 256);
                            String::from_utf16_lossy(&b[..n.max(0) as usize])
                        };
                        let c = if txt.contains("获取失败") {
                            0xe02e24
                        } else if txt.contains("已手动适配") {
                            0x3f8f1e
                        } else {
                            0x777a7c
                        };
                        SetBkColor(dc, colorref(BG));
                        SetTextColor(dc, colorref(c));
                        theme.brush_white
                    }
                    _ => {
                        SetBkColor(dc, colorref(INPUT_BG));
                        SetTextColor(dc, colorref(FG));
                        theme.brush_input
                    }
                };
                Some(brush as isize)
            }
            WM_DRAWITEM if lp != 0 => {
                let draw = &*(lp as *const DRAWITEMSTRUCT);
                match draw.CtlID {
                    111..=114 => {
                        theme.draw_toggle(draw);
                        Some(1)
                    }
                    201..=205 => {
                        theme.button(draw);
                        Some(1)
                    }
                    _ => None,
                }
            }
            WM_COMMAND => {
                let code = (wp >> 16) as u32;
                if code == 0 {
                    let cid = (wp & 0xffff) as i32;
                    if matches!(cid, 111..=114) {
                        InvalidateRect(GetDlgItem(hwnd, cid), null(), 1);
                        InvalidateRect(hwnd, null(), 0);
                    }
                }
                if code == EN_SETFOCUS || code == EN_KILLFOCUS {
                    InvalidateRect(hwnd, null(), 0);
                }
                None
            }
            _ => {
                let _ = LoadIconWithScaleDown
                    as unsafe extern "system" fn(
                        *mut c_void,
                        *const u16,
                        i32,
                        i32,
                        *mut *mut c_void,
                    ) -> i32;
                None
            }
        }
    })
}
