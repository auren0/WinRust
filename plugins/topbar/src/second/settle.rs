//! When a monitor's bar may come back after a fullscreen window.

use super::*;

/// How long a monitor has to be free of fullscreen windows before its bar comes back. Windows that replace one another
/// (a capture overlay, a game switching modes) took the bar off and put it back several times a second.
const BACK_AFTER: std::time::Duration = std::time::Duration::from_millis(500);

thread_local! {
    static COVERED_AT: RefCell<Vec<([i32; 4], std::time::Instant)>> = const { RefCell::new(Vec::new()) };
    static WAITING: Cell<bool> = const { Cell::new(false) };
}

/// The covered monitors, and those covered a moment ago.
pub(super) fn settled_covers(mut covered: Vec<[i32; 4]>) -> Vec<[i32; 4]> {
    COVERED_AT.with_borrow_mut(|at| {
        at.retain(|(m, t)| !covered.contains(m) && t.elapsed() < BACK_AFTER);
        let held: Vec<[i32; 4]> = at.iter().map(|e| e.0).collect();
        WAITING.set(!held.is_empty());
        at.extend(covered.iter().map(|&m| (m, std::time::Instant::now())));
        covered.extend(held);
    });
    covered
}

/// Whether a bar waits out `BACK_AFTER`: someone has to look again (fs_update's 250 ms watch).
pub(crate) fn waiting() -> bool {
    WAITING.get()
}

/// Puts bar `w` at `b`, only when it is not there: the main bar is placed again on every display, style and work area
/// event, and a bar moved or raised each time it is told to stand where it stands jumps over what is on it.
pub(super) unsafe fn stand_at(w: HWND, b: [i32; 4]) {
    let mut at: RECT = zeroed();
    GetWindowRect(w, &mut at);
    if [at.left, at.top, at.right, at.bottom] != b {
        SetWindowPos(w, HWND_TOPMOST, b[0], b[1], b[2] - b[0], b[3] - b[1], SWP_NOACTIVATE);
    }
}
