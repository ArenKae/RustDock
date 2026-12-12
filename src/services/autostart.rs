use std::io;
use std::path::Path;

use crate::platform::windows::scheduler::{self, Program, RegisteredTask};

pub const DEFAULT_TASK_NAME: &str = "RustDock";
const DESCRIPTION: &str = "Starts RustDock when you sign in. Created and removed by the \"Start with Windows\" switch in the dock settings.";

pub trait TaskStore {
    fn task(&self, name: &str) -> io::Result<Option<RegisteredTask>>;
    fn register(&mut self, name: &str, program: &Program) -> io::Result<()>;
    fn delete(&mut self, name: &str) -> io::Result<()>;
}

pub struct SchedulerStore;

impl TaskStore for SchedulerStore {
    fn task(&self, name: &str) -> io::Result<Option<RegisteredTask>> {
        scheduler::logon_task(name)
    }

    fn register(&mut self, name: &str, program: &Program) -> io::Result<()> {
        scheduler::register_logon_task(name, DESCRIPTION, program)
    }

    fn delete(&mut self, name: &str) -> io::Result<()> {
        scheduler::delete_task(name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AutostartState {
    Off,
    On,
    OnForAnotherCopy { registered: String },
    DisabledInScheduler,
}

impl AutostartState {
    pub fn is_on(&self) -> bool {
        matches!(self, Self::On | Self::OnForAnotherCopy { .. })
    }

    pub fn note(&self) -> String {
        match self {
            Self::DisabledInScheduler => {
                "The RustDock task is disabled in Task Scheduler. Switching this on enables it again."
                    .to_owned()
            }
            Self::OnForAnotherCopy { registered } if registered.is_empty() => {
                "The RustDock task in Task Scheduler starts no program. Switch this off and on to start this copy instead."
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
    task_name: String,
    program: Program,
}

impl Autostart {
    pub fn new(exe: &Path, config: Option<&Path>) -> Self {
        let (task_name, arguments) = match config {
            Some(config) => (
                format!("{DEFAULT_TASK_NAME}.{:016x}", stable_hash(config)),
                format!("--config {}", quoted(config)),
            ),
            None => (DEFAULT_TASK_NAME.to_owned(), String::new()),
        };
        Self {
            task_name,
            program: Program {
                path: absolute(exe),
                arguments,
            },
        }
    }

    pub fn task_name(&self) -> &str {
        &self.task_name
    }

    pub fn command(&self) -> String {
        command_line(&self.program)
    }

    pub fn state(&self, store: &dyn TaskStore) -> io::Result<AutostartState> {
        let Some(task) = store.task(&self.task_name)? else {
            return Ok(AutostartState::Off);
        };
        if !task.enabled {
            return Ok(AutostartState::DisabledInScheduler);
        }
        match task.program {
            Some(program) if same_program(&program, &self.program) => Ok(AutostartState::On),
            Some(program) => Ok(AutostartState::OnForAnotherCopy {
                registered: command_line(&program),
            }),
            None => Ok(AutostartState::OnForAnotherCopy {
                registered: String::new(),
            }),
        }
    }

    pub fn enable(&self, store: &mut dyn TaskStore) -> io::Result<()> {
        store.register(&self.task_name, &self.program)
    }

    pub fn disable(&self, store: &mut dyn TaskStore) -> io::Result<()> {
        store.delete(&self.task_name)
    }
}

fn absolute(path: &Path) -> String {
    std::path::absolute(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .display()
        .to_string()
}

fn quoted(path: &Path) -> String {
    format!("\"{}\"", absolute(path))
}

fn command_line(program: &Program) -> String {
    let path = format!("\"{}\"", unquoted(&program.path));
    match program.arguments.trim() {
        "" => path,
        arguments => format!("{path} {arguments}"),
    }
}

fn unquoted(path: &str) -> &str {
    path.trim().trim_matches('"')
}

fn same_program(registered: &Program, wanted: &Program) -> bool {
    unquoted(&registered.path).to_lowercase() == unquoted(&wanted.path).to_lowercase()
        && registered.arguments.trim().to_lowercase() == wanted.arguments.trim().to_lowercase()
}

// FNV-1a over the lowercase absolute path. The task name is stored in Task Scheduler, so unlike
// the standard library's hashers this must give the same answer in every build.
fn stable_hash(path: &Path) -> u64 {
    fnv1a(&absolute(path).to_lowercase())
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
        tasks: HashMap<String, RegisteredTask>,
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

        fn put(&mut self, enabled: bool, path: &str, arguments: &str) {
            self.tasks.insert(
                DEFAULT_TASK_NAME.to_owned(),
                RegisteredTask {
                    enabled,
                    program: Some(Program {
                        path: path.to_owned(),
                        arguments: arguments.to_owned(),
                    }),
                },
            );
        }
    }

    impl TaskStore for MemoryStore {
        fn task(&self, name: &str) -> io::Result<Option<RegisteredTask>> {
            self.fail_if_needed()?;
            Ok(self.tasks.get(name).cloned())
        }

        fn register(&mut self, name: &str, program: &Program) -> io::Result<()> {
            self.fail_if_needed()?;
            self.tasks.insert(
                name.to_owned(),
                RegisteredTask {
                    enabled: true,
                    program: Some(program.clone()),
                },
            );
            Ok(())
        }

        fn delete(&mut self, name: &str) -> io::Result<()> {
            self.fail_if_needed()?;
            self.tasks.remove(name);
            Ok(())
        }
    }

    fn exe() -> PathBuf {
        PathBuf::from("C:\\Apps\\Rust Dock\\rustdock.exe")
    }

    #[test]
    fn the_default_config_uses_the_plain_name_and_no_arguments() {
        let autostart = Autostart::new(&exe(), None);
        assert_eq!(autostart.task_name(), "RustDock");
        assert_eq!(autostart.program.path, "C:\\Apps\\Rust Dock\\rustdock.exe");
        assert_eq!(autostart.program.arguments, "");
        assert_eq!(autostart.command(), "\"C:\\Apps\\Rust Dock\\rustdock.exe\"");
    }

    #[test]
    fn a_custom_config_gets_its_own_name_and_is_passed_on() {
        let config = PathBuf::from("D:\\Portable\\My Dock\\config.json");
        let autostart = Autostart::new(&exe(), Some(&config));
        assert!(autostart.task_name().starts_with("RustDock."));
        assert_eq!(autostart.task_name().len(), "RustDock.".len() + 16);
        assert_eq!(
            autostart.program.arguments,
            "--config \"D:\\Portable\\My Dock\\config.json\""
        );
        assert_eq!(
            autostart.command(),
            "\"C:\\Apps\\Rust Dock\\rustdock.exe\" --config \"D:\\Portable\\My Dock\\config.json\""
        );
        let other = Autostart::new(&exe(), Some(Path::new("D:\\Portable\\Other\\config.json")));
        assert_ne!(other.task_name(), autostart.task_name());
        let same_in_other_case = Autostart::new(
            &exe(),
            Some(Path::new("d:\\portable\\my dock\\CONFIG.JSON")),
        );
        assert_eq!(same_in_other_case.task_name(), autostart.task_name());
    }

    #[test]
    fn the_hash_behind_the_task_name_never_changes() {
        assert_eq!(fnv1a(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a("a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a("foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn no_task_means_off() {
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
        assert_eq!(
            store.tasks["RustDock"].program.as_ref().unwrap().path,
            "C:\\Apps\\Rust Dock\\rustdock.exe"
        );
        autostart.disable(&mut store).unwrap();
        assert_eq!(autostart.state(&store).unwrap(), AutostartState::Off);
        assert!(store.tasks.is_empty());
        autostart.disable(&mut store).unwrap();
    }

    #[test]
    fn the_registered_program_is_compared_without_regard_to_case_quotes_or_spacing() {
        let config = PathBuf::from("D:\\Dock\\config.json");
        let autostart = Autostart::new(&exe(), Some(&config));
        let mut store = MemoryStore::default();
        store.tasks.insert(
            autostart.task_name().to_owned(),
            RegisteredTask {
                enabled: true,
                program: Some(Program {
                    path: " \"c:\\apps\\rust dock\\RUSTDOCK.EXE\"".to_owned(),
                    arguments: "--CONFIG \"d:\\dock\\config.json\"  ".to_owned(),
                }),
            },
        );
        assert_eq!(autostart.state(&store).unwrap(), AutostartState::On);
    }

    #[test]
    fn another_copy_counts_as_on_but_carries_a_note() {
        let autostart = Autostart::new(&exe(), None);
        let mut store = MemoryStore::default();
        store.put(true, "D:\\old\\rustdock.exe", "");
        let state = autostart.state(&store).unwrap();
        assert!(state.is_on());
        assert_eq!(
            state,
            AutostartState::OnForAnotherCopy {
                registered: "\"D:\\old\\rustdock.exe\"".to_owned()
            }
        );
        assert!(state.note().contains("D:\\old\\rustdock.exe"));
        autostart.enable(&mut store).unwrap();
        assert_eq!(autostart.state(&store).unwrap(), AutostartState::On);
        assert_eq!(AutostartState::On.note(), "");
    }

    #[test]
    fn the_same_program_with_other_arguments_is_another_copy() {
        let autostart = Autostart::new(&exe(), None);
        let mut store = MemoryStore::default();
        store.put(
            true,
            "C:\\Apps\\Rust Dock\\rustdock.exe",
            "--config \"D:\\x.json\"",
        );
        let state = autostart.state(&store).unwrap();
        assert!(matches!(state, AutostartState::OnForAnotherCopy { .. }));
        assert!(state.note().contains("--config"));
    }

    #[test]
    fn a_task_without_a_program_is_on_with_its_own_note() {
        let autostart = Autostart::new(&exe(), None);
        let mut store = MemoryStore::default();
        store.tasks.insert(
            "RustDock".to_owned(),
            RegisteredTask {
                enabled: true,
                program: None,
            },
        );
        let state = autostart.state(&store).unwrap();
        assert!(state.is_on());
        assert!(state.note().contains("starts no program"));
        autostart.enable(&mut store).unwrap();
        assert_eq!(autostart.state(&store).unwrap(), AutostartState::On);
    }

    #[test]
    fn a_task_disabled_in_task_scheduler_reads_as_off_until_enabled_here() {
        let autostart = Autostart::new(&exe(), None);
        let mut store = MemoryStore::default();
        store.put(false, "C:\\Apps\\Rust Dock\\rustdock.exe", "");
        let state = autostart.state(&store).unwrap();
        assert_eq!(state, AutostartState::DisabledInScheduler);
        assert!(!state.is_on());
        assert!(state.note().contains("Task Scheduler"));

        autostart.enable(&mut store).unwrap();
        assert_eq!(autostart.state(&store).unwrap(), AutostartState::On);
        assert!(store.tasks["RustDock"].enabled);
    }

    #[test]
    fn a_disabled_task_of_another_copy_reads_as_disabled() {
        let autostart = Autostart::new(&exe(), None);
        let mut store = MemoryStore::default();
        store.put(false, "D:\\old\\rustdock.exe", "");
        assert_eq!(
            autostart.state(&store).unwrap(),
            AutostartState::DisabledInScheduler
        );
    }

    #[test]
    fn other_tasks_are_never_read_or_changed() {
        let config = PathBuf::from("D:\\Dock\\config.json");
        let autostart = Autostart::new(&exe(), Some(&config));
        let mut store = MemoryStore::default();
        store.put(true, "C:\\Apps\\Rust Dock\\rustdock.exe", "");
        assert_eq!(autostart.state(&store).unwrap(), AutostartState::Off);
        autostart.enable(&mut store).unwrap();
        autostart.disable(&mut store).unwrap();
        assert_eq!(store.tasks.len(), 1);
        assert!(store.tasks.contains_key(DEFAULT_TASK_NAME));
    }

    #[test]
    fn scheduler_failures_are_reported_not_hidden() {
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
