//! CONV-088: a long command says it is still working, on standard error, at least once every 30 seconds, so that a
//! caller without a terminal (a script, an assistant) can tell a slow run from a stopped one. Standard output holds
//! the result only.

use std::{
    io::Write,
    sync::{Arc, Condvar, Mutex},
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// How often the line comes.
pub const INTERVAL: Duration = Duration::from_secs(30);

/// What the run is doing now, named in the line; empty before a command names a stage.
static STAGE: Mutex<&str> = Mutex::new("");

/// Names what the run is doing now, for the next progress line.
pub(crate) fn stage(name: &'static str) {
    if let Ok(mut stage) = STAGE.lock() {
        *stage = name;
    }
}

/// Writes a progress line every `interval` until it is dropped. Dropping it stops the line at once.
pub struct Heartbeat {
    stop: Arc<(Mutex<bool>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

/// Starts the progress line of `command`, written to `out` every `interval`.
pub fn heartbeat(command: String, interval: Duration, mut out: impl Write + Send + 'static) -> Heartbeat {
    let stop = Arc::new((Mutex::new(false), Condvar::new()));
    let signal = Arc::clone(&stop);
    let thread = std::thread::spawn(move || {
        let start = Instant::now();
        let (stopped, wake) = &*signal;
        let Ok(mut done) = stopped.lock() else {
            return;
        };
        loop {
            let Ok((guard, timeout)) = wake.wait_timeout_while(done, interval, |done| !*done) else {
                return;
            };
            done = guard;
            if !timeout.timed_out() {
                return;
            }
            let stage = STAGE.lock().map(|stage| *stage).unwrap_or_default();
            let _ = writeln!(out, "{}", line(&command, stage, start.elapsed()));
            let _ = out.flush();
        }
    });
    Heartbeat {
        stop,
        thread: Some(thread),
    }
}

impl Drop for Heartbeat {
    fn drop(&mut self) {
        let (stopped, wake) = &*self.stop;
        if let Ok(mut done) = stopped.lock() {
            *done = true;
        }
        wake.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// One progress line: the command, its stage when it has named one, and the time since it started.
fn line(command: &str, stage: &str, elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    let time = if seconds < 60 {
        format!("{seconds} s")
    } else {
        format!("{} min {} s", seconds / 60, seconds % 60)
    };
    if stage.is_empty() {
        format!("cs-convert {command}: still working, {time}")
    } else {
        format!("cs-convert {command}: still working ({stage}), {time}")
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::Write,
        sync::{Arc, Mutex},
        time::Duration,
    };

    /// A writer the test can read while the heartbeat holds it.
    #[derive(Clone, Default)]
    struct Shared(Arc<Mutex<Vec<u8>>>);

    impl Write for Shared {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// CONV-088: the line comes every interval while the command runs, and stops with it, at once.
    #[test]
    fn conv_088_a_long_run_says_it_is_working_until_it_ends() {
        let out = Shared::default();
        let heartbeat = super::heartbeat("convert".into(), Duration::from_millis(40), out.clone());
        std::thread::sleep(Duration::from_millis(150));
        let started = std::time::Instant::now();
        drop(heartbeat);
        assert!(
            started.elapsed() < Duration::from_millis(40),
            "dropping it waits for no interval"
        );
        let text = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!((2..=4).contains(&lines.len()), "{lines:?}");
        assert!(
            lines
                .iter()
                .all(|line| line.starts_with("cs-convert convert: still working")),
            "{lines:?}"
        );
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(out.0.lock().unwrap().len(), text.len(), "nothing after the end");
    }

    /// CONV-088: a quick command writes no line at all.
    #[test]
    fn conv_088_a_quick_run_writes_nothing() {
        let out = Shared::default();
        drop(super::heartbeat("scan".into(), super::INTERVAL, out.clone()));
        assert!(out.0.lock().unwrap().is_empty());
    }

    #[test]
    fn conv_088_the_line_names_the_stage_and_the_time() {
        assert_eq!(
            super::line("import", "pack", Duration::from_secs(95)),
            "cs-convert import: still working (pack), 1 min 35 s"
        );
        assert_eq!(
            super::line("convert", "", Duration::from_secs(30)),
            "cs-convert convert: still working, 30 s"
        );
    }
}
