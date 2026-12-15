//! Reading and writing the pipes the clipboard portal hands out. They are non-blocking: "not
//! ready yet" (`WouldBlock`, EAGAIN, os error 11) means the other program hasn't written, or
//! read, yet. Wait a little and try again, up to a time limit, instead of failing.

use std::io::{self, ErrorKind, Read, Write};
use std::time::{Duration, Instant};

/// How long to wait before trying a pipe that wasn't ready.
const RETRY: Duration = Duration::from_millis(5);

/// Everything until the other end closes, but at most `limit + 1` bytes (one over says "too
/// large" without reading it all). Gives up with `TimedOut` after `within`.
pub fn read_patiently(
    mut reader: impl Read,
    limit: usize,
    within: Duration,
) -> io::Result<Vec<u8>> {
    let deadline = Instant::now() + within;
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 4096];
    while bytes.len() <= limit {
        // Every time round, not only when the pipe isn't ready: a program can keep it readable
        // one byte at a time (review 2026-12-16, Puku H-1).
        if Instant::now() >= deadline {
            return Err(timed_out());
        }
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => bytes.extend_from_slice(&buffer[..n]),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) if error.kind() == ErrorKind::WouldBlock => wait_until(deadline)?,
            Err(error) => return Err(error),
        }
    }
    bytes.truncate(limit + 1);
    Ok(bytes)
}

/// All of `bytes`, waiting for room in the pipe. Gives up with `TimedOut` after `within`.
pub fn write_patiently(
    writer: &mut impl Write,
    mut bytes: &[u8],
    within: Duration,
) -> io::Result<()> {
    let deadline = Instant::now() + within;
    while !bytes.is_empty() {
        match writer.write(bytes) {
            Ok(0) => return Err(ErrorKind::WriteZero.into()),
            Ok(n) => bytes = &bytes[n..],
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) if error.kind() == ErrorKind::WouldBlock => wait_until(deadline)?,
            Err(error) => return Err(error),
        }
    }
    writer.flush()
}

fn wait_until(deadline: Instant) -> io::Result<()> {
    if Instant::now() >= deadline {
        return Err(timed_out());
    }
    std::thread::sleep(RETRY);
    Ok(())
}

fn timed_out() -> io::Error {
    io::Error::new(
        ErrorKind::TimedOut,
        "the other program did not hand over the clipboard in time",
    )
}
