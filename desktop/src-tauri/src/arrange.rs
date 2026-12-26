//! Arranges the windows on the screen in use, for the deck's layout keys (src/deck.rs). Windows are
//! taken in the order they were last used, so the one being worked in gets the first place. Nothing
//! is brought to the front, and a game or anything else that fills the screen is left alone.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Layout {
    /// The last two, side by side.
    Split,
    /// The last one large, up to three more stacked beside it.
    Main,
    /// All of them, in even rows.
    Grid,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

const GRID_MAX: usize = 9;

/// Cuts a length into `n` parts with a gap between them, and gives part `i` its start and size. The
/// last part takes what rounding leaves over.
fn part(start: i32, length: i32, n: i32, i: i32, gap: i32) -> (i32, i32) {
    let size = (length - gap * (n - 1)) / n;
    let at = start + i * (size + gap);
    (at, if i == n - 1 { start + length - at } else { size })
}

/// Where each window goes. Shorter than `n` when a layout has fewer places: the rest stay put.
pub fn places(layout: Layout, n: usize, area: Area, gap: i32) -> Vec<Area> {
    let area = Area { x: area.x + gap, y: area.y + gap, w: area.w - 2 * gap, h: area.h - 2 * gap };
    match (layout, n) {
        (_, 0) => Vec::new(),
        (_, 1) => vec![area],
        (Layout::Split, _) => (0..2)
            .map(|i| {
                let (x, w) = part(area.x, area.w, 2, i, gap);
                Area { x, w, ..area }
            })
            .collect(),
        (Layout::Main, _) => {
            let side = (n - 1).min(3) as i32;
            let main = Area { w: area.w * 62 / 100, ..area };
            let x = main.x + main.w + gap;
            let w = area.x + area.w - x;
            let stack = (0..side).map(|i| {
                let (y, h) = part(area.y, area.h, side, i, gap);
                Area { x, y, w, h }
            });
            std::iter::once(main).chain(stack).collect()
        }
        (Layout::Grid, _) => {
            let n = n.min(GRID_MAX) as i32;
            let cols = (1..).find(|c| c * c >= n).unwrap_or(1);
            let rows = (n + cols - 1) / cols;
            (0..n)
                .map(|i| {
                    let row = i / cols;
                    // A last row with fewer windows shares out its whole width.
                    let across = if row == rows - 1 { n - cols * (rows - 1) } else { cols };
                    let (x, w) = part(area.x, area.w, across, i % cols, gap);
                    let (y, h) = part(area.y, area.h, rows, row, gap);
                    Area { x, y, w, h }
                })
                .collect()
        }
    }
}

#[cfg(windows)]
pub use win::{arrange, undo};

