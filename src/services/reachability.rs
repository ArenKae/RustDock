use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::platform::windows::shell::{self, DriveKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Present,
    Missing,
    Pending,
}

#[derive(Clone, Copy, Debug)]
pub struct Timings {
    pub budget: Duration,
    pub fresh_for: Duration,
    pub dead_for: Duration,
}

impl Default for Timings {
    fn default() -> Self {
        Self {
            budget: Duration::from_millis(1500),
            fresh_for: Duration::from_secs(20),
            dead_for: Duration::from_secs(60),
        }
    }
}

pub trait Probe: Send + Sync {
    fn is_slow(&self, path: &str) -> bool;
    fn exists(&self, path: &str) -> bool;
}

pub struct SystemProbe;

impl Probe for SystemProbe {
    fn is_slow(&self, path: &str) -> bool {
        is_slow_with(path, &shell::drive_kind)
    }

    fn exists(&self, path: &str) -> bool {
        Path::new(path).exists()
    }
}

type Notify = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct Shared {
    verdicts: HashMap<String, Verdict>,
    in_flight: HashSet<String>,
    dead_roots: HashMap<String, Instant>,
}

struct Verdict {
    present: bool,
    at: Instant,
}

// Arc<Mutex<..>>: probe threads outlive the call that started them (an unreachable server can
// hold one for half a minute), so the verdicts they produce must live in shared state.
pub struct Reachability {
    probe: Arc<dyn Probe>,
    notify: Notify,
    timings: Timings,
    shared: Arc<Mutex<Shared>>,
}

impl Reachability {
    pub fn new(notify: Notify) -> Self {
        Self::with(Arc::new(SystemProbe), notify, Timings::default())
    }

    pub fn with(probe: Arc<dyn Probe>, notify: Notify, timings: Timings) -> Self {
        Self {
            probe,
            notify,
            timings,
            shared: Arc::new(Mutex::new(Shared::default())),
        }
    }

    // Local paths are answered on the spot. A path on a network share or an optical drive is
    // answered from what a background probe found earlier; until the first answer is in, it is
    // Pending, and the notification fires when the verdict arrives or changes.
    pub fn presence(&self, path: &str) -> Presence {
        if !self.probe.is_slow(path) {
            return if self.probe.exists(path) {
                Presence::Present
            } else {
                Presence::Missing
            };
        }
        let key = path.to_lowercase();
        let root = root_of(path);
        let now = Instant::now();
        let (known, start) = {
            let mut shared = lock(&self.shared);
            let known = shared
                .verdicts
                .get(&key)
                .map(|verdict| (verdict.present, verdict.at));
            let dead = shared
                .dead_roots
                .get(&root)
                .is_some_and(|until| *until > now);
            let stale = known.is_none_or(|(_, at)| now.duration_since(at) > self.timings.fresh_for);
            let start = stale && !dead && !shared.in_flight.contains(&root);
            if start {
                shared.in_flight.insert(root.clone());
            }
            (
                known.map(|(present, _)| present).or(dead.then_some(false)),
                start,
            )
        };
        if start {
            self.start_probe(path.to_owned(), key, root);
        }
        match known {
            Some(true) => Presence::Present,
            Some(false) => Presence::Missing,
            None => Presence::Pending,
        }
    }

    // Runs work that may block on a slow location, for at most `budget`. None means the location
    // did not answer in time, or is known not to answer, and the work was not (or is no longer)
    // waited for.
    pub fn bounded<T: Send + 'static>(
        &self,
        path: &str,
        budget: Duration,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Option<T> {
        if !self.probe.is_slow(path) {
            return Some(work());
        }
        let root = root_of(path);
        {
            let mut shared = lock(&self.shared);
            let dead = shared
                .dead_roots
                .get(&root)
                .is_some_and(|until| *until > Instant::now());
            if dead || shared.in_flight.contains(&root) {
                return None;
            }
            shared.in_flight.insert(root.clone());
        }
        let (sender, receiver) = mpsc::channel();
        let shared = Arc::clone(&self.shared);
        let worker_root = root.clone();
        let spawned = thread::Builder::new()
            .name("rustdock-listing".to_owned())
            .spawn(move || {
                let started = Instant::now();
                let value = work();
                {
                    let mut shared = lock(&shared);
                    shared.in_flight.remove(&worker_root);
                    if started.elapsed() <= budget {
                        shared.dead_roots.remove(&worker_root);
                    }
                }
                let _ = sender.send(value);
            });
        if spawned.is_err() {
            lock(&self.shared).in_flight.remove(&root);
            return None;
        }
        match receiver.recv_timeout(budget) {
            Ok(value) => Some(value),
            Err(_) => {
                lock(&self.shared)
                    .dead_roots
                    .insert(root, Instant::now() + self.timings.dead_for);
                None
            }
        }
    }

