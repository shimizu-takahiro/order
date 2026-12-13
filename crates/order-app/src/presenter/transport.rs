use super::PresenterStream;
use std::{
    io::{self, Write},
    thread,
    time::{Duration, Instant},
};

const MIN_INTERVAL: Duration = Duration::from_millis(100);
const IDLE_WAIT: Duration = Duration::from_secs(60);

/// Send full state frames at most ten times a second. No transport I/O occurs
/// with a projection lock held. A blocked writer holds only its current frame.
pub fn write_character_frames(
    source: &PresenterStream,
    mut output: impl Write,
    include_answer: bool,
) -> io::Result<()> {
    let mut revision = None;
    let mut previous = None;
    let mut next_write = Instant::now();
    let mut expires = None;
    loop {
        let delay = next_write.saturating_duration_since(Instant::now());
        if !delay.is_zero() {
            thread::sleep(delay);
        }
        let timeout = expires.map_or(IDLE_WAIT, |at: Instant| {
            at.saturating_duration_since(Instant::now())
        });
        let next = source.observe_character(revision, timeout, include_answer);
        revision = Some(next.revision);
        expires = next.valid_for.map(|duration| Instant::now() + duration);
        if previous.as_ref() == Some(&next.frame) {
            continue;
        }
        let mut line = serde_json::to_vec(&next.frame).map_err(io::Error::other)?;
        line.push(b'\n');
        output.write_all(&line)?;
        output.flush()?;
        next_write = Instant::now() + MIN_INTERVAL;
        previous = Some(next.frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presenter::{ApplicationEvent, NoticeLevel};
    use std::sync::{mpsc, Arc};

    struct SlowReader {
        frames: mpsc::Sender<serde_json::Value>,
        release: Option<mpsc::Receiver<()>>,
    }

    impl Write for SlowReader {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let frame = serde_json::from_slice(bytes).map_err(io::Error::other)?;
            self.frames.send(frame).map_err(io::Error::other)?;
            if let Some(release) = self.release.take() {
                release.recv().map_err(io::Error::other)?;
                Ok(bytes.len())
            } else {
                Err(io::ErrorKind::BrokenPipe.into())
            }
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn slow_output_skips_to_latest_state_and_a_broken_pipe_ends_the_writer() {
        let source = Arc::new(PresenterStream::default());
        let (frames, received) = mpsc::channel();
        let (release, ready) = mpsc::channel();
        let owner = source.clone();
        let worker = thread::spawn(move || {
            write_character_frames(
                &owner,
                SlowReader {
                    frames,
                    release: Some(ready),
                },
                false,
            )
        });
        assert_eq!(
            received.recv_timeout(Duration::from_secs(5)).unwrap()["state"]["behavior"],
            "idle"
        );
        for _ in 0..300 {
            source.application(ApplicationEvent::LauncherShown);
            source.application(ApplicationEvent::LauncherHidden);
        }
        source.application(ApplicationEvent::Notice(Some(NoticeLevel::Warning)));
        release.send(()).unwrap();
        assert_eq!(
            received.recv_timeout(Duration::from_secs(5)).unwrap()["state"]["notice"],
            "warning"
        );
        assert_eq!(
            worker.join().unwrap().unwrap_err().kind(),
            io::ErrorKind::BrokenPipe
        );
    }
}
