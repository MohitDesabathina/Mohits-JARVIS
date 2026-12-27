//! Stops the computer from sleeping by itself. The screen may still turn off.

/// Keeps the computer awake until dropped, or until the app ends for any reason.
/// It can't stop sleep that a person starts, such as closing the lid.
#[cfg(windows)]
pub struct Awake(::windows::Win32::Foundation::HANDLE);

// SAFETY: a power request belongs to the process, not to the thread that made it.
#[cfg(windows)]
unsafe impl Send for Awake {}

#[cfg(windows)]
impl Awake {
    pub fn start() -> Result<Self, String> {
        use ::windows::Win32::System::Power::{
            PowerCreateRequest, PowerRequestSystemRequired, PowerSetRequest,
        };
        use ::windows::Win32::System::Threading::{
            POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
        };
        let mut reason: Vec<u16> = "JARVIS is set to keep this PC awake\0".encode_utf16().collect();
        let context = REASON_CONTEXT {
            Version: 0,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 {
                SimpleReasonString: ::windows::core::PWSTR(reason.as_mut_ptr()),
            },
        };
        // SAFETY: Windows copies the null-ended text during the first call. The value
        // owns the handle from then on, so a failed second call still closes it.
        unsafe {
            let request = Self(PowerCreateRequest(&raw const context).map_err(|e| e.message())?);
            PowerSetRequest(request.0, PowerRequestSystemRequired).map_err(|e| e.message())?;
            Ok(request)
        }
    }
}

#[cfg(windows)]
impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: this is the only owner. Closing the last handle ends the request.
        let _ = unsafe { ::windows::Win32::Foundation::CloseHandle(self.0) };
    }
}

#[cfg(not(windows))]
pub struct Awake;

#[cfg(not(windows))]
impl Awake {
    pub fn start() -> Result<Self, String> {
        Err("I can't keep this system awake yet.".into())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use ::windows::Win32::System::Power::{
        CallNtPowerInformation, ES_SYSTEM_REQUIRED, SystemExecutionState,
    };

    #[test]
    fn windows_reports_that_it_must_stay_awake() {
        let awake = Awake::start().expect("a power request");
        let mut state = 0_u32;
        // SAFETY: the output is a live u32 and its size is given.
        let status = unsafe {
            CallNtPowerInformation(SystemExecutionState, None, 0, Some((&raw mut state).cast()), 4)
        };
        assert!(status.is_ok());
        assert_ne!(state & ES_SYSTEM_REQUIRED.0, 0);
        drop(awake);
    }
}
