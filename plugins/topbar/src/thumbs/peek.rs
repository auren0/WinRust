//! Peek: the pointer rests on a preview and that window is shown where it stands, over the bare desktop.
//!
//! Windows' own live preview (`DwmpActivateLivePreview`) is not used: DWM keeps it up after the program that asked for
//! it is gone, so a crash would leave every window see-through. This one touches no other program's window. It is a
//! click-through window of ours over everything, holding DWM pictures of the desktop and of the window: Windows takes it
//! away with the bar's process whatever happens. It lives on a thread of its own that watches the pointer itself, so a
//! stuck bar cannot leave it up either.

use super::*;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};
use windows_sys::Win32::Graphics::Dwm::{DWM_TNP_OPACITY, DWMWA_EXTENDED_FRAME_BOUNDS, DwmFlush};
use windows_sys::Win32::Graphics::Gdi::{BLACK_BRUSH, ClientToScreen, PtInRect, UpdateWindow};
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, LogicalToPhysicalPointForPerMonitorDPI, SetThreadDpiAwarenessContext};
use winrust_common::motion::{FAST_MS, ease_out, progress};

/// `WINDOWPLACEMENT::flags`: WPF_RESTORETOMAXIMIZED.
const RESTORE_TO_MAX: u32 = 0x0002;

/// How long the pointer rests on a preview before the peek.
const REST: Duration = Duration::from_millis(450);
/// How long an overlay waits for the next one while the pointer goes from preview to preview.
const HANDOVER: Duration = Duration::from_millis(60);

static ASKED: AtomicU32 = AtomicU32::new(0); // the latest peek asked for, or ended
static DONE: AtomicU32 = AtomicU32::new(0); // the last one whose thread gave up
static UP: AtomicU32 = AtomicU32::new(0); // the newest one on screen
static SHOWN: AtomicU32 = AtomicU32::new(0); // overlays on screen

thread_local! {
    static CARD: Cell<(usize, i32, i32)> = const { Cell::new((0, 0, 0)) }; // the window and card the latest peek is for
}

struct Ask {
    id: u32,
    preview: isize,
    card: [i32; 4], // on screen
    windows: Vec<isize>,
    above: Vec<isize>, // the bars and the previews stay on top
    rest: Duration,
}

/// The pointer is over the preview card `r` (in `pv`'s coordinates) of `windows`; empty: over no card.
pub(crate) unsafe fn hover(pv: HWND, r: RECT, windows: Vec<HWND>) {
    let Some(&first) = windows.first().filter(|_| opt(Opt::PreviewPeek) != 0) else {
        return end();
    };
    let key = (first as usize, r.left, r.top);
    let last = ASKED.load(SeqCst);
    if CARD.get() == key && DONE.load(SeqCst) != last {
        return;
    }
    CARD.set(key);
    let (mut a, mut b) = (POINT { x: r.left, y: r.top }, POINT { x: r.right, y: r.bottom });
    for p in [&mut a, &mut b] {
        ClientToScreen(pv, p);
        LogicalToPhysicalPointForPerMonitorDPI(pv, p);
    }
    let bars = std::iter::once(BAR.load(Relaxed) as HWND).chain(second::bars().into_iter().map(|b| b.0));
    let ask = Ask {
        id: ASKED.fetch_add(1, SeqCst) + 1,
        preview: pv as isize,
        card: [a.x, a.y, b.x, b.y],
        windows: windows.iter().map(|&w| w as isize).collect(),
        above: bars.chain([pv]).map(|w| w as isize).collect(),
        rest: if SHOWN.load(SeqCst) > 0 { Duration::ZERO } else { REST },
    };
    crate::shared::spawn(move || unsafe { run(ask) });
}

/// Everything back as it was, at once.
pub(crate) fn end() {
    CARD.set((0, 0, 0));
    ASKED.fetch_add(1, SeqCst);
}

impl Ask {
    unsafe fn holds(&self, front: HWND) -> bool {
        let mut p = POINT { x: 0, y: 0 };
        let [left, top, right, bottom] = self.card;
        ASKED.load(SeqCst) == self.id
            && GetCursorPos(&mut p) != 0
            && PtInRect(&RECT { left, top, right, bottom }, p) != 0
            && IsWindowVisible(self.preview as HWND) != 0
            && GetForegroundWindow() == front
    }
}

unsafe fn pump(h: HWND) {
    let mut m: MSG = zeroed();
    while PeekMessageW(&mut m, h, 0, 0, PM_REMOVE) != 0 {
        DispatchMessageW(&m);
    }
}

