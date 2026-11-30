use std::fs::OpenOptions;
use std::io::{self, Write};

use ::windows::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE,
    STD_OUTPUT_HANDLE,
};

// A release build is a GUI program with no console of its own. When its output is redirected the
// standard handles are inherited and used as they are; otherwise the text goes to the console of
// the terminal that started it, if there is one.
pub fn stdout() -> Box<dyn Write> {
    stream(STD_OUTPUT_HANDLE)
}

pub fn stderr() -> Box<dyn Write> {
    stream(STD_ERROR_HANDLE)
}

fn stream(which: STD_HANDLE) -> Box<dyn Write> {
    if has_handle(which) {
        return if which == STD_OUTPUT_HANDLE {
            Box::new(io::stdout())
        } else {
            Box::new(io::stderr())
        };
    }
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_ok()
        && let Ok(console) = OpenOptions::new().write(true).open("CONOUT$")
    {
        return Box::new(console);
    }
    Box::new(io::sink())
}

fn has_handle(which: STD_HANDLE) -> bool {
    unsafe { GetStdHandle(which) }.is_ok_and(|handle| !handle.is_invalid())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_run_has_standard_handles() {
        assert!(has_handle(STD_OUTPUT_HANDLE));
        assert!(has_handle(STD_ERROR_HANDLE));
    }

    #[test]
    fn output_can_be_written_whatever_its_destination() {
        writeln!(stdout(), "console check").unwrap();
        writeln!(stderr(), "console check").unwrap();
    }
}
