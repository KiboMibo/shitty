//! Live PTY round trip: /bin/cat echoes what we write, the reader thread
//! feeds it into the grid, and subscribers see the damage.

use std::time::{Duration, Instant};

use shitty_vt::{PtySpawn, Session, SessionEvent};

#[test]
fn cat_echo() {
    let session = Session::spawn(PtySpawn {
        program: Some(vec!["/bin/cat".to_string()]),
        login: false,
        columns: 80,
        rows: 24,
        pixel_width: 640,
        pixel_height: 384,
        directory: None,
        env: vec![],
        version: "test".to_string(),
        save_lines: 100,
    })
    .unwrap();
    assert!(session.is_alive());
    // cat called setsid and took the controlling tty: it is the
    // foreground process group of its own session.
    assert_eq!(session.foreground_pid(), Some(session.child_pid()));

    let events = session.subscribe();
    session.write_input(b"hello\n");

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut found = false;
    while Instant::now() < deadline {
        let snapshot = session.snapshot();
        let text: String = snapshot.rows_data[0]
            .cells
            .iter()
            .map(|c| c.cell.text.as_str())
            .collect();
        if text.contains("hello") {
            found = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(found, "cat never echoed into the grid");
    assert!(
        events
            .try_iter()
            .any(|e| matches!(e, SessionEvent::Damaged)),
        "no damage was broadcast"
    );
    // Drop stops the reader, SIGHUPs and reaps cat.
}

#[test]
fn exit_broadcasts_and_is_alive_does_not_reap() {
    let session = Session::spawn(PtySpawn {
        program: Some(vec![
            "/bin/sh".to_string(),
            "-c".to_string(),
            "exit 0".to_string(),
        ]),
        login: false,
        columns: 80,
        rows: 24,
        pixel_width: 640,
        pixel_height: 384,
        directory: None,
        env: vec![],
        version: "test".to_string(),
        save_lines: 100,
    })
    .unwrap();
    let events = session.subscribe();
    // Poll is_alive throughout: it must not reap the zombie, or the reader
    // loses the exit status and never broadcasts Exited (spinning on POLLHUP).
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut exited = false;
    while Instant::now() < deadline {
        let _ = session.is_alive();
        match events.recv_timeout(Duration::from_millis(20)) {
            Ok(SessionEvent::Exited { .. }) => {
                exited = true;
                break;
            }
            Ok(_) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => break,
        }
    }
    assert!(exited, "Exited must be broadcast while is_alive is polled");
    assert!(!session.is_alive());
}
