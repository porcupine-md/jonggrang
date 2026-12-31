//! Who approves a pair request: the person at the `tunnel pair` terminal
//! (y/n), and a candi client attached to the host's session, through the
//! operator confirm broker (`jg_mcp::operator_confirm`, the overlay candi
//! shows for operator actions). Both are asked at once; the first answer
//! wins. Neither available (no terminal, nobody attached): refused.

use jg_mcp::operator_confirm::{self, Ask, Broker, Verdict};
use jg_tunnel::mode::Mode;
use std::sync::mpsc;
use std::time::Duration;

/// The request as shown.
#[derive(Debug, Clone)]
pub struct RequestView {
    pub device: String,
    pub name: String,
    pub mode: Mode,
}

/// What one source said: a decision with its reason, or "cannot answer".
pub type Said = Option<(bool, String)>;

/// How long candi's overlay waits (the daemon gives up at 120 s).
const CANDI_TIMEOUT: Duration = Duration::from_secs(110);

pub const NOBODY: &str =
    "nobody on the host to approve (run `tunnel pair` in a terminal, or attach candi)";

/// Asks every available source; `(approved, reason)`.
pub fn decide(r: &RequestView, session: &str) -> (bool, String) {
    use std::io::IsTerminal;
    let (tx, rx) = mpsc::channel::<Said>();
    let mut sources = 0;
    if std::io::stdin().is_terminal() {
        sources += 1;
        let tx = tx.clone();
        let prompt = prompt(r);
        std::thread::spawn(move || {
            let _ = tx.send(ask_terminal(&prompt));
        });
    }
    if let Some(dir) =
        operator_confirm::session_dir(session).filter(|d| d.parent().is_some_and(|p| p.exists()))
    {
        sources += 1;
        let tx = tx.clone();
        let r = r.clone();
        std::thread::spawn(move || {
            let said = match Broker::start(&dir, CANDI_TIMEOUT) {
                Ok(b) => from_verdict(b.ask(&Ask {
                    client: format!("tunnel device {}", r.name),
                    tool: "tunnel pair".into(),
                    why: format!(
                        "pair device {} ({}) with this host as {}",
                        r.name,
                        &r.device[..r.device.len().min(12)],
                        r.mode
                    ),
                    args: r.device.clone(),
                    ..Default::default()
                })),
                Err(_) => None,
            };
            let _ = tx.send(said);
        });
    }
    drop(tx);
    first_answer(sources, rx)
}

/// The first decision among `sources` answers; all "cannot answer" (or
/// none at all): refused.
pub fn first_answer(sources: usize, rx: mpsc::Receiver<Said>) -> (bool, String) {
    for _ in 0..sources {
        match rx.recv() {
            Ok(Some(d)) => return d,
            Ok(None) => continue,
            Err(_) => break,
        }
    }
    (false, NOBODY.into())
}

pub fn from_verdict(v: Verdict) -> Said {
    match v {
        Verdict::Once | Verdict::Kind => Some((true, "approved in candi".into())),
        Verdict::Denied => Some((false, "denied in candi".into())),
        Verdict::TimedOut => Some((false, "timed out waiting for approval in candi".into())),
        Verdict::Nobody => None,
    }
}

fn prompt(r: &RequestView) -> String {
    format!(
        "Pair device \"{}\" ({}) as {}? [y/N] ",
        r.name,
        &r.device[..r.device.len().min(12)],
        r.mode
    )
}

fn ask_terminal(prompt: &str) -> Said {
    use std::io::{BufRead, Write};
    eprint!("{prompt}");
    std::io::stderr().flush().ok();
    let mut line = String::new();
    match std::io::stdin().lock().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(parse_yes(&line)),
    }
}

/// `y`/`yes` approves; anything else denies.
pub fn parse_yes(line: &str) -> (bool, String) {
    let a = line.trim().to_ascii_lowercase();
    if a == "y" || a == "yes" {
        (true, "approved on the host terminal".into())
    } else {
        (false, "denied on the host terminal".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tunnel_approval_first_answer_wins_and_nobody_refuses() {
        let (tx, rx) = mpsc::channel();
        drop(tx);
        assert_eq!(first_answer(0, rx), (false, NOBODY.into()));

        // candi has nobody attached, the terminal says yes.
        let (tx, rx) = mpsc::channel();
        tx.send(from_verdict(Verdict::Nobody)).unwrap();
        tx.send(Some(parse_yes("Y\n"))).unwrap();
        assert!(first_answer(2, rx).0);

        // Both cannot answer.
        let (tx, rx) = mpsc::channel();
        tx.send(None).unwrap();
        tx.send(None).unwrap();
        assert_eq!(first_answer(2, rx).1, NOBODY);

        assert!(!parse_yes("n").0);
        assert!(!parse_yes("").0);
        assert_eq!(
            from_verdict(Verdict::Denied),
            Some((false, "denied in candi".into()))
        );
        assert!(from_verdict(Verdict::Kind).unwrap().0);
    }
}
