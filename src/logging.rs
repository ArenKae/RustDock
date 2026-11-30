use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::sync::Mutex;

use tracing::level_filters::LevelFilter;
use tracing_subscriber::fmt;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

const LOG_FILE: &str = "rustdock.log";
const PREVIOUS_LOG_FILE: &str = "rustdock.old.log";

pub fn open_log_file(directory: &Path) -> io::Result<File> {
    fs::create_dir_all(directory)?;
    let current = directory.join(LOG_FILE);
    if current.exists() {
        fs::rename(&current, directory.join(PREVIOUS_LOG_FILE))?;
    }
    File::create(current)
}

pub fn init(level: LevelFilter, file: Option<File>) {
    let file_layer = file.map(|file| {
        fmt::layer()
            .with_target(false)
            .with_writer(Mutex::new(file))
    });
    tracing_subscriber::registry()
        .with(level)
        .with(fmt::layer().with_target(false))
        .with(file_layer)
        .init();
}

pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!(%info, "panic");
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn the_previous_log_is_kept_once() {
        let directory = tempfile::tempdir().unwrap();
        let mut first = open_log_file(directory.path()).unwrap();
        first.write_all(b"first run").unwrap();
        drop(first);
        let mut second = open_log_file(directory.path()).unwrap();
        second.write_all(b"second run").unwrap();
        drop(second);
        open_log_file(directory.path()).unwrap();

        let previous = fs::read_to_string(directory.path().join(PREVIOUS_LOG_FILE)).unwrap();
        assert_eq!(previous, "second run");
        assert_eq!(
            fs::read_to_string(directory.path().join(LOG_FILE)).unwrap(),
            ""
        );
    }
}
