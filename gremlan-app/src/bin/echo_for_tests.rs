//! A stand-in for `gremlan control` in the runner's tests: prints every line it is typed, at once,
//! and, like the real one, keeps running when its input closes (only being killed ends it).
fn main() {
    for line in std::io::stdin().lines().map_while(Result::ok) {
        println!("{line}");
    }
    loop {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}
