//! Shared Windows COM + Media Foundation lifetime guard for MF encoders.
use crate::{Error, Result};
use windows::Win32::{
    Foundation::{RPC_E_CHANGED_MODE, S_FALSE, S_OK},
    Media::MediaFoundation::{MF_VERSION, MFSTARTUP_NOSOCKET, MFShutdown, MFStartup},
    System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
};

pub(crate) fn check_hr(operation: &'static str, err: windows::core::Error) -> Error {
    Error::Platform { operation, status: err.code().0 }
}

/// RAII guard that initializes COM (if not already initialized on this thread) and Media Foundation.
pub(crate) struct MfSession {
    com_owned: bool,
}

impl MfSession {
    pub(crate) fn start() -> Result<Self> {
        // SAFETY: CoInitializeEx takes null reserved pointer and a valid COINIT apartment flag.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let com_owned = if hr == S_OK || hr == S_FALSE {
            true
        } else if hr == RPC_E_CHANGED_MODE {
            false
        } else {
            return Err(Error::Platform { operation: "CoInitializeEx", status: hr.0 });
        };
        // SAFETY: MFStartup is ref-counted by Windows and paired with MFShutdown in Drop.
        if let Err(err) = unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) } {
            if com_owned {
                // SAFETY: paired with the successful CoInitializeEx on this thread above.
                unsafe { CoUninitialize() };
            }
            return Err(check_hr("MFStartup", err));
        }
        Ok(Self { com_owned })
    }
}

impl Drop for MfSession {
    fn drop(&mut self) {
        // SAFETY: paired with MFStartup in Self::start.
        let _ = unsafe { MFShutdown() };
        if self.com_owned {
            // SAFETY: paired with CoInitializeEx in Self::start on the same thread.
            unsafe { CoUninitialize() };
        }
    }
}
