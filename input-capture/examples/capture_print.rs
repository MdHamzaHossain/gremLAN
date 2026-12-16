//! Try capture on Windows without a remote machine: prints the events that would be sent.
//!
//!     cargo run -p input-capture --example capture_print -- [seconds]
//!
//! Push the cursor past the right edge to "cross", or press left Ctrl+Alt+Shift+G. While crossed,
//! this PC's mouse and keyboard go to the printout only. Ways back: push left, the hotkey again,
//! or wait for the time limit (default 30 s, max 300), after which the hooks are removed.

#[cfg(windows)]
fn main() {
    use std::time::{Duration, Instant};

    use gremlan_proto::Edge;
    use input_capture::crossing::{HoldKeys, Rect};
    use input_capture::hotkey::{Hotkey, DEFAULT_KEYS};
    use input_capture::{Shortcuts, WindowsCapture};

    let seconds: u64 = std::env::args()
        .nth(1)
        .and_then(|arg| arg.parse().ok())
        .unwrap_or(30)
        .min(300);
    let remote = Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    let keys = Shortcuts {
        hotkey: Hotkey::new(&DEFAULT_KEYS).expect("default hotkey is not empty"),
        // Left Ctrl+Alt+Shift+H, as gremlan's default home key.
        home: Hotkey::new(&[29, 56, 42, 35]).expect("not empty"),
        // Left Ctrl+Alt+Shift+K, as gremlan's default kill switch: gives input back at once.
        kill: Hotkey::new(&[29, 56, 42, 37]).expect("not empty"),
        clipboard: Hotkey::new(&[29, 56, 42, 46]).expect("not empty"),
    };
    let capture = match WindowsCapture::start(remote, Edge::Right, HoldKeys::default(), keys) {
        Ok(capture) => capture,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    println!("capturing for {seconds} s; cross by the right edge or Ctrl+Alt+Shift+G");

    let deadline = Instant::now() + Duration::from_secs(seconds);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match capture.events().recv_timeout(left) {
            Ok((_, event)) => println!("{event:?}"),
            Err(_) => break,
        }
    }
    capture.release();
    drop(capture);
    println!("stopped; input is back on this PC");
}

#[cfg(not(windows))]
fn main() {
    eprintln!("capture_print runs on Windows only");
}
