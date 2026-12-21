pub fn contain<T>(action: impl FnOnce() -> T) -> Option<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(action)) {
        Ok(value) => Some(value),
        Err(payload) => {
            std::mem::forget(payload);
            None
        }
    }
}

pub fn com(action: impl FnOnce() -> windows_core::Result<()>) -> windows_core::Result<()> {
    contain(action).unwrap_or_else(|| {
        Err(windows_core::Error::from_hresult(
            windows::Win32::Foundation::E_FAIL,
        ))
    })
}

#[test]
fn panic_stays_inside_dispatch() {
    assert!(contain(|| panic!("injected callback failure")).is_none());
    assert_eq!(contain(|| 42), Some(42));
}
