use std::io;
use std::path::Path;

use crate::platform::windows::registry;

pub const DEFAULT_VALUE_NAME: &str = "RustDock";

pub trait StartupStore {
    fn command(&self, name: &str) -> io::Result<Option<String>>;
    fn approval(&self, name: &str) -> io::Result<Option<Vec<u8>>>;
    fn set_command(&mut self, name: &str, command: &str) -> io::Result<()>;
    fn remove_command(&mut self, name: &str) -> io::Result<()>;
    fn clear_approval(&mut self, name: &str) -> io::Result<()>;
}

pub struct RegistryStore;

impl StartupStore for RegistryStore {
    fn command(&self, name: &str) -> io::Result<Option<String>> {
        registry::run_command(name)
    }

    fn approval(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        registry::startup_approval(name)
    }

    fn set_command(&mut self, name: &str, command: &str) -> io::Result<()> {
        registry::set_run_command(name, command)
    }

    fn remove_command(&mut self, name: &str) -> io::Result<()> {
        registry::remove_run_command(name)
    }

    fn clear_approval(&mut self, name: &str) -> io::Result<()> {
        registry::clear_startup_approval(name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AutostartState {
    Off,
    On,
    OnForAnotherCopy { registered: String },
    DisabledInWindows,
}

impl AutostartState {
    pub fn is_on(&self) -> bool {
        matches!(self, Self::On | Self::OnForAnotherCopy { .. })
    }

    pub fn note(&self) -> String {
        match self {
            Self::DisabledInWindows => {
                "Windows has RustDock turned off in Settings > Apps > Startup. Switching this on turns it back on."
                    .to_owned()
            }
            Self::OnForAnotherCopy { registered } => format!(
                "Windows starts a different copy of RustDock ({registered}). Switch this off and on to start this copy instead."
            ),
            Self::Off | Self::On => String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Autostart {
    value_name: String,
    command: String,
}

impl Autostart {
    pub fn new(exe: &Path, config: Option<&Path>) -> Self {
        let mut command = quoted(exe);
        let value_name = match config {
            Some(config) => {
                command.push_str(" --config ");
                command.push_str(&quoted(config));
                format!("{DEFAULT_VALUE_NAME}.{:016x}", stable_hash(config))
            }
            None => DEFAULT_VALUE_NAME.to_owned(),
        };
        Self {
            value_name,
            command,
        }
    }

    pub fn value_name(&self) -> &str {
        &self.value_name
    }

    pub fn command(&self) -> &str {
        &self.command
    }

    pub fn state(&self, store: &dyn StartupStore) -> io::Result<AutostartState> {
        let Some(registered) = store.command(&self.value_name)? else {
            return Ok(AutostartState::Off);
        };
        if disabled_in_windows(store.approval(&self.value_name)?.as_deref()) {
            return Ok(AutostartState::DisabledInWindows);
        }
        if registered.trim().eq_ignore_ascii_case(self.command.trim()) {
            Ok(AutostartState::On)
        } else {
            Ok(AutostartState::OnForAnotherCopy { registered })
        }
    }

    pub fn enable(&self, store: &mut dyn StartupStore) -> io::Result<()> {
        store.set_command(&self.value_name, &self.command)?;
        store.clear_approval(&self.value_name)
    }

    pub fn disable(&self, store: &mut dyn StartupStore) -> io::Result<()> {
        store.remove_command(&self.value_name)?;
        store.clear_approval(&self.value_name)
    }
}

fn quoted(path: &Path) -> String {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    format!("\"{}\"", absolute.display())
}

// StartupApproved\Run holds 12 bytes per entry. Windows writes an even first byte (02, 06) for an
// entry that may start and an odd one (03, 07) once the user switched it off in Task Manager or
// Settings; no value at all means approved.
fn disabled_in_windows(approval: Option<&[u8]>) -> bool {
    approval.is_some_and(|data| data.first().is_some_and(|first| first & 1 == 1))
}

// FNV-1a over the lowercase absolute path. The value name is stored in the registry, so unlike
// the standard library's hashers this must give the same answer in every build.
fn stable_hash(path: &Path) -> u64 {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    fnv1a(&absolute.to_string_lossy().to_lowercase())
}

fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;

    use super::*;

    #[derive(Default)]
    struct MemoryStore {
        commands: HashMap<String, String>,
        approvals: HashMap<String, Vec<u8>>,
        failing: bool,
    }

    impl MemoryStore {
        fn fail_if_needed(&self) -> io::Result<()> {
            if self.failing {
                Err(io::Error::from(io::ErrorKind::PermissionDenied))
            } else {
                Ok(())
            }
        }
    }

    impl StartupStore for MemoryStore {
        fn command(&self, name: &str) -> io::Result<Option<String>> {
            self.fail_if_needed()?;
            Ok(self.commands.get(name).cloned())
        }

        fn approval(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
            self.fail_if_needed()?;
            Ok(self.approvals.get(name).cloned())
        }

        fn set_command(&mut self, name: &str, command: &str) -> io::Result<()> {
            self.fail_if_needed()?;
            self.commands.insert(name.to_owned(), command.to_owned());
            Ok(())
        }

        fn remove_command(&mut self, name: &str) -> io::Result<()> {
            self.fail_if_needed()?;
            self.commands.remove(name);
            Ok(())
        }

        fn clear_approval(&mut self, name: &str) -> io::Result<()> {
            self.fail_if_needed()?;
            self.approvals.remove(name);
            Ok(())
        }
    }

    fn exe() -> PathBuf {
        PathBuf::from("C:\\Apps\\Rust Dock\\rustdock.exe")
    }

    #[test]
    fn the_default_config_uses_the_plain_name_and_a_quoted_command() {
        let autostart = Autostart::new(&exe(), None);
        assert_eq!(autostart.value_name(), "RustDock");
        assert_eq!(autostart.command(), "\"C:\\Apps\\Rust Dock\\rustdock.exe\"");
    }

    #[test]
    fn a_custom_config_gets_its_own_name_and_is_passed_on() {
        let config = PathBuf::from("D:\\Portable\\My Dock\\config.json");
        let autostart = Autostart::new(&exe(), Some(&config));
        assert!(autostart.value_name().starts_with("RustDock."));
        assert_eq!(autostart.value_name().len(), "RustDock.".len() + 16);
        assert_eq!(
            autostart.command(),
            "\"C:\\Apps\\Rust Dock\\rustdock.exe\" --config \"D:\\Portable\\My Dock\\config.json\""
        );
        let other = Autostart::new(&exe(), Some(Path::new("D:\\Portable\\Other\\config.json")));
        assert_ne!(other.value_name(), autostart.value_name());
        let same_in_other_case = Autostart::new(
            &exe(),
            Some(Path::new("d:\\portable\\my dock\\CONFIG.JSON")),
        );
        assert_eq!(same_in_other_case.value_name(), autostart.value_name());
    }

    #[test]
    fn the_hash_behind_the_value_name_never_changes() {
        assert_eq!(fnv1a(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a("a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a("foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn nothing_registered_means_off() {
        let store = MemoryStore::default();
        assert_eq!(
            Autostart::new(&exe(), None).state(&store).unwrap(),
            AutostartState::Off
        );
    }

    #[test]
    fn enabling_registers_this_copy_and_disabling_removes_it() {
        let autostart = Autostart::new(&exe(), None);
        let mut store = MemoryStore::default();
        autostart.enable(&mut store).unwrap();
        assert_eq!(autostart.state(&store).unwrap(), AutostartState::On);
        assert!(autostart.state(&store).unwrap().is_on());
        autostart.disable(&mut store).unwrap();
        assert_eq!(autostart.state(&store).unwrap(), AutostartState::Off);
        assert!(store.commands.is_empty());
    }

    #[test]
    fn the_registered_command_is_compared_without_regard_to_case() {
        let autostart = Autostart::new(&exe(), None);
        let mut store = MemoryStore::default();
        store.commands.insert(
            "RustDock".to_owned(),
            "\"c:\\apps\\rust dock\\RUSTDOCK.EXE\"  ".to_owned(),
        );
        assert_eq!(autostart.state(&store).unwrap(), AutostartState::On);
    }

    #[test]
    fn another_copy_counts_as_on_but_carries_a_note() {
        let autostart = Autostart::new(&exe(), None);
        let mut store = MemoryStore::default();
        store.commands.insert(
            "RustDock".to_owned(),
            "\"D:\\old\\rustdock.exe\"".to_owned(),
        );
        let state = autostart.state(&store).unwrap();
        assert!(state.is_on());
        assert!(state.note().contains("D:\\old\\rustdock.exe"));
        autostart.enable(&mut store).unwrap();
        assert_eq!(autostart.state(&store).unwrap(), AutostartState::On);
        assert_eq!(AutostartState::On.note(), "");
    }

    #[test]
    fn an_entry_switched_off_in_windows_reads_as_off_until_enabled_here() {
        let autostart = Autostart::new(&exe(), None);
        let mut store = MemoryStore::default();
        autostart.enable(&mut store).unwrap();
        let mut disabled = vec![0x03, 0, 0, 0];
        disabled.extend([0u8; 8]);
        store.approvals.insert("RustDock".to_owned(), disabled);
        let state = autostart.state(&store).unwrap();
        assert_eq!(state, AutostartState::DisabledInWindows);
        assert!(!state.is_on());
        assert!(state.note().contains("Startup"));

        autostart.enable(&mut store).unwrap();
        assert_eq!(autostart.state(&store).unwrap(), AutostartState::On);
        assert!(store.approvals.is_empty());
    }

    #[test]
    fn approval_bytes_follow_the_windows_convention() {
        assert!(!disabled_in_windows(None));
        assert!(!disabled_in_windows(Some(&[])));
        assert!(!disabled_in_windows(Some(&[0x02, 0, 0, 0])));
        assert!(!disabled_in_windows(Some(&[0x06, 0, 0, 0])));
        assert!(disabled_in_windows(Some(&[0x03, 0, 0, 0])));
        assert!(disabled_in_windows(Some(&[0x07, 0, 0, 0])));
    }

    #[test]
    fn registry_failures_are_reported_not_hidden() {
        let autostart = Autostart::new(&exe(), None);
        let mut store = MemoryStore {
            failing: true,
            ..MemoryStore::default()
        };
        assert!(autostart.state(&store).is_err());
        assert!(autostart.enable(&mut store).is_err());
        assert!(autostart.disable(&mut store).is_err());
    }
}
