use ::windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use ::windows::Win32::System::Threading::CreateMutexW;
use ::windows::core::{HSTRING, Result};

pub struct InstanceLock {
    handle: HANDLE,
}

pub enum Acquisition {
    Acquired(InstanceLock),
    AlreadyRunning,
}

pub fn acquire(name: &str) -> Result<Acquisition> {
    let handle = unsafe { CreateMutexW(None, false, &HSTRING::from(name))? };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe {
            let _ = CloseHandle(handle);
        }
        return Ok(Acquisition::AlreadyRunning);
    }
    Ok(Acquisition::Acquired(InstanceLock { handle }))
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}
