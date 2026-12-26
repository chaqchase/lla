//! Delay HTTP runtimes until an action requests the network. Plugin discovery
//! and help must also work on machines without access to network settings.

use std::sync::OnceLock;

pub struct LazyClient<T> {
    build: fn() -> Result<T, String>,
    value: OnceLock<Result<T, String>>,
}

impl<T> LazyClient<T> {
    pub fn new(build: fn() -> Result<T, String>) -> Self {
        Self {
            build,
            value: OnceLock::new(),
        }
    }

    pub fn get(&self) -> Result<&T, String> {
        self.value
            .get_or_init(|| {
                #[cfg(target_os = "macos")]
                if !can_read_network_settings() {
                    return Err(
                        "HTTP unavailable. Allow access to macOS network settings and try again."
                            .into(),
                    );
                }
                initialize(self.build)
            })
            .as_ref()
            .map_err(Clone::clone)
    }
}

// reqwest's blocking runtime can unwind if its worker thread exits during
// startup. Keep the failure inside the plugin and report it to the caller.
fn initialize<T>(build: fn() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(build).unwrap_or_else(|_| {
        Err("HTTP runtime could not start. Check network permissions and try again.".into())
    })
}

#[cfg(target_os = "macos")]
fn can_read_network_settings() -> bool {
    use std::ffi::{c_char, c_void};
    use std::ptr::{null, null_mut};
    type Object = *const c_void;
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithCString(
            allocator: Object,
            value: *const c_char,
            encoding: u32,
        ) -> Object;
        fn CFRelease(object: Object);
    }
    #[link(name = "SystemConfiguration", kind = "framework")]
    extern "C" {
        fn SCDynamicStoreCreate(
            allocator: Object,
            name: Object,
            callback: Option<unsafe extern "C" fn(Object, Object, *mut c_void)>,
            context: *mut c_void,
        ) -> Object;
    }
    // reqwest 0.11's proxy discovery assumes a non-null dynamic store. Probe
    // for access before spawning its thread, keeping normal system proxy settings.
    // SAFETY: use a static NUL-terminated UTF-8 name, no callback or context,
    // and release each owned Core Foundation object exactly once if created.
    unsafe {
        let name = CFStringCreateWithCString(null(), c"lla".as_ptr(), 0x0800_0100);
        if name.is_null() {
            return false;
        }
        let store = SCDynamicStoreCreate(null(), name, None, null_mut());
        CFRelease(name);
        if store.is_null() {
            return false;
        }
        CFRelease(store);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn construction_is_lazy_and_startup_failures_are_errors() {
        let client = LazyClient::<()>::new(|| panic!("must not run on construction"));
        assert!(client.value.get().is_none());
        assert_eq!(
            initialize::<()>(|| Err("failed".into())).unwrap_err(),
            "failed"
        );
        assert!(initialize::<()>(|| panic!("worker stopped"))
            .unwrap_err()
            .contains("HTTP runtime"));
    }
}
