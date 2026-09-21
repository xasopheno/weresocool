//! The file watcher and the parse worker: detection on one thread, the
//! parse on another, the swap on the UI thread. A parse of a dense piece
//! takes hundreds of milliseconds; the window must not freeze for it.

use notify::{Config, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver, Sender, SyncSender, TryRecvError};
use weresocool::interpretable::InputType::{Filename, Language};
use weresocool::manager::{prepare_live, LivePrepared};

/// Watch the piece; every save sends one `()`, bursts coalesced.
///
/// On macOS a file watch is a directory watch underneath, and events for
/// the piece's neighbours arrive too — the `.ui.json` this host writes
/// beside it, for one, which reloaded the surface once a second and
/// snapped every knob back. Only an event naming the piece counts.
pub fn watch_file(path: &Path) -> Receiver<()> {
    let (tx, rx): (SyncSender<()>, Receiver<()>) = sync_channel(1);
    let path = path.to_path_buf();
    let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
    std::thread::Builder::new()
        .name("weresocool-ui-watch".into())
        .spawn(move || {
            let (ntx, nrx) = std::sync::mpsc::channel();
            let Ok(mut watcher) = RecommendedWatcher::new(ntx, Config::default()) else { return };
            if let Err(e) = watcher.watch(path.as_ref(), RecursiveMode::NonRecursive) {
                eprintln!("[watch] cannot watch {}: {e}", path.display());
                return;
            }
            while let Ok(event) = nrx.recv() {
                if std::env::var_os("WSC_WATCH_DEBUG").is_some() {
                    eprintln!("[watch] {event:?}");
                }
                let Ok(event) = event else { continue };
                let is_piece = |event: &notify::Event| event.paths.iter().any(|p| p == &path || p == &canonical || p.canonicalize().ok().as_ref() == Some(&canonical));
                if !is_piece(&event) {
                    continue;
                }
                // Editors write in more than one step — a temp file, a
                // rename, a chmod — and each step is an event. Sleeping after
                // each one sent each one on as its own reload, six for a
                // save. Wait instead for the file to go quiet.
                let quiet = std::time::Duration::from_millis(150);
                let mut deadline = std::time::Instant::now() + quiet;
                loop {
                    let now = std::time::Instant::now();
                    if now >= deadline {
                        break;
                    }
                    match nrx.recv_timeout(deadline - now) {
                        Ok(Ok(ev)) if is_piece(&ev) => deadline = std::time::Instant::now() + quiet,
                        Ok(_) => {}
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => break,
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                    }
                }
                let _ = tx.try_send(());
            }
        })
        .expect("spawn watcher");
    rx
}

pub struct ParseJob {
    pub generation: u64,
    /// The text to parse. `None` reads the file; `Some` is the piece as
    /// the surface has edited it, which has not been written to disk.
    pub source: Option<String>,
}

pub struct ReloadMsg {
    pub generation: u64,
    pub result: Result<LivePrepared, String>,
}

/// A thread that parses on request and reports back.
pub fn parse_worker(filename: String, cwd: PathBuf) -> (Sender<ParseJob>, Receiver<ReloadMsg>) {
    let (job_tx, job_rx) = std::sync::mpsc::channel::<ParseJob>();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<ReloadMsg>();
    std::thread::Builder::new()
        .name("weresocool-ui-parse".into())
        .spawn(move || {
            while let Ok(job) = job_rx.recv() {
                // Only the newest request matters.
                let mut generation = job.generation;
                let mut source = job.source;
                loop {
                    match job_rx.try_recv() {
                        Ok(j) => {
                            generation = j.generation;
                            source = j.source;
                        }
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => return,
                    }
                }
                let result = match &source {
                    Some(text) => prepare_live(Language(text), Some(cwd.clone())),
                    None => prepare_live(Filename(&filename), Some(cwd.clone())),
                }
                .map_err(|e| e.to_string());
                if done_tx.send(ReloadMsg { generation, result }).is_err() {
                    return;
                }
            }
        })
        .expect("spawn parser");
    (job_tx, done_rx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_sibling_file_does_not_wake_the_watcher() {
        let dir = std::env::temp_dir().join(format!("wsc-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let piece = dir.join("piece.socool");
        std::fs::write(&piece, "{ f: 1, l: 1, g: 1, p: 0 }\nmain = { Sine }\n").unwrap();
        // FSEvents delivers late: let the piece's own creation settle, and
        // drain anything the watcher saw of it.
        std::thread::sleep(Duration::from_millis(1000));
        let rx = watch_file(&piece);
        while rx.recv_timeout(Duration::from_millis(1000)).is_ok() {}
        std::fs::write(dir.join("piece.socool.ui.json"), "{}").unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(1500)).is_err(), "the sidecar woke the watcher");
        std::fs::write(&piece, "{ f: 1, l: 1, g: 1, p: 0 }\nmain = { Saw }\n").unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(4000)).is_ok(), "the piece itself must");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A save is several events; one reload comes of it.
    #[test]
    fn a_burst_of_writes_is_one_reload() {
        let dir = std::env::temp_dir().join(format!("wsc-burst-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let piece = dir.join("piece.socool");
        std::fs::write(&piece, "{ f: 1, l: 1, g: 1, p: 0 }\nmain = { Sine }\n").unwrap();
        std::thread::sleep(Duration::from_millis(1000));
        let rx = watch_file(&piece);
        while rx.recv_timeout(Duration::from_millis(1000)).is_ok() {}
        // The way an editor saves: a temp file, a rename over the piece, a
        // touch — and a few writes for good measure, a few ms apart.
        let tmp = dir.join("piece.socool.tmp");
        for k in 0..4 {
            std::fs::write(&tmp, format!("{{ f: 1, l: 1, g: 1, p: 0 }}\nmain = {{ Fm {} }}\n", k + 1)).unwrap();
            std::fs::rename(&tmp, &piece).unwrap();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(rx.recv_timeout(Duration::from_millis(4000)).is_ok(), "one reload");
        assert!(rx.recv_timeout(Duration::from_millis(700)).is_err(), "and not a second one");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
