use std::io;

use ::windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, VARIANT_FALSE, VARIANT_TRUE,
};
use ::windows::Win32::Security::Authentication::Identity::{GetUserNameExW, NameSamCompatible};
use ::windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use ::windows::Win32::System::TaskScheduler::{
    IExecAction, ILogonTrigger, IRegisteredTask, ITaskFolder, ITaskService, TASK_ACTION_EXEC,
    TASK_ACTION_TYPE, TASK_CREATE_OR_UPDATE, TASK_LOGON_INTERACTIVE_TOKEN, TASK_RUNLEVEL_LUA,
    TASK_TRIGGER_LOGON, TaskScheduler,
};
use ::windows::Win32::System::Variant::VARIANT;
use ::windows::core::{BSTR, HRESULT, Interface, PWSTR};

const PRIORITY: i32 = 4;
const NO_TIME_LIMIT: &str = "PT0S";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub path: String,
    pub arguments: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegisteredTask {
    pub enabled: bool,
    pub program: Option<Program>,
}

pub fn logon_task(name: &str) -> io::Result<Option<RegisteredTask>> {
    let Some(task) = find(&root_folder()?, name)? else {
        return Ok(None);
    };
    let enabled = unsafe { task.Enabled()? }.as_bool();
    Ok(Some(RegisteredTask {
        enabled,
        program: first_program(&task)?,
    }))
}

pub fn register_logon_task(name: &str, description: &str, program: &Program) -> io::Result<()> {
    let user = BSTR::from(current_user()?);
    let service = connect()?;
    unsafe {
        let definition = service.NewTask(0)?;
        definition
            .RegistrationInfo()?
            .SetDescription(&BSTR::from(description))?;

        let principal = definition.Principal()?;
        principal.SetUserId(&user)?;
        principal.SetLogonType(TASK_LOGON_INTERACTIVE_TOKEN)?;
        principal.SetRunLevel(TASK_RUNLEVEL_LUA)?;

        let settings = definition.Settings()?;
        settings.SetPriority(PRIORITY)?;
        settings.SetExecutionTimeLimit(&BSTR::from(NO_TIME_LIMIT))?;
        settings.SetDisallowStartIfOnBatteries(VARIANT_FALSE)?;
        settings.SetStopIfGoingOnBatteries(VARIANT_FALSE)?;
        settings.SetEnabled(VARIANT_TRUE)?;

        let trigger: ILogonTrigger = definition.Triggers()?.Create(TASK_TRIGGER_LOGON)?.cast()?;
        trigger.SetUserId(&user)?;

        let action: IExecAction = definition.Actions()?.Create(TASK_ACTION_EXEC)?.cast()?;
        action.SetPath(&BSTR::from(program.path.as_str()))?;
        action.SetArguments(&BSTR::from(program.arguments.as_str()))?;

        let none = VARIANT::default();
        service
            .GetFolder(&BSTR::from("\\"))?
            .RegisterTaskDefinition(
                &BSTR::from(name),
                &definition,
                TASK_CREATE_OR_UPDATE.0,
                &none,
                &none,
                TASK_LOGON_INTERACTIVE_TOKEN,
                &none,
            )?;
    }
    Ok(())
}

pub fn delete_task(name: &str) -> io::Result<()> {
    match unsafe { root_folder()?.DeleteTask(&BSTR::from(name), 0) } {
        Ok(()) => Ok(()),
        Err(error) if is_missing(error.code()) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn connect() -> io::Result<ITaskService> {
    let service: ITaskService =
        unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)? };
    let none = VARIANT::default();
    unsafe { service.Connect(&none, &none, &none, &none)? };
    Ok(service)
}

fn root_folder() -> io::Result<ITaskFolder> {
    Ok(unsafe { connect()?.GetFolder(&BSTR::from("\\"))? })
}

