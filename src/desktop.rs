//! Detects visible, unoccluded desktop application windows in Z-order and tracks their movement.

#[derive(Debug, Clone)]
pub struct AppWindow {
    pub hwnd: isize,
    pub title: String,
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub visible_x_ranges: Vec<(i32, i32)>,
}

impl AppWindow {
    pub fn bottom_approx(&self) -> i32 {
        self.top + 200
    }
}

#[cfg(windows)]
pub fn get_window_top_left(hwnd: isize) -> Option<(i32, i32)> {
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsIconic, IsWindowVisible};
    let h = hwnd as HWND;
    unsafe {
        if IsWindowVisible(h) == 0 || IsIconic(h) != 0 {
            return None;
        }
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetWindowRect(h, &mut rect) == 0 {
            return None;
        }
        Some((rect.left, rect.top))
    }
}

#[cfg(not(windows))]
pub fn get_window_top_left(_hwnd: isize) -> Option<(i32, i32)> {
    None
}

#[cfg(windows)]
pub fn list_open_windows(self_hwnd: isize) -> Vec<AppWindow> {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetForegroundWindow, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
        IsIconic, IsWindowVisible, IsZoomed,
    };

    struct CollectCtx {
        self_hwnd: isize,
        fg_hwnd: isize,
        occluders: Vec<RECT>,
        out: Vec<AppWindow>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam as *mut CollectCtx);
        if hwnd as isize == ctx.self_hwnd {
            return 1;
        }
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return 1;
        }
        let mut cloaked: u32 = 0;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            &mut cloaked as *mut u32 as *mut _,
            std::mem::size_of::<u32>() as u32,
        ) == 0
            && cloaked != 0
        {
            return 1;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return 1;
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if copied <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&buf[..copied as usize]);
        if matches!(
            title.as_str(),
            "Program Manager"
                | "Windows Input Experience"
                | "Microsoft Text Input Application"
                | "NVIDIA GeForce Overlay"
                | "Settings"
        ) {
            return 1;
        }
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return 1;
        }
        let w = rect.right - rect.left;
        let h = rect.bottom - rect.top;
        if w < 220 || h < 140 || rect.left <= -30000 || rect.top <= -30000 {
            return 1;
        }

        // Compute horizontal segments of this window's top edge not occluded by higher Z-order windows
        let probe_y = rect.top + 12;
        let mut ranges = vec![(rect.left + 24, rect.right - 24)];
        for occ in &ctx.occluders {
            if probe_y >= occ.top && probe_y <= occ.bottom {
                let mut next = Vec::new();
                for (a, b) in ranges {
                    if occ.right <= a || occ.left >= b {
                        next.push((a, b));
                    } else {
                        if occ.left > a {
                            next.push((a, occ.left));
                        }
                        if occ.right < b {
                            next.push((occ.right, b));
                        }
                    }
                }
                ranges = next;
            }
        }
        ranges.retain(|&(a, b)| b - a >= 72);

        ctx.occluders.push(rect);
        // Skip the active foreground window and maximized windows (while keeping them as occluders)
        if hwnd as isize != ctx.fg_hwnd && IsZoomed(hwnd) == 0 && !ranges.is_empty() {
            ctx.out.push(AppWindow {
                hwnd: hwnd as isize,
                title,
                left: rect.left,
                top: rect.top,
                right: rect.right,
                visible_x_ranges: ranges,
            });
        }
        1
    }

    let mut ctx = CollectCtx {
        self_hwnd,
        fg_hwnd: unsafe { GetForegroundWindow() as isize },
        occluders: Vec::new(),
        out: Vec::new(),
    };
    unsafe {
        EnumWindows(Some(enum_cb), &mut ctx as *mut CollectCtx as LPARAM);
    }
    ctx.out
}

#[cfg(not(windows))]
pub fn list_open_windows(_self_hwnd: isize) -> Vec<AppWindow> {
    Vec::new()
}
