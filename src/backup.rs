//! Automatic backups of unsaved work, kept apart from the user's project files.
//!
//! Every running editor holds a locked session file that names the backup of its unsaved
//! work. A session file that nobody holds the lock of was left behind by a crash.

use crate::{document::SharedDocument, model::Design, storage};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// How long a change may exist before it is backed up.
const BACKUP_DELAY: Duration = Duration::from_secs(10);
/// Edits within this time update the same backup; later ones start another version.
const VERSION_INTERVAL: Duration = Duration::from_secs(10 * 60);
const KEPT_BACKUPS: usize = 30;
const EXTENSION: &str = "buttonstudio";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backup {
    pub path: PathBuf,
    /// Name of the project the backup was made from.
    pub name: String,
    pub modified: SystemTime,
}

enum Job {
    Write {
        design: Box<Design>,
        path: PathBuf,
    },
    /// The work is saved in its project file.
    Settled,
}

pub struct Backups {
    directory: PathBuf,
    session_path: PathBuf,
    jobs: Option<Sender<Job>>,
    errors: Receiver<String>,
    worker: Option<JoinHandle<()>>,
    /// The backup being updated and when it was started.
    current: Option<(PathBuf, Instant)>,
    last: Option<Design>,
    changed_at: Option<Instant>,
    unsaved: bool,
}

impl Backups {
    /// Starts a session and returns the unsaved work that crashed sessions left behind.
    pub fn open(directory: &Path) -> io::Result<(Self, Vec<Backup>)> {
        fs::create_dir_all(directory)?;
        let recovered = take_crashed_sessions(directory);
        let (session_path, session) = start_session(directory)?;
        let (jobs, received_jobs) = mpsc::channel();
        let (error_sender, errors) = mpsc::channel();
        let folder = directory.to_owned();
        let worker = std::thread::Builder::new()
            .name("backups".into())
            .spawn(move || run_worker(&folder, session, received_jobs, error_sender))?;
        let backups = Self {
            directory: directory.to_owned(),
            session_path,
            jobs: Some(jobs),
            errors,
            worker: Some(worker),
            current: None,
            last: None,
            changed_at: None,
            unsaved: false,
        };
        Ok((backups, recovered))
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// Call regularly. Returns when to call again to back up a change that is still waiting.
    pub fn track(
        &mut self,
        design: &Design,
        name: &str,
        edited: bool,
        now: Instant,
    ) -> Option<Duration> {
        if !edited {
            self.changed_at = None;
            if std::mem::take(&mut self.unsaved) {
                self.send(Job::Settled);
            }
            return None;
        }
        if self.unsaved && self.last.as_ref() == Some(design) {
            self.changed_at = None;
            return None;
        }
        let waited = now.saturating_duration_since(*self.changed_at.get_or_insert(now));
        if waited < BACKUP_DELAY {
            return Some(BACKUP_DELAY - waited);
        }
        self.write(design, name, now);
        None
    }

    /// Backs up without waiting, for work that is about to be discarded.
    pub fn back_up_now(&mut self, design: &Design, name: &str) {
        if !self.unsaved || self.last.as_ref() != Some(design) {
            self.write(design, name, Instant::now());
        }
    }

    /// Another project is being edited: leave the previous one's backups alone.
    pub fn start_project(&mut self) {
        self.current = None;
        self.last = None;
        self.changed_at = None;
        if std::mem::take(&mut self.unsaved) {
            self.send(Job::Settled);
        }
    }

    pub fn take_error(&self) -> Option<String> {
        self.errors.try_iter().last()
    }

    /// Finishes pending writes. Unless `settled`, the next start offers the unsaved work.
    pub fn close(mut self, settled: bool) {
        if settled {
            self.send(Job::Settled);
        }
        let keep_session = self.unsaved && !settled;
        self.finish_worker();
        if !keep_session {
            let _ = fs::remove_file(&self.session_path);
        }
    }

    fn write(&mut self, design: &Design, name: &str, now: Instant) {
        let path = match &self.current {
            Some((path, started)) if now.saturating_duration_since(*started) < VERSION_INTERVAL => {
                path.clone()
            }
            _ => {
                let path = new_backup_path(&self.directory, name);
                self.current = Some((path.clone(), now));
                path
            }
        };
        self.last = Some(design.clone());
        self.changed_at = None;
        self.unsaved = true;
        self.send(Job::Write {
            design: Box::new(design.clone()),
            path,
        });
    }

    fn send(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(job);
        }
    }