fn find(folder: &ITaskFolder, name: &str) -> io::Result<Option<IRegisteredTask>> {
    match unsafe { folder.GetTask(&BSTR::from(name)) } {
        Ok(task) => Ok(Some(task)),
        Err(error) if is_missing(error.code()) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn first_program(task: &IRegisteredTask) -> io::Result<Option<Program>> {
    let actions = unsafe { task.Definition()?.Actions()? };
    let mut count = 0;
    unsafe { actions.Count(&mut count)? };
    for index in 1..=count {
        let action = unsafe { actions.get_Item(index)? };
        let mut kind = TASK_ACTION_TYPE::default();
        unsafe { action.Type(&mut kind)? };
        if kind != TASK_ACTION_EXEC {
            continue;
        }
        let exec: IExecAction = action.cast()?;
        let mut path = BSTR::new();
        let mut arguments = BSTR::new();
        unsafe {
            exec.Path(&mut path)?;
            exec.Arguments(&mut arguments)?;
        }
        return Ok(Some(Program {
            path: path.to_string(),
            arguments: arguments.to_string(),
        }));
    }
    Ok(None)
}

fn current_user() -> io::Result<String> {
    let mut size = 0u32;
    let _ = unsafe { GetUserNameExW(NameSamCompatible, None, &mut size) };
    if size == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut buffer = vec![0u16; size as usize];
    let target = PWSTR(buffer.as_mut_ptr());
    if !unsafe { GetUserNameExW(NameSamCompatible, Some(target), &mut size) } {
        return Err(io::Error::last_os_error());
    }
    buffer.truncate(size as usize);
    Ok(String::from_utf16_lossy(&buffer))
}

fn is_missing(code: HRESULT) -> bool {
    code == HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0)
        || code == HRESULT::from_win32(ERROR_PATH_NOT_FOUND.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::windows::com::Apartment;

    struct Cleanup<'a>(&'a str);

    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            let _ = delete_task(self.0);
        }
    }

    #[test]
    fn a_missing_task_is_recognized_by_its_error_code() {
        assert!(is_missing(HRESULT(0x8007_0002_u32 as i32)));
        assert!(is_missing(HRESULT(0x8007_0003_u32 as i32)));
        assert!(!is_missing(HRESULT(0x8007_0005_u32 as i32)));
    }

    #[test]
    #[ignore = "registers a temporary logon task in Task Scheduler and deletes it"]
    fn a_logon_task_can_be_registered_read_disabled_and_deleted() {
        let _apartment = Apartment::initialize_single_threaded().unwrap();
        let name = format!("RustDock.test.{}", std::process::id());
        let _cleanup = Cleanup(&name);
        let program = Program {
            path: "C:\\does not\\exist.exe".to_owned(),
            arguments: "--config \"C:\\does not\\config.json\"".to_owned(),
        };
        assert_eq!(logon_task(&name).unwrap(), None);

        register_logon_task(&name, "test", &program).unwrap();
        assert_eq!(
            logon_task(&name).unwrap(),
            Some(RegisteredTask {
                enabled: true,
                program: Some(program.clone()),
            })
        );
        let task = find(&root_folder().unwrap(), &name).unwrap().unwrap();
        let xml = unsafe { task.Xml() }.unwrap().to_string();
        let user = current_user().unwrap();
        for expected in [
            "<LogonType>InteractiveToken</LogonType>",
            "<Priority>4</Priority>",
            "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>",
            "<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>",
            "<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>",
            &format!("<UserId>{user}</UserId>"),
        ] {
            assert!(xml.contains(expected), "{expected} missing from {xml}");
        }
        assert!(xml.contains("<LogonTrigger>"), "{xml}");
        assert!(!xml.contains("<Delay>"), "{xml}");
        assert!(!xml.contains("HighestAvailable"), "{xml}");

        unsafe { task.SetEnabled(VARIANT_FALSE) }.unwrap();
        assert!(!logon_task(&name).unwrap().unwrap().enabled);
        register_logon_task(&name, "test", &program).unwrap();
        assert!(logon_task(&name).unwrap().unwrap().enabled);

        delete_task(&name).unwrap();
        assert_eq!(logon_task(&name).unwrap(), None);
        delete_task(&name).unwrap();
    }
}
