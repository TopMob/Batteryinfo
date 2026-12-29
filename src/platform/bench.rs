use super::*;
thread_local! {static STEP:Cell<u32>=const{Cell::new(0)};}
fn wait(h: HWND, ms: u32) -> Result<()> {
    // SAFETY: benchmark timer messages are tied to the lifetime of the owner window.
    if unsafe { SetTimer(Some(h), 1, ms, None) } == 0 {
        return Err(Error::from_thread());
    }
    Ok(())
}
pub fn start(h: HWND) -> Result<()> {
    std::fs::write("rust-0.ready", [])?;
    wait(h, 10000)
}
pub fn tick(h: HWND) -> Result<()> {
    let step = STEP.get() + 1;
    STEP.set(step);
    if SURFACE.with_borrow(Option::is_some) != step.is_multiple_of(2) {
        return Err(Error::from_hresult(E_FAIL));
    }
    match step {
        1 => {
            open(h);
            std::fs::write("rust-1.ready", [])?;
            wait(h, 10000)
        }
        2..=9 => {
            if step.is_multiple_of(2) {
                // Exercise the same handlers as the range shortcuts, Escape and tray click.
                dispatch(h, WM_KEYDOWN, WPARAM(50), LPARAM(0))?;
                if VIEW.with_borrow(|v| v.range) != 1 {
                    return Err(Error::from_hresult(E_FAIL));
                }
                dispatch(h, WM_KEYDOWN, WPARAM(49), LPARAM(0))?;
                dispatch(h, WM_KEYDOWN, WPARAM(27), LPARAM(0))?;
            } else {
                dispatch(h, TRAY, WPARAM(1), LPARAM(WM_LBUTTONUP as isize))?;
            }
            wait(h, 450)
        }
        10 => {
            hide(h);
            std::fs::write("rust-2.ready", [])?;
            wait(h, 10000)
        }
        _ => {
            // SAFETY: the fifth close has completed; shut down only this benchmark.
            unsafe { DestroyWindow(h) }
        }
    }
}
