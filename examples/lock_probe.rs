//! Linux: print what gremLAN thinks of the screen lock, as `receive` would see it.
//! Run it unlocked, then `sleep 5; lock_probe` and lock the screen meanwhile.
//! `cargo build --example lock_probe --target x86_64-unknown-linux-musl`.

fn main() {
    #[cfg(target_os = "linux")]
    for allow_unknown in [false, true] {
        println!(
            "unknown-lock {}: {:?}",
            gremlan::settings::unknown_lock_text(allow_unknown),
            gremlan::desktop::read_lock(allow_unknown)
        );
    }
    #[cfg(not(target_os = "linux"))]
    println!("Linux only");
}
