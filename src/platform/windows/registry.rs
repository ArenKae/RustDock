use std::io;

use ::windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR,
};
use ::windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_EXPAND_SZ,
    REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW,
    RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use ::windows::core::{HSTRING, PCWSTR};

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const APPROVED_KEY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";
const READ_ATTEMPTS: usize = 3;

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

impl Key {
    fn open(path: &str, access: REG_SAM_FLAGS) -> io::Result<Option<Self>> {
        let mut key = HKEY::default();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                &HSTRING::from(path),
                None,
                access,
                &mut key,
            )
        };
        if status == ERROR_SUCCESS {
            Ok(Some(Self(key)))
        } else if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
            Ok(None)
        } else {
            Err(os_error(status))
        }
    }

    fn create(path: &str) -> io::Result<Self> {
        let mut key = HKEY::default();
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                &HSTRING::from(path),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE | KEY_QUERY_VALUE,
                None,
                &mut key,
                None,
            )
        };
        if status == ERROR_SUCCESS {
            Ok(Self(key))
        } else {
            Err(os_error(status))
        }
    }

    fn read(&self, name: &str) -> io::Result<Option<(REG_VALUE_TYPE, Vec<u8>)>> {
        let name = HSTRING::from(name);
        for _ in 0..READ_ATTEMPTS {
            let mut kind = REG_VALUE_TYPE(0);
            let mut size = 0u32;
            let status = unsafe {
                RegQueryValueExW(self.0, &name, None, Some(&mut kind), None, Some(&mut size))
            };
            if status == ERROR_FILE_NOT_FOUND {
                return Ok(None);
            }
            if status != ERROR_SUCCESS && status != ERROR_MORE_DATA {
                return Err(os_error(status));
            }
            let mut data = vec![0u8; size as usize];
            let status = unsafe {
                RegQueryValueExW(
                    self.0,
                    &name,
                    None,
                    Some(&mut kind),
                    Some(data.as_mut_ptr()),
                    Some(&mut size),
                )
            };
            if status == ERROR_MORE_DATA {
                continue;
            }
            if status != ERROR_SUCCESS {
                return Err(os_error(status));
            }
            data.truncate(size as usize);
            return Ok(Some((kind, data)));
        }
        Err(io::Error::other("the registry value kept changing size"))
    }

    fn write_string(&self, name: &str, value: &str) -> io::Result<()> {
        let bytes = encode_string(value);
        let status =
            unsafe { RegSetValueExW(self.0, &HSTRING::from(name), None, REG_SZ, Some(&bytes)) };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(os_error(status))
        }
    }

    fn delete(&self, name: &str) -> io::Result<()> {
        let status = unsafe { RegDeleteValueW(self.0, &HSTRING::from(name)) };
        if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(os_error(status))
        }
    }
}

pub fn run_command(name: &str) -> io::Result<Option<String>> {
    let Some(key) = Key::open(RUN_KEY, KEY_QUERY_VALUE)? else {
        return Ok(None);
    };
    Ok(key.read(name)?.and_then(|(kind, data)| {
        (kind == REG_SZ || kind == REG_EXPAND_SZ).then(|| decode_string(&data))
    }))
}

pub fn set_run_command(name: &str, command: &str) -> io::Result<()> {
    Key::create(RUN_KEY)?.write_string(name, command)
}

pub fn remove_run_command(name: &str) -> io::Result<()> {
    match Key::open(RUN_KEY, KEY_SET_VALUE)? {
        Some(key) => key.delete(name),
        None => Ok(()),
    }
}

pub fn startup_approval(name: &str) -> io::Result<Option<Vec<u8>>> {
    let Some(key) = Key::open(APPROVED_KEY, KEY_QUERY_VALUE)? else {
        return Ok(None);
    };
    Ok(key.read(name)?.map(|(_, data)| data))
}

pub fn clear_startup_approval(name: &str) -> io::Result<()> {
    match Key::open(APPROVED_KEY, KEY_SET_VALUE)? {
        Some(key) => key.delete(name),
        None => Ok(()),
    }
}

fn os_error(status: WIN32_ERROR) -> io::Error {
    io::Error::from_raw_os_error(status.0 as i32)
}

fn encode_string(value: &str) -> Vec<u8> {
    value
        .encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn decode_string(data: &[u8]) -> String {
    let units: Vec<u16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|unit| *unit != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_round_trip_through_the_registry_encoding() {
        let text = "\"C:\\Program Files\\Rust Dock\\rustdock.exe\" --config \"D:\\é\\c.json\"";
        let bytes = encode_string(text);
        assert_eq!(bytes.len(), (text.encode_utf16().count() + 1) * 2);
        assert_eq!(&bytes[bytes.len() - 2..], &[0, 0]);
        assert_eq!(decode_string(&bytes), text);
    }

    #[test]
    fn decoding_stops_at_the_first_terminator() {
        let mut bytes = encode_string("first");
        bytes.extend(encode_string("second"));
        assert_eq!(decode_string(&bytes), "first");
        assert_eq!(decode_string(&[]), "");
    }

    #[test]
    #[ignore = "writes a temporary value under HKCU\\...\\Run and removes it"]
    fn a_run_value_can_be_written_read_and_removed() {
        let name = format!("RustDock.test.{}", std::process::id());
        let command = "\"C:\\does\\not\\exist.exe\" --test";
        assert_eq!(run_command(&name).unwrap(), None);
        set_run_command(&name, command).unwrap();
        assert_eq!(run_command(&name).unwrap().as_deref(), Some(command));
        remove_run_command(&name).unwrap();
        assert_eq!(run_command(&name).unwrap(), None);
        remove_run_command(&name).unwrap();
        clear_startup_approval(&name).unwrap();
    }
}