/// Where `w` stands, or where it comes back to when minimized ([left, top, right, bottom] in physical pixels, on a
/// per-monitor aware thread).
unsafe fn resting_place(w: HWND) -> Option<[i32; 4]> {
    if IsIconic(w) == 0 {
        let mut r: RECT = zeroed();
        let ok = DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS as u32, (&raw mut r).cast(), size_of::<RECT>() as u32) == 0;
        return ok.then_some([r.left, r.top, r.right, r.bottom]);
    }
    let mut wp: WINDOWPLACEMENT = zeroed();
    wp.length = size_of::<WINDOWPLACEMENT>() as u32;
    let mut mi: MONITORINFO = zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    if GetWindowPlacement(w, &mut wp) == 0 || GetMonitorInfoW(MonitorFromRect(&wp.rcNormalPosition, MONITOR_DEFAULTTONEAREST), &mut mi) == 0 {
        return None;
    }
    let work = [mi.rcWork.left, mi.rcWork.top, mi.rcWork.right, mi.rcWork.bottom];
    if wp.flags & RESTORE_TO_MAX != 0 || crate::activate::noted_maximized(w) {
        return Some(work);
    }
    // placement rectangles are in workspace coordinates, except a tool window's
    let tool = GetWindowLongW(w, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0;
    let off = if tool { (0, 0) } else { (mi.rcWork.left - mi.rcMonitor.left, mi.rcWork.top - mi.rcMonitor.top) };
    let n = wp.rcNormalPosition;
    Some([n.left + off.0, n.top + off.1, n.right + off.0, n.bottom + off.1])
}

/// A DWM picture of `source` on `overlay` at `place`.
unsafe fn picture(overlay: HWND, source: HWND, origin: POINT, place: impl FnOnce((i32, i32)) -> Option<[i32; 4]>) {
    let mut thumb = 0isize;
    let mut size = SIZE { cx: 0, cy: 0 };
    if DwmRegisterThumbnail(overlay, source, &mut thumb) != 0 || DwmQueryThumbnailSourceSize(thumb, &mut size) < 0 {
        return;
    }
    if let Some([l, t, r, b]) = place((size.cx, size.cy)) {
        let p = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
            rcDestination: RECT { left: l - origin.x, top: t - origin.y, right: r - origin.x, bottom: b - origin.y },
            opacity: 255,
            fVisible: 1,
            ..zeroed()
        };
        DwmUpdateThumbnailProperties(thumb, &p);
    } // the thumbnail goes with the overlay
}

/// The overlay, still see-through: black, the desktop on it and the windows on top.
unsafe fn overlay(ask: &Ask) -> HWND {
    let (hi, class) = (GetModuleHandleW(null()), wide("WinRustPeek"));
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(DefWindowProcW), hInstance: hi, hbrBackground: GetStockObject(BLACK_BRUSH) as _, lpszClassName: class.as_ptr(), ..zeroed() });
    let origin = POINT { x: GetSystemMetrics(SM_XVIRTUALSCREEN), y: GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
    let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
    let o = CreateWindowExW(ex, class.as_ptr(), null(), WS_POPUP, origin.x, origin.y, w, h, null_mut(), null_mut(), hi, null());
    if o.is_null() {
        return o;
    }
    crate::shared::no_dwm_transitions(o);
    SetLayeredWindowAttributes(o, 0, 0, LWA_ALPHA);
    let desktop = GetShellWindow();
    if !desktop.is_null() {
        let mut r: RECT = zeroed();
        GetWindowRect(desktop, &mut r);
        picture(o, desktop, origin, |_| Some([r.left, r.top, r.right, r.bottom]));
    }
    for &win in &ask.windows {
        let win = win as HWND;
        picture(o, win, origin, |_| resting_place(win));
    }
    SetWindowPos(o, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
    UpdateWindow(o);
    for &h in &ask.above {
        SetWindowPos(h as HWND, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
    }
    o
}

unsafe fn run(ask: Ask) {
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let front = GetForegroundWindow();
    let started = Instant::now();
    while ask.holds(front) && started.elapsed() < ask.rest {
        std::thread::sleep(Duration::from_millis(15));
    }
    if ask.holds(front) {
        let o = overlay(&ask);
        if !o.is_null() {
            SHOWN.fetch_add(1, SeqCst);
            UP.fetch_max(ask.id, SeqCst);
            watch(&ask, o, front);
            DestroyWindow(o);
            SHOWN.fetch_sub(1, SeqCst);
        }
    }
    DONE.store(ask.id, SeqCst);
}

/// Fades the overlay in and keeps it up while the pointer stays on the card.
unsafe fn watch(ask: &Ask, o: HWND, front: HWND) {
    let shown = Instant::now();
    let fade = if winrust_common::motion::enabled() && ask.rest > Duration::ZERO { FAST_MS } else { 0 };
    let mut alpha = 0u8;
    while ask.holds(front) {
        pump(o);
        if alpha < 255 {
            alpha = (ease_out(progress(shown.elapsed().as_millis() as u64, fade)) * 255.0) as u8;
            SetLayeredWindowAttributes(o, 0, alpha, LWA_ALPHA);
            if DwmFlush() >= 0 {
                continue;
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    // on the way to the next preview: it comes up first, so the windows do not flash between the two
    let mut p = POINT { x: 0, y: 0 };
    let mut over: RECT = zeroed();
    GetCursorPos(&mut p);
    GetWindowRect(ask.preview as HWND, &mut over);
    if IsWindowVisible(ask.preview as HWND) != 0 && PtInRect(&over, p) != 0 && GetForegroundWindow() == front {
        let left = Instant::now();
        while UP.load(SeqCst) == ask.id && left.elapsed() < HANDOVER {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