    fn finish_worker(&mut self) {
        self.jobs = None;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for Backups {
    fn drop(&mut self) {
        self.finish_worker();
    }
}

fn run_worker(directory: &Path, mut session: File, jobs: Receiver<Job>, errors: Sender<String>) {
    for job in jobs {
        let result = match job {
            Job::Write { design, path } => design
                .to_project_json_with_preview(None)
                .and_then(|json| {
                    storage::write_file(&path, &json).map_err(|error| error.to_string())
                })
                .and_then(|()| {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    record_unsaved(&mut session, &name).map_err(|error| error.to_string())
                })
                .map(|()| prune(directory)),
            Job::Settled => record_unsaved(&mut session, "").map_err(|error| error.to_string()),
        };
        if let Err(error) = result {
            let _ = errors.send(error);
        }
    }
}

fn record_unsaved(session: &mut File, name: &str) -> io::Result<()> {
    session.set_len(0)?;
    session.seek(SeekFrom::Start(0))?;
    session.write_all(name.as_bytes())?;
    session.sync_all()
}

/// The session file gets its final name only once it is locked, so that another
/// instance cannot mistake it for an abandoned one.
fn start_session(directory: &Path) -> io::Result<(PathBuf, File)> {
    let name = format!("{}-{}", unique_millis(), std::process::id());
    let starting = directory.join(format!("{name}.starting"));
    let path = directory.join(format!("{name}.session"));
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&starting)?;
    file.try_lock().map_err(io::Error::from)?;
    fs::rename(&starting, &path)?;
    Ok((path, file))
}

fn take_crashed_sessions(directory: &Path) -> Vec<Backup> {
    let mut recovered = Vec::new();
    for path in files_with_extension(directory, "session") {
        let Ok(mut file) = OpenOptions::new().read(true).write(true).open(&path) else {
            continue;
        };
        if file.try_lock().is_err() {
            continue;
        }
        let mut name = String::new();
        if file.read_to_string(&mut name).is_ok() && !name.is_empty() {
            // Only ever look inside the backup folder.
            let name = Path::new(&name).file_name().unwrap_or_default();
            recovered.extend(backup_at(directory.join(name)));
        }
        drop(file);
        let _ = fs::remove_file(&path);
    }
    recovered.sort_by_key(|backup| std::cmp::Reverse(backup.modified));
    recovered
}

/// All backups, newest first.
pub fn list(directory: &Path) -> Vec<Backup> {
    let mut backups = files_with_extension(directory, EXTENSION)
        .into_iter()
        .filter_map(backup_at)
        .collect::<Vec<_>>();
    backups.sort_by(|a, b| (b.modified, &b.path).cmp(&(a.modified, &a.path)));
    backups
}

fn files_with_extension(directory: &Path, extension: &str) -> Vec<PathBuf> {
    fs::read_dir(directory)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|value| value == extension))
        .collect()
}

/// Reads the details of a file named like a backup; anything else is not ours.
fn backup_at(path: PathBuf) -> Option<Backup> {
    let (stamp, name) = path.file_stem()?.to_str()?.split_once('-')?;
    stamp.parse::<u64>().ok()?;
    let name = name.to_owned();
    let metadata = fs::metadata(&path).ok().filter(fs::Metadata::is_file)?;
    Some(Backup {
        name,
        modified: metadata.modified().ok()?,
        path,
    })
}

fn prune(directory: &Path) {
    for backup in list(directory).into_iter().skip(KEPT_BACKUPS) {
        let _ = fs::remove_file(backup.path);
    }
}

fn new_backup_path(directory: &Path, name: &str) -> PathBuf {
    let name = name
        .chars()
        .map(|character| match character {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            other if other.is_control() => '_',
            other => other,
        })
        .take(40)
        .collect::<String>();
    directory.join(format!("{}-{name}.{EXTENSION}", unique_millis()))
}

/// Milliseconds since 1970, never the same twice in this process.
fn unique_millis() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as u64);
    let previous = LAST
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |last| {
            Some(now.max(last + 1))
        })
        .unwrap_or(0);
    now.max(previous + 1)
}

/// Where this platform keeps application data.
pub fn default_directory() -> Option<PathBuf> {
    let base = if cfg!(target_os = "windows") {
        PathBuf::from(std::env::var_os("APPDATA")?)
    } else if cfg!(target_os = "macos") {
        std::env::home_dir()?.join("Library/Application Support")
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| Some(std::env::home_dir()?.join(".local/share")))?
    };
    Some(base.join("Button Designer").join("Backups"))
}

pub fn age_label(modified: SystemTime, now: SystemTime) -> String {
    let minutes = now.duration_since(modified).unwrap_or_default().as_secs() / 60;
    let count = |value: u64, unit: &str| {
        let plural = if value == 1 { "" } else { "s" };
        format!("{value} {unit}{plural} ago")
    };
    match minutes {
        0 => "just now".into(),
        1..60 => count(minutes, "minute"),
        60..1440 => count(minutes / 60, "hour"),
        _ => count(minutes / 1440, "day"),
    }
}

/// Lets the platform ask, outside of a frame, whether quitting would lose work.
pub struct QuitGuard {
    document: SharedDocument,
    seen_revision: AtomicU64,
    edited: AtomicBool,
    requested: AtomicBool,
}

impl QuitGuard {
    pub(crate) fn new(document: SharedDocument) -> Self {
        Self {
            seen_revision: AtomicU64::new(document.revision()),
            document,
            edited: AtomicBool::new(false),
            requested: AtomicBool::new(false),
        }
    }

