use crate::inhibitor::SleepInhibitor;
use crate::state::InhibitMode;
use std::ffi::c_void;

type CFStringRef = *const c_void;
type CFAllocatorRef = *const c_void;
type CFIndex = isize;
type CFStringEncoding = u32;
type IOPMAssertionID = u32;
type IOPMAssertionLevel = u32;
type IOReturn = i32;

const K_CF_STRING_ENCODING_UTF8: CFStringEncoding = 0x0800_0100;
const K_IOPM_ASSERTION_LEVEL_ON: IOPMAssertionLevel = 255;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithBytes(
        alloc: CFAllocatorRef,
        bytes: *const u8,
        num_bytes: CFIndex,
        encoding: CFStringEncoding,
        is_external_representation: u8,
    ) -> CFStringRef;
    fn CFRelease(cf: *const c_void);
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(
        assertion_type: CFStringRef,
        assertion_level: IOPMAssertionLevel,
        assertion_name: CFStringRef,
        assertion_id: *mut IOPMAssertionID,
    ) -> IOReturn;
    fn IOPMAssertionRelease(assertion_id: IOPMAssertionID) -> IOReturn;
}

struct CfString(CFStringRef);

impl CfString {
    fn new(s: &str) -> Option<Self> {
        let ptr = unsafe {
            CFStringCreateWithBytes(
                std::ptr::null(),
                s.as_ptr(),
                s.len() as CFIndex,
                K_CF_STRING_ENCODING_UTF8,
                0,
            )
        };
        if ptr.is_null() { None } else { Some(Self(ptr)) }
    }
}

impl Drop for CfString {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) };
    }
}

pub struct MacOsInhibitor {
    assertion_id: Option<IOPMAssertionID>,
    active_mode: Option<InhibitMode>,
}

impl MacOsInhibitor {
    pub fn new() -> Self {
        Self {
            assertion_id: None,
            active_mode: None,
        }
    }

    fn release(&mut self) {
        if let Some(id) = self.assertion_id.take() {
            unsafe {
                IOPMAssertionRelease(id);
            }
        }
        self.active_mode = None;
    }
}

impl SleepInhibitor for MacOsInhibitor {
    fn apply(&mut self, active: bool, mode: InhibitMode) {
        if !active {
            self.release();
            return;
        }
        if self.active_mode == Some(mode) && self.assertion_id.is_some() {
            return;
        }
        self.release();

        let kind_str = match mode {
            InhibitMode::DisplayAndSystem => "PreventUserIdleDisplaySleep",
            InhibitMode::SystemOnly => "PreventUserIdleSystemSleep",
        };
        let Some(kind) = CfString::new(kind_str) else {
            return;
        };
        let Some(reason) = CfString::new("Keep-Awake active") else {
            return;
        };

        let mut id: IOPMAssertionID = 0;
        let rc = unsafe {
            IOPMAssertionCreateWithName(kind.0, K_IOPM_ASSERTION_LEVEL_ON, reason.0, &mut id)
        };
        if rc == 0 {
            self.assertion_id = Some(id);
            self.active_mode = Some(mode);
        }
    }

    fn is_active(&self) -> bool {
        self.assertion_id.is_some()
    }

    fn backend_summary(&self) -> String {
        if self.assertion_id.is_some() {
            "iokit".into()
        } else {
            String::new()
        }
    }
}

impl Drop for MacOsInhibitor {
    fn drop(&mut self) {
        self.release();
    }
}
