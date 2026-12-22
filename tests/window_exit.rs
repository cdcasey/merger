//! Closing the real window must leave MERGED alone and exit nonzero.
//!
//! Needs a desktop session. The app must own the main thread, so this has its
//! own harness: it runs itself as a child that opens merger's window and ends
//! it in the way that the environment names.

use std::{
    env, fs,
    process::{Command, ExitCode},
    thread,
    time::{Duration, Instant},
};

const END: &str = "MERGER_TEST_END";
const TIMEOUT: Duration = Duration::from_secs(30);

fn main() -> ExitCode {
    if let Ok(end) = env::var(END) {
        return merger::run(env::args_os(), move |window, cx| match end.as_str() {
            "close" => window
                .update(cx, |_, window, _| window.remove_window())
                .unwrap(),
            "quit" => cx.quit(),
            _ => panic!("unknown end {end}"),
        });
    }
    for end in ["close", "quit"] {
        check(end);
        println!("window_exit: {end} ... ok");
    }
    ExitCode::SUCCESS
}

fn check(end: &str) {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str| dir.path().join(name);
    for (name, text) in [("base", "b\n"), ("local", "l\n"), ("remote", "r\n")] {
        fs::write(file(name), text).unwrap();
    }
    fs::write(file("merged"), "<<<<<<<\n").unwrap();
    let modified = || fs::metadata(file("merged")).unwrap().modified().unwrap();
    let before = modified();

    let mut child = Command::new(env::current_exe().unwrap())
        .args(["base", "local", "remote", "merged"].map(file))
        .env(END, end)
        .spawn()
        .unwrap();
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if start.elapsed() > TIMEOUT {
            child.kill().unwrap();
            panic!("{end}: the window did not end the process");
        }
        thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(status.code(), Some(merger::EXIT_UNRESOLVED.into()), "{end}");
    assert_eq!(fs::read_to_string(file("merged")).unwrap(), "<<<<<<<\n");
    assert_eq!(modified(), before, "{end}");
}
