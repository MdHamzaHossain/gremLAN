//! Check injection on a Linux machine: creates the virtual device and moves the cursor in a small
//! square (about 100 px a side), then removes the device. Presses no keys or buttons.
//!
//!     inject_demo
//!
//! Needs write access to /dev/uinput.

#[cfg(target_os = "linux")]
fn main() {
    use std::thread::sleep;
    use std::time::Duration;

    use gremlan_proto::Event;
    use input_injection::{UinputDevice, DEVICE_NAME};

    let mut device = match UinputDevice::create() {
        Ok(device) => device,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    println!("created \"{DEVICE_NAME}\"; moving in 1 s");
    // The desktop needs a moment to pick up a new device.
    sleep(Duration::from_secs(1));

    for (dx, dy) in [(5.0, 0.0), (0.0, 5.0), (-5.0, 0.0), (0.0, -5.0)] {
        for _ in 0..20 {
            if let Err(e) = device.inject(Event::Motion { dx, dy }) {
                eprintln!("{e}");
                std::process::exit(1);
            }
            sleep(Duration::from_millis(15));
        }
    }
    println!("done; removing the device");
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("inject_demo runs on Linux only");
}
