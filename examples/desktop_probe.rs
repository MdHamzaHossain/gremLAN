//! Linux: print the lock state and show one test notification, to check D-Bus access on a
//! laptop. `cargo build --example desktop_probe --target x86_64-unknown-linux-musl`.

fn main() {
    #[cfg(target_os = "linux")]
    {
        println!("locked: {:?}", gremlan::desktop::read_lock(false));
        println!(
            "notification: {:?}",
            gremlan::desktop::notify(
                "gremLAN test",
                "If you can read this, notifications work.",
                0
            )
        );
    }
    #[cfg(not(target_os = "linux"))]
    println!("Linux only");
}