#[cfg(windows)]
mod win {
    use super::*;
    use std::sync::Mutex;
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetForegroundWindow, GetWindow, GetWindowLongW, GetWindowPlacement, GetWindowRect, GetWindowTextLengthW, IsIconic, IsWindow, IsWindowVisible,
        IsZoomed, SetWindowPlacement, SetWindowPos, ShowWindow, GWL_EXSTYLE, GWL_STYLE, GW_OWNER, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_SHOWNOACTIVATE,
        WINDOWPLACEMENT, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_THICKFRAME,
    };

    const GAP: i32 = 8;

    fn rect() -> RECT {
        RECT { left: 0, top: 0, right: 0, bottom: 0 }
    }

    unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector `windows` passes, alive for the whole enumeration.
        unsafe { (*(list as *mut Vec<HWND>)).push(hwnd) };
        1
    }

    fn info(monitor: HMONITOR) -> Option<MONITORINFO> {
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, rcMonitor: rect(), rcWork: rect(), dwFlags: 0 };
        // SAFETY: `i` is a MONITORINFO with its size set.
        (unsafe { GetMonitorInfoW(monitor, &mut i) } != 0).then_some(i)
    }

    /// A window a person would arrange: shown, on this desktop, with a title and a frame to resize.
    fn wanted(hwnd: HWND) -> bool {
        // SAFETY: plain queries. A window that closed meanwhile only makes them fail.
        unsafe {
            if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 || GetWindowTextLengthW(hwnd) == 0 || !GetWindow(hwnd, GW_OWNER).is_null() {
                return false;
            }
            let (style, ex) = (GetWindowLongW(hwnd, GWL_STYLE) as u32, GetWindowLongW(hwnd, GWL_EXSTYLE) as u32);
            if style & WS_THICKFRAME == 0 || ex & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) != 0 {
                return false;
            }
            // Windows on other desktops, and sleeping Store apps, are cloaked.
            let mut cloaked = 0u32;
            if DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast(), 4) == 0 && cloaked != 0 {
                return false;
            }
            // A window running as administrator refuses this app, even a move to where it already is.
            // Counting it would leave a hole where it should have gone.
            if SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) == 0 {
                return false;
            }
            // Filling the whole screen without being maximized is a game or a video.
            let mut r = rect();
            let screen = info(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST));
            GetWindowRect(hwnd, &mut r) != 0
                && screen.is_some_and(|i| {
                    let m = i.rcMonitor;
                    IsZoomed(hwnd) != 0 || !(r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom)
                })
        }
    }

    /// The windows to arrange on the screen in use, last used first, and that screen's free area.
    fn windows() -> Option<(Vec<HWND>, Area)> {
        let mut all: Vec<HWND> = Vec::new();
        // SAFETY: `collect` only writes to `all`, which outlives the call.
        unsafe { EnumWindows(Some(collect), (&raw mut all) as LPARAM) };
        all.retain(|h| wanted(*h));
        // SAFETY: plain queries.
        let on = |h: HWND| unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) };
        let front = unsafe { GetForegroundWindow() };
        let screen = on(if all.contains(&front) { front } else { *all.first()? });
        all.retain(|h| on(*h) == screen);
        let w = info(screen)?.rcWork;
        Some((all, Area { x: w.left, y: w.top, w: w.right - w.left, h: w.bottom - w.top }))
    }

    /// Moves a window so that what is seen of it fills `to`. Its real edges reach past that by an
    /// unseen border.
    fn put(hwnd: HWND, to: Area) -> bool {
        // SAFETY: plain calls on a window handle; the out-parameters are sized for what is asked.
        unsafe {
            if IsZoomed(hwnd) != 0 {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            let (mut outer, mut seen) = (rect(), rect());
            GetWindowRect(hwnd, &mut outer);
            if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS as u32, (&raw mut seen).cast(), size_of::<RECT>() as u32) != 0 {
                seen = outer;
            }
            let (left, top) = (seen.left - outer.left, seen.top - outer.top);
            let (right, bottom) = (outer.right - seen.right, outer.bottom - seen.bottom);
            SetWindowPos(hwnd, std::ptr::null_mut(), to.x - left, to.y - top, to.w + left + right, to.h + top + bottom, SWP_NOACTIVATE | SWP_NOZORDER | SWP_ASYNCWINDOWPOS) != 0
        }
    }

    /// Where the windows were before the last arrangement. Handles are kept as numbers so they can
    /// cross threads.
    static BEFORE: Mutex<Vec<(isize, WINDOWPLACEMENT)>> = Mutex::new(Vec::new());

    /// Arranges the windows and returns how many moved.
    pub fn arrange(layout: Layout) -> Result<usize, String> {
        let (all, area) = windows().ok_or("No windows to arrange.")?;
        let mut before = BEFORE.lock().map_err(|e| e.to_string())?;
        let mut was = Vec::new();
        for (hwnd, to) in all.iter().zip(places(layout, all.len(), area, GAP)) {
            // SAFETY: a zeroed WINDOWPLACEMENT is valid, and its length is set as the call asks.
            let mut p: WINDOWPLACEMENT = unsafe { std::mem::zeroed() };
            p.length = size_of::<WINDOWPLACEMENT>() as u32;
            let known = unsafe { GetWindowPlacement(*hwnd, &mut p) } != 0;
            if put(*hwnd, to) && known {
                was.push((*hwnd as isize, p));
            }
        }
        if was.is_empty() {
            return Err("No window could be moved.".into());
        }
        let moved = was.len();
        *before = was;
        Ok(moved)
    }

    /// Puts the windows back where they were before the last arrangement.
    pub fn undo() -> Result<usize, String> {
        let was = std::mem::take(&mut *BEFORE.lock().map_err(|e| e.to_string())?);
        if was.is_empty() {
            return Err("Nothing to put back.".into());
        }
        // SAFETY: a handle whose window has closed is skipped; the placement came from Windows.
        Ok(was.iter().filter(|(h, p)| unsafe { IsWindow(*h as HWND) != 0 && SetWindowPlacement(*h as HWND, p) != 0 }).count())
    }

    #[cfg(test)]
    pub fn count_for_test() -> (usize, Area) {
        windows().map(|(w, a)| (w.len(), a)).unwrap_or((0, Area { x: 0, y: 0, w: 0, h: 0 }))
    }
}

#[cfg(not(windows))]
pub fn arrange(_: Layout) -> Result<usize, String> {
    Err("Only on Windows.".into())
}
#[cfg(not(windows))]
pub fn undo() -> Result<usize, String> {
    Err("Only on Windows.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Area = Area { x: 100, y: 0, w: 1016, h: 616 };

    #[test]
    fn split_takes_two_and_leaves_the_rest() {
        let p = places(Layout::Split, 5, SCREEN, 8);
        assert_eq!(p, [Area { x: 108, y: 8, w: 496, h: 600 }, Area { x: 612, y: 8, w: 496, h: 600 }]);
    }

    #[test]
    fn main_stacks_up_to_three_beside_it() {
        assert_eq!(places(Layout::Main, 2, SCREEN, 8).len(), 2);
        let p = places(Layout::Main, 9, SCREEN, 8);
        assert_eq!((p.len(), p[0].w), (4, 620));
        assert!(p[1..].iter().all(|a| a.x == 736 && a.x + a.w == 1108));
        assert_eq!(p[3].y + p[3].h, 608);
    }

    #[test]
    fn grid_fills_the_screen_without_overlap() {
        for n in 1..=12 {
            let p = places(Layout::Grid, n, SCREEN, 8);
            assert_eq!(p.len(), n.min(9));
            for (i, a) in p.iter().enumerate() {
                assert!(a.x >= 108 && a.y >= 8 && a.x + a.w <= 1108 && a.y + a.h <= 608, "{n}: {a:?}");
                assert!(p[..i].iter().all(|b| a.x >= b.x + b.w || b.x >= a.x + a.w || a.y >= b.y + b.h || b.y >= a.y + a.h), "{n}: {a:?}");
            }
            assert!(p.last().is_some_and(|a| a.x + a.w == 1108 && a.y + a.h == 608), "{n}: the last one reaches the corner");
        }
    }

    #[test]
    fn one_window_gets_the_whole_screen_and_none_is_fine() {
        assert_eq!(places(Layout::Main, 1, SCREEN, 8), [Area { x: 108, y: 8, w: 1000, h: 600 }]);
        assert!(places(Layout::Grid, 0, SCREEN, 8).is_empty());
    }

    /// Needs a signed-in desktop, so it is not one of the `live_os` tests CI runs.
    #[test]
    #[ignore]
    #[cfg(windows)]
    fn this_pc_finds_windows_to_arrange() {
        println!("{:?}", win::count_for_test());
    }
}
