//! Reading and writing the portal's pipes (`gremlan-clipboard/src/pipe.rs`). The portal hands
//! out non-blocking pipes: "not ready yet" (WouldBlock, EAGAIN) means wait, not fail.

use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use gremlan_clipboard::pipe::{read_patiently, write_patiently};

/// Says "not ready" a few times between each piece, like a pipe the other program is filling.
struct Slow {
    pieces: Vec<Vec<u8>>,
    not_ready: u32,
}

impl Read for Slow {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.not_ready > 0 {
            self.not_ready -= 1;
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.not_ready = 3;
        if self.pieces.is_empty() {
            return Ok(0);
        }
        let piece = self.pieces.remove(0);
        buf[..piece.len()].copy_from_slice(&piece);
        Ok(piece.len())
    }
}

impl Write for Slow {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.not_ready > 0 {
            self.not_ready -= 1;
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.not_ready = 3;
        let n = buf.len().min(5);
        self.pieces.push(buf[..n].to_vec());
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

const SECOND: Duration = Duration::from_secs(1);

#[test]
fn a_pipe_that_is_not_ready_yet_is_waited_for() {
    let slow = Slow {
        pieces: vec![b"hello ".to_vec(), b"world".to_vec()],
        not_ready: 3,
    };
    assert_eq!(read_patiently(slow, 100, SECOND).unwrap(), b"hello world");
}

#[test]
fn reading_stops_one_byte_past_the_limit() {
    let slow = Slow {
        pieces: vec![vec![b'x'; 8], vec![b'x'; 8]],
        not_ready: 0,
    };
    assert_eq!(read_patiently(slow, 10, SECOND).unwrap().len(), 11);
}

#[test]
fn a_pipe_that_never_fills_gives_up_in_time() {
    let never = Slow {
        pieces: Vec::new(),
        not_ready: u32::MAX,
    };
    let started = Instant::now();
    let error = read_patiently(never, 100, Duration::from_millis(100)).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(started.elapsed() < SECOND);
}

#[test]
fn writing_waits_for_room_and_writes_everything() {
    let mut slow = Slow {
        pieces: Vec::new(),
        not_ready: 2,
    };
    write_patiently(&mut slow, b"the whole text", SECOND).unwrap();
    assert_eq!(slow.pieces.concat(), b"the whole text");
}

/// Review 2026-12-16 (Puku H-1): a program that keeps the pipe readable, one byte at a time,
/// never says "not ready"; the time limit must still hold.
#[test]
fn a_pipe_that_dribbles_bytes_still_times_out() {
    struct Dribble;
    impl Read for Dribble {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            std::thread::sleep(Duration::from_millis(10));
            buf[0] = b'x';
            Ok(1)
        }
    }
    let started = Instant::now();
    let error = read_patiently(Dribble, 60_000, Duration::from_millis(200)).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(started.elapsed() < SECOND);
}
