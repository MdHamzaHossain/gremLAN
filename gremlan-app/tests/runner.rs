//! The runner that starts `gremlan control` / `receive` for the window (D-84), tested with a
//! stand-in program (src/bin/echo_for_tests.rs, which prints every line it is typed).
#![cfg(windows)]

use std::path::Path;
use std::time::{Duration, Instant};

use gremlan_app::{subcommand, Output, Runner};

/// The test-only echo program, built by cargo for these tests.
fn echo() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_BIN_EXE_echo_for_tests"))
}

fn start_echo(runner: &Runner) -> Result<(), String> {
    runner.start(&echo(), &[])
}

fn wait_for(runner: &Runner, what: &str, done: impl Fn(&Output) -> bool) -> Output {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut all = Vec::new();
    loop {
        let mut output = runner.poll(all.len());
        all.append(&mut output.lines);
        output.lines = all.clone();
        if done(&output) {
            return output;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: {output:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn typed_lines_reach_the_child_and_its_output_comes_back() {
    let runner = Runner::default();
    start_echo(&runner).unwrap();
    runner.send("send").unwrap();
    runner.send("laptop-b ls").unwrap();
    let output = wait_for(&runner, "the echo", |o| o.lines.len() >= 2);
    assert_eq!(output.lines, ["send", "laptop-b ls"]);
    assert!(output.running);
    runner.stop().unwrap();
}

#[test]
fn stop_ends_it_and_a_new_one_may_start() {
    let runner = Runner::default();
    start_echo(&runner).unwrap();
    assert!(start_echo(&runner).is_err(), "one at a time");
    runner.stop().unwrap();
    let output = runner.poll(0);
    assert!(!output.running);
    assert!(output.exit.unwrap().starts_with("stopped"));
    assert!(runner.send("late").is_err(), "nothing runs now");
    assert!(runner.stop().is_err());
    start_echo(&runner).unwrap();
    runner.stop().unwrap();
}

#[test]
fn a_child_that_ends_by_itself_is_noticed() {
    let runner = Runner::default();
    runner
        .start(Path::new("cmd"), &["/C", "echo", "all", "done"])
        .unwrap();
    let output = wait_for(&runner, "the end", |o| !o.running);
    assert_eq!(output.lines, ["all done"]);
    assert!(output.exit.unwrap().starts_with("ended"));
}

/// Deny: the page can start control or receive and nothing else, and can't smuggle a second
/// line into one send.
#[test]
fn only_control_and_receive_can_be_started_and_a_send_is_one_line() {
    let runner = Runner::default();
    assert_eq!(subcommand("control"), Ok("control"));
    assert_eq!(subcommand("receive"), Ok("receive"));
    for other in [
        "pair",
        "settings",
        "cmd",
        "control --listen",
        "../gremlan",
        "Control",
        "",
    ] {
        let error = subcommand(other).unwrap_err();
        assert!(
            error.contains("can start control or receive"),
            "{other}: {error}"
        );
        assert!(runner.start_gremlan(other).is_err());
    }
    assert!(!runner.poll(0).running, "nothing was started");
    start_echo(&runner).unwrap();
    assert!(runner.send("one\ntwo").is_err());
    assert!(runner.send("one\rtwo").is_err());
    runner.stop().unwrap();
}

/// Output polled twice is not repeated.
#[test]
fn polling_gives_only_what_is_new() {
    let runner = Runner::default();
    start_echo(&runner).unwrap();
    runner.send("a").unwrap();
    let first = wait_for(&runner, "a", |o| !o.lines.is_empty());
    assert_eq!(first.next, 1);
    assert!(runner.poll(first.next).lines.is_empty());
    runner.send("b").unwrap();
    let second = wait_for(&runner, "b", |o| o.lines.len() >= 2);
    assert_eq!(second.lines, ["a", "b"]);
    runner.stop().unwrap();
}

fn is_alive(pid: u32) -> bool {
    let out = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).contains(&pid.to_string())
}

/// The window going away (the runner dropped) must not leave the child running.
#[test]
fn dropping_the_runner_ends_the_child() {
    let runner = Runner::default();
    start_echo(&runner).unwrap();
    let pid = runner.pid().unwrap();
    assert!(is_alive(pid));
    drop(runner);
    let deadline = Instant::now() + Duration::from_secs(5);
    while is_alive(pid) {
        assert!(Instant::now() < deadline, "the child outlived the window");
        std::thread::sleep(Duration::from_millis(50));
    }
}