    pub(crate) fn update(&self, edited: bool, revision: u64) {
        self.edited.store(edited, Ordering::Release);
        self.seen_revision.store(revision, Ordering::Release);
    }

    pub(crate) fn take_request(&self) -> bool {
        self.requested.swap(false, Ordering::AcqRel)
    }

    /// Whether the application may quit right away. Otherwise the editor asks the user.
    pub fn may_quit(&self) -> bool {
        // An MCP edit may not have reached the editor yet.
        let unseen = self.document.revision() != self.seen_revision.load(Ordering::Acquire);
        if !unseen && !self.edited.load(Ordering::Acquire) {
            return true;
        }
        self.requested.store(true, Ordering::Release);
        self.document.wake_editor();
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn design(text: &str) -> Design {
        let mut design = Design::default();
        design.add_text(text.into());
        design
    }

    fn read(backup: &Backup) -> Design {
        Design::from_project_json(&fs::read(&backup.path).unwrap(), None).unwrap()
    }

    #[test]
    fn waits_then_updates_one_version_and_later_starts_another() {
        let folder = tempfile::tempdir().unwrap();
        let (mut backups, recovered) = Backups::open(folder.path()).unwrap();
        assert!(recovered.is_empty());
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let (first, second, third) = (design("1"), design("2"), design("3"));

        assert_eq!(
            backups.track(&first, "Größe: a/b", true, at(0)),
            Some(BACKUP_DELAY)
        );
        // Continuous editing does not postpone the backup.
        assert!(backups.track(&second, "Größe: a/b", true, at(6)).is_some());
        assert!(backups.track(&second, "Größe: a/b", true, at(10)).is_none());
        assert!(backups.track(&third, "Größe: a/b", true, at(20)).is_some());
        assert!(backups.track(&third, "Größe: a/b", true, at(30)).is_none());
        assert!(backups.track(&first, "Größe: a/b", true, at(700)).is_some());
        assert!(backups.track(&first, "Größe: a/b", true, at(710)).is_none());
        backups.close(true);

        let mut list = list(folder.path());
        assert_eq!(list.len(), 2);
        assert!(list.iter().all(|backup| backup.name == "Größe_ a_b"));
        list.sort_by(|a, b| a.path.cmp(&b.path));
        assert_eq!(read(&list[0]), third);
        assert_eq!(read(&list[1]), first);
    }

    #[test]
    fn only_a_crashed_session_with_unsaved_work_is_offered() {
        let folder = tempfile::tempdir().unwrap();
        let work = design("unsaved");

        // Still running: another instance must leave it alone.
        let (mut running, _) = Backups::open(folder.path()).unwrap();
        running.back_up_now(&work, "Mine");
        let (other, recovered) = Backups::open(folder.path()).unwrap();
        assert!(recovered.is_empty());
        other.close(true);

        // Dropping without closing leaves the session as a crash would.
        drop(running);
        let (mut next, recovered) = Backups::open(folder.path()).unwrap();
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].name, "Mine");
        assert_eq!(read(&recovered[0]), work);

        // Saved before the crash: nothing to offer.
        next.back_up_now(&design("other"), "Mine");
        next.track(&design("other"), "Mine", false, Instant::now());
        drop(next);
        let (last, recovered) = Backups::open(folder.path()).unwrap();
        assert!(recovered.is_empty());
        last.close(true);
        assert!(files_with_extension(folder.path(), "session").is_empty());
    }

    #[test]
    fn keeps_the_newest_backups_and_never_touches_foreign_files() {
        let folder = tempfile::tempdir().unwrap();
        let foreign = folder.path().join("my-own.buttonstudio");
        fs::write(&foreign, b"keep").unwrap();
        let mut paths = Vec::new();
        for index in 0..KEPT_BACKUPS + 3 {
            let path = new_backup_path(folder.path(), "x");
            fs::write(&path, b"{}").unwrap();
            let time = UNIX_EPOCH + Duration::from_secs(1_000 + index as u64);
            File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(time)
                .unwrap();
            paths.push(path);
        }
        prune(folder.path());
        assert_eq!(list(folder.path()).len(), KEPT_BACKUPS);
        assert!(paths[..3].iter().all(|path| !path.exists()));
        assert!(foreign.exists());
    }

    #[test]
    fn a_failed_backup_is_reported() {
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("backups");
        let (mut backups, _) = Backups::open(&target).unwrap();
        fs::remove_dir_all(&target).unwrap();
        backups.back_up_now(&design("lost"), "x");
        backups.finish_worker();
        assert!(backups.take_error().is_some());
    }

    #[test]
    fn ages_read_naturally() {
        let now = UNIX_EPOCH + Duration::from_secs(1_000_000);
        let age = |seconds| age_label(now - Duration::from_secs(seconds), now);
        assert_eq!(age(20), "just now");
        assert_eq!(age(60), "1 minute ago");
        assert_eq!(age(7_300), "2 hours ago");
        assert_eq!(age(90_000), "1 day ago");
    }
}