    fn start_probe(&self, path: String, key: String, root: String) {
        let shared = Arc::clone(&self.shared);
        let probe = Arc::clone(&self.probe);
        let notify = Arc::clone(&self.notify);
        let timings = self.timings;
        let worker_root = root.clone();
        let spawned = thread::Builder::new()
            .name("rustdock-probe".to_owned())
            .spawn(move || {
                let started = Instant::now();
                let present = probe.exists(&path);
                let timed_out = !present && started.elapsed() > timings.budget;
                let changed = {
                    let mut shared = lock(&shared);
                    shared.in_flight.remove(&worker_root);
                    let before = shared.verdicts.get(&key).map(|verdict| verdict.present);
                    shared.verdicts.insert(
                        key,
                        Verdict {
                            present,
                            at: Instant::now(),
                        },
                    );
                    if timed_out {
                        shared
                            .dead_roots
                            .insert(worker_root, Instant::now() + timings.dead_for);
                    } else {
                        shared.dead_roots.remove(&worker_root);
                    }
                    before != Some(present)
                };
                if changed {
                    notify();
                }
            });
        if spawned.is_err() {
            lock(&self.shared).in_flight.remove(&root);
        }
    }
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn is_slow_with(path: &str, drive_kind: &dyn Fn(char) -> DriveKind) -> bool {
    is_unc(path)
        || drive_letter(path).is_some_and(|letter| {
            matches!(drive_kind(letter), DriveKind::Remote | DriveKind::CdRom)
        })
}

fn normalized(path: &str) -> String {
    path.replace('/', "\\")
}

fn is_unc(path: &str) -> bool {
    let path = normalized(path);
    if let Some(rest) = path.strip_prefix("\\\\?\\") {
        return rest
            .get(..4)
            .is_some_and(|head| head.eq_ignore_ascii_case("UNC\\"));
    }
    !path.starts_with("\\\\.\\") && path.starts_with("\\\\")
}

fn drive_letter(path: &str) -> Option<char> {
    let path = normalized(path);
    let local = path.strip_prefix("\\\\?\\").unwrap_or(&path);
    let mut characters = local.chars();
    let letter = characters.next()?;
    (letter.is_ascii_alphabetic() && characters.next() == Some(':'))
        .then(|| letter.to_ascii_lowercase())
}

fn root_of(path: &str) -> String {
    let path = normalized(path).to_lowercase();
    let path = if let Some(rest) = path.strip_prefix("\\\\?\\unc\\") {
        format!("\\\\{rest}")
    } else if let Some(rest) = path.strip_prefix("\\\\?\\") {
        rest.to_owned()
    } else {
        path
    };
    if let Some(rest) = path.strip_prefix("\\\\") {
        let mut parts = rest.split('\\').filter(|part| !part.is_empty());
        let server = parts.next().unwrap_or_default();
        let share = parts.next().unwrap_or_default();
        return format!("\\\\{server}\\{share}");
    }
    if let Some(letter) = drive_letter(&path) {
        return format!("{letter}:");
    }
    path.split('\\').next().unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    const SLOW_PREFIX: &str = "\\\\nas\\";

    struct FakeProbe {
        answers: Mutex<HashMap<String, (bool, Duration)>>,
        calls: AtomicUsize,
    }

    impl FakeProbe {
        fn new(answers: &[(&str, bool, u64)]) -> Arc<Self> {
            Arc::new(Self {
                answers: Mutex::new(
                    answers
                        .iter()
                        .map(|(path, present, millis)| {
                            (
                                (*path).to_lowercase(),
                                (*present, Duration::from_millis(*millis)),
                            )
                        })
                        .collect(),
                ),
                calls: AtomicUsize::new(0),
            })
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }

        fn answer(&self, path: &str, present: bool, millis: u64) {
            self.answers.lock().unwrap().insert(
                path.to_lowercase(),
                (present, Duration::from_millis(millis)),
            );
        }
    }

    impl Probe for FakeProbe {
        fn is_slow(&self, path: &str) -> bool {
            path.to_lowercase().starts_with(SLOW_PREFIX)
        }

        fn exists(&self, path: &str) -> bool {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let answer = self
                .answers
                .lock()
                .unwrap()
                .get(&path.to_lowercase())
                .copied();
            let (present, delay) = answer.unwrap_or((false, Duration::ZERO));
            thread::sleep(delay);
            present
        }
    }

    struct Rig {
        probe: Arc<FakeProbe>,
        reachability: Reachability,
        notified: Arc<AtomicUsize>,
    }

    fn rig(answers: &[(&str, bool, u64)], timings: Timings) -> Rig {
        let probe = FakeProbe::new(answers);
        let notified = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&notified);
        let reachability = Reachability::with(
            probe.clone(),
            Arc::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
            }),
            timings,
        );
        Rig {
            probe,
            reachability,
            notified,
        }
    }

    fn timings() -> Timings {
        Timings {
            budget: Duration::from_millis(60),
            fresh_for: Duration::from_secs(30),
            dead_for: Duration::from_secs(30),
        }
    }

    fn wait_for(condition: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !condition() {
            assert!(Instant::now() < deadline, "timed out waiting");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn unc_paths_and_remote_or_optical_drives_are_slow() {
        let kind = |letter: char| match letter {
            'z' => DriveKind::Remote,
            'e' => DriveKind::CdRom,
            _ => DriveKind::Other,
        };
        for slow in [
            "\\\\server\\share\\a.exe",
            "//server/share/a.exe",
            "\\\\?\\UNC\\server\\share\\a.exe",
            "z:\\tools\\a.exe",
            "Z:/tools/a.exe",
            "e:\\setup.exe",
            "\\\\?\\z:\\a.exe",
        ] {
            assert!(is_slow_with(slow, &kind), "{slow}");
        }
        for fast in [
            "c:\\windows\\notepad.exe",
            "\\\\?\\c:\\a.exe",
            "\\\\.\\pipe\\x",
            "notepad.exe",
            "%SystemRoot%\\a.exe",
            "",
        ] {
            assert!(!is_slow_with(fast, &kind), "{fast}");
        }
    }

    #[test]
    fn roots_group_a_server_share_or_drive() {
        assert_eq!(root_of("\\\\NAS\\Media\\Films\\a.mkv"), "\\\\nas\\media");
        assert_eq!(root_of("//nas/media/a.mkv"), "\\\\nas\\media");
        assert_eq!(root_of("\\\\?\\UNC\\nas\\media\\a.mkv"), "\\\\nas\\media");
        assert_eq!(root_of("\\\\nas"), "\\\\nas\\");
        assert_eq!(root_of("Z:\\tools\\a.exe"), "z:");
        assert_eq!(root_of("\\\\?\\Z:\\a.exe"), "z:");
    }

    #[test]
    fn local_paths_are_answered_at_once_without_a_thread() {
        let rig = rig(&[("c:\\here.txt", true, 0)], timings());
        assert_eq!(rig.reachability.presence("c:\\here.txt"), Presence::Present);
        assert_eq!(rig.reachability.presence("c:\\gone.txt"), Presence::Missing);
        assert_eq!(rig.notified.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_slow_path_is_pending_until_its_probe_answers_and_then_the_app_is_told() {
        let rig = rig(&[("\\\\nas\\media\\a.mkv", true, 80)], timings());
        assert_eq!(
            rig.reachability.presence("\\\\nas\\media\\a.mkv"),
            Presence::Pending
        );
        wait_for(|| rig.notified.load(Ordering::SeqCst) == 1);
        assert_eq!(
            rig.reachability.presence("\\\\NAS\\Media\\A.mkv"),
            Presence::Present
        );
        assert_eq!(rig.notified.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn asking_again_while_a_probe_runs_does_not_start_another() {
        let rig = rig(&[("\\\\nas\\media\\a.mkv", true, 120)], timings());
        for _ in 0..6 {
            assert_eq!(
                rig.reachability.presence("\\\\nas\\media\\a.mkv"),
                Presence::Pending
            );
        }
        wait_for(|| rig.notified.load(Ordering::SeqCst) == 1);
        assert_eq!(rig.probe.calls(), 1);
    }

    #[test]
    fn a_file_missing_on_a_live_share_is_missing_but_the_share_is_not_dead() {
        let rig = rig(
            &[
                ("\\\\nas\\media\\gone.mkv", false, 5),
                ("\\\\nas\\media\\here.mkv", true, 5),
            ],
            timings(),
        );
        assert_eq!(
            rig.reachability.presence("\\\\nas\\media\\gone.mkv"),
            Presence::Pending
        );
        wait_for(|| rig.notified.load(Ordering::SeqCst) == 1);
        assert_eq!(
            rig.reachability.presence("\\\\nas\\media\\gone.mkv"),
            Presence::Missing
        );
        assert_eq!(
            rig.reachability.presence("\\\\nas\\media\\here.mkv"),
            Presence::Pending
        );
        wait_for(|| rig.notified.load(Ordering::SeqCst) == 2);
        assert_eq!(
            rig.reachability.presence("\\\\nas\\media\\here.mkv"),
            Presence::Present
        );
    }

    #[test]
    fn an_answer_slower_than_the_budget_marks_the_whole_share_dead() {
        let rig = rig(&[("\\\\nas\\media\\a.mkv", false, 150)], timings());
        assert_eq!(
            rig.reachability.presence("\\\\nas\\media\\a.mkv"),
            Presence::Pending
        );
        wait_for(|| rig.notified.load(Ordering::SeqCst) == 1);
        assert_eq!(
            rig.reachability.presence("\\\\nas\\media\\a.mkv"),
            Presence::Missing
        );
        let calls = rig.probe.calls();
        assert_eq!(
            rig.reachability.presence("\\\\nas\\media\\other.mkv"),
            Presence::Missing,
            "another file on the dead share is answered without asking the share"
        );
        assert_eq!(rig.probe.calls(), calls);
        assert_eq!(
            rig.reachability.presence("\\\\nas\\other\\a.mkv"),
            Presence::Pending,
            "a different share is still asked"
        );
    }

    #[test]
    fn fresh_verdicts_are_reused_and_stale_ones_are_refreshed_quietly() {
        let rig = rig(
            &[("\\\\nas\\media\\a.mkv", true, 5)],
            Timings {
                fresh_for: Duration::from_millis(80),
                ..timings()
            },
        );
        rig.reachability.presence("\\\\nas\\media\\a.mkv");
        wait_for(|| rig.notified.load(Ordering::SeqCst) == 1);
        assert_eq!(rig.probe.calls(), 1);
        assert_eq!(
            rig.reachability.presence("\\\\nas\\media\\a.mkv"),
            Presence::Present
        );
        assert_eq!(rig.probe.calls(), 1, "a fresh verdict is not probed again");

        thread::sleep(Duration::from_millis(120));
        assert_eq!(
            rig.reachability.presence("\\\\nas\\media\\a.mkv"),
            Presence::Present,
            "the stale verdict is still shown while it is refreshed"
        );
        wait_for(|| rig.probe.calls() == 2);
        thread::sleep(Duration::from_millis(60));
        assert_eq!(
            rig.notified.load(Ordering::SeqCst),
            1,
            "an unchanged verdict does not disturb the app"
        );
    }

    #[test]
    fn a_changed_verdict_is_announced_when_it_is_refreshed() {
        let rig = rig(
            &[("\\\\nas\\media\\a.mkv", true, 5)],
            Timings {
                fresh_for: Duration::from_millis(60),
                ..timings()
            },
        );
        rig.reachability.presence("\\\\nas\\media\\a.mkv");
        wait_for(|| rig.notified.load(Ordering::SeqCst) == 1);
        rig.probe.answer("\\\\nas\\media\\a.mkv", false, 5);
        thread::sleep(Duration::from_millis(100));
        rig.reachability.presence("\\\\nas\\media\\a.mkv");
        wait_for(|| rig.notified.load(Ordering::SeqCst) == 2);
        assert_eq!(
            rig.reachability.presence("\\\\nas\\media\\a.mkv"),
            Presence::Missing
        );
    }

    #[test]
    fn bounded_runs_local_work_inline() {
        let rig = rig(&[], timings());
        let here = thread::current().id();
        let ran_on = rig
            .reachability
            .bounded("c:\\data", Duration::from_millis(50), || {
                thread::current().id()
            });
        assert_eq!(ran_on, Some(here));
    }

    #[test]
    fn bounded_returns_what_a_quick_worker_produced() {
        let rig = rig(&[], timings());
        let value = rig
            .reachability
            .bounded("\\\\nas\\media", Duration::from_millis(500), || 42);
        assert_eq!(value, Some(42));
        let again = rig
            .reachability
            .bounded("\\\\nas\\media", Duration::from_millis(500), || 43);
        assert_eq!(again, Some(43));
    }

    #[test]
    fn bounded_gives_up_after_the_budget_and_remembers_the_dead_share() {
        let rig = rig(&[], timings());
        let runs = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&runs);
        let first = rig.reachability.bounded(
            "\\\\nas\\media\\folder",
            Duration::from_millis(40),
            move || {
                counter.fetch_add(1, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(200));
                1
            },
        );
        assert_eq!(first, None);
        let counter = Arc::clone(&runs);
        let started = Instant::now();
        let second = rig.reachability.bounded(
            "\\\\nas\\media\\other",
            Duration::from_millis(40),
            move || {
                counter.fetch_add(1, Ordering::SeqCst);
                2
            },
        );
        assert_eq!(second, None);
        assert!(
            started.elapsed() < Duration::from_millis(30),
            "answered at once"
        );
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }
}
