//! A slow hotkey action must not hold up the others, the kill switch above all.

use std::sync::mpsc::channel;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use gremlan::hotkey::in_background;

const WAIT: Duration = Duration::from_secs(5);

#[test]
fn a_press_returns_at_once_while_the_work_is_stuck() {
    let (release, stuck) = channel::<()>();
    let stuck = Mutex::new(stuck);
    let (began_tx, began) = channel();
    let press = in_background(move || {
        let _ = began_tx.send(());
        let _ = stuck.lock().unwrap().recv();
    });
    press();
    began.recv_timeout(WAIT).unwrap();

    let start = Instant::now();
    (0..100).for_each(|_| press());
    assert!(start.elapsed() < Duration::from_secs(1), "a press waited");

    // Of those hundred, one was kept; the rest don't pile up.
    release.send(()).unwrap();
    began.recv_timeout(WAIT).unwrap();
    release.send(()).unwrap();
    assert!(began.recv_timeout(Duration::from_millis(200)).is_err());
}
