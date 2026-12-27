//! One native watcher per active checkout. Observe parents so an atomic
//! replacement keeps working. Only a viewer's own relative names go back.
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
    time::Duration,
};

use notify::{
    Config, Event, EventKind, EventKindMask, PathOp, RecommendedWatcher, RecursiveMode,
    WatchPathConfig, Watcher, event::ModifyKind,
};
use serde::Deserialize;
use tokio::sync::{Notify, mpsc, watch};

use super::worker::check_path;

const EXPANDED: usize = 24;
const MAX_WATCHES: usize = 80;
// Bits 0 to 24 represent the root and the expanded folders in this view.
const FILE: u32 = 1 << 25;
const GIT: u32 = 1 << 26;
const REBIND: u32 = 1 << 27;
const WAITING: u32 = 1 << 28;
const SETTLE: Duration = Duration::from_millis(150);

type Pipe = mpsc::Sender<Vec<u8>>;
type Views = Vec<Arc<View>>;

#[derive(Default)]
pub(super) struct Subscriptions {
    views: watch::Sender<Views>,
    wake: Arc<Notify>,
}

#[derive(Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
struct Route {
    path: Option<String>,
    directories: Vec<String>,
    paused: bool,
    git: bool,
}

impl Route {
    fn parent(&self) -> Option<&Path> {
        Path::new(self.path.as_ref()?).parent()
    }
}

struct View {
    route: Route,
    answers: mpsc::WeakSender<Vec<u8>>,
    fallback: AtomicBool,
    pending: AtomicU32,
}

impl Subscriptions {
    pub(super) fn is_empty(&self) -> bool {
        self.views.borrow().is_empty()
    }

    pub(super) fn start(&self, root: PathBuf) {
        tokio::spawn(follow(root, self.views.subscribe(), self.wake.clone()));
    }

    pub(super) fn update(&self, answers: &Pipe, frame: &[u8]) {
        if frame.len() > 128 * 1024 {
            return;
        }
        let Ok(mut route) = serde_json::from_slice::<Route>(frame) else {
            return;
        };
        route.path = route.path.filter(|p| check_path(p).is_ok());
        route.directories.truncate(EXPANDED);
        for dir in &mut route.directories {
            if dir.ends_with('/') {
                dir.pop();
            }
        }
        route.directories.retain(|d| check_path(d).is_ok());
        route.directories.sort_unstable();
        route.directories.dedup();
        route.directories.insert(0, String::new());
        self.views.send_if_modified(|views| {
            if let Some(i) = views.iter().position(|v| v.belongs(answers)) {
                if views[i].route == route {
                    return false;
                }
                // Siblings share the same watch. Change only the selected
                // name, preserving any pending Git and folder invalidations.
                // Callbacks read this table under the watch lock. Wake the
                // delivery task without signalling a change of watched paths.
                if !route.paused
                    && let Some(view) = Arc::get_mut(&mut views[i])
                    && !view.fallback.load(Relaxed)
                    && view.route.git == route.git
                    && view.route.directories == route.directories
                    && view.route.parent() == route.parent()
                {
                    view.route.path = route.path;
                    view.pending.fetch_or(FILE, Relaxed);
                    self.wake.notify_one();
                    return false;
                }
                views.swap_remove(i);
            }
            if !route.paused {
                views.push(Arc::new(View {
                    route,
                    answers: answers.downgrade(),
                    fallback: AtomicBool::new(false),
                    pending: AtomicU32::new(WAITING),
                }));
            }
            true
        });
    }

    pub(super) fn remove(&self, answers: &Pipe) {
        self.views.send_if_modified(|views| {
            let count = views.len();
            views.retain(|v| !v.belongs(answers));
            views.len() != count
        });
    }

    pub(super) fn refresh(&self) {
        for view in self.views.borrow().iter() {
            view.pending.fetch_or(FILE | GIT, Relaxed);
        }
        self.wake.notify_one();
    }
}

impl View {
    fn belongs(&self, pipe: &Pipe) -> bool {
        self.answers.upgrade().is_some_and(|p| p.same_channel(pipe))
    }

    fn all(&self) -> u32 {
        FILE | GIT | ((1 << self.route.directories.len()) - 1)
    }

    fn folders(&self) -> impl Iterator<Item = &Path> {
        self.route.directories.iter().map(Path::new)
    }

    fn ready(&self, root: &Path, listening: Option<&Listening>) {
        let missing = listening.is_none_or(|c| {
            self.route
                .parent()
                .into_iter()
                .chain(self.folders())
                .any(|p| !c.paths.contains(&root.join(p)))
        });
        let previous = self.fallback.swap(missing, Relaxed);
        if self.pending.fetch_and(!WAITING, Relaxed) & WAITING != 0 || previous != missing {
            self.pending.fetch_or(self.all(), Relaxed);
        }
    }

    fn flags(&self, root: &Path, event: &notify::Result<Event>) -> u32 {
        let Ok(event) = event else { return self.all() };
        if event.need_rescan() {
            return self.all();
        }
        let structural = matches!(
            event.kind,
            EventKind::Create(_)
                | EventKind::Remove(_)
                | EventKind::Modify(ModifyKind::Name(_))
                | EventKind::Any
        );
        let mut flags = if self.route.git { GIT } else { 0 };
        let file = self.route.path.as_deref().map(Path::new);
        for path in &event.paths {
            // External watches are limited to verified linked-worktree metadata.
            let Ok(name) = path.strip_prefix(root) else {
                flags |= GIT;
                continue;
            };
            if name.starts_with(".git") {
                flags |= GIT;
                if structural && name == Path::new(".git") {
                    flags |= REBIND;
                }
                continue;
            }
            if file == Some(name) {
                flags |= FILE | GIT;
            } else if structural && !name.as_os_str().is_empty() {
                // A rename can move the whole containing directory. Linux
                // also retires a watch when the directory disappears.
                if file.is_some_and(|file| file.starts_with(name)) {
                    flags |= FILE | GIT | REBIND;
                }
                if let Some(i) = self.folders().position(|dir| dir == name) {
                    flags |= (1 << i) | GIT | REBIND;
                }
            }
            if let Some(parent) = name.parent()
                && let Some(i) = self.folders().position(|dir| parent == dir)
            {
                flags |= GIT;
                if structural {
                    flags |= 1 << i;
                }
            }
        }
        flags
    }

    fn flush(&self, wake: &Notify) -> bool {
        if matches!(self.pending.load(Relaxed), 0 | WAITING..) {
            return false;
        }
        let Some(pipe) = self.answers.upgrade() else {
            return false;
        };
        let Ok(room) = pipe.try_reserve() else {
            if !pipe.is_closed() {
                wake.notify_one();
            }
            return false;
        };
        let flags = self.pending.swap(0, Relaxed);
        let directories: Vec<_> = self
            .route
            .directories
            .iter()
            .enumerate()
            .filter_map(|(i, dir)| (flags & (1 << i) != 0).then_some(dir))
            .collect();
        let notice = serde_json::json!({"event":"changed", "directories":directories,
            "file":flags & FILE != 0 && self.route.path.is_some(), "tree": !directories.is_empty(),
            "git":flags & GIT != 0, "fallback":self.fallback.load(Relaxed)});
        room.send(notice.to_string().into_bytes());
        flags & REBIND != 0
    }
}

struct Listening {
    _watcher: RecommendedWatcher,
    paths: BTreeSet<PathBuf>,
}

fn listen(
    root: &Path,
    views: &Views,
    current: Option<Listening>,
    routes: watch::Receiver<Views>,
    wake: Arc<Notify>,
) -> Option<Listening> {
    if views.is_empty() {
        return None;
    }
    let mut paths = BTreeSet::from([root.to_owned()]);
    if let Some(git) = crate::worktree::git_directory(root) {
        for path in [git.join("logs"), git.join("refs/heads"), git] {
            if path.is_dir() {
                paths.insert(path);
            }
        }
    }
    // Prefer open files to expanded folders when there are many viewers.
    let parents = views.iter().filter_map(|v| v.route.parent());
    let containers = parents.clone().filter_map(Path::parent);
    let folders = views.iter().flat_map(|v| v.folders());
    for name in parents.chain(containers).chain(folders) {
        if paths.len() >= MAX_WATCHES {
            break;
        }
        paths.insert(root.join(name));
    }
    // Reject intermediate symlinks that could redirect a watch outside the
    // checkout.
    paths.retain(|p| {
        kodosi_os::fs::canonicalize(p).as_deref().ok() == Some(p.as_path()) && p.is_dir()
    });
    if current.as_ref().is_some_and(|c| c.paths == paths) {
        return current;
    }
    let root = root.to_owned();
    let handler = move |event| {
        for view in routes.borrow().iter() {
            let flags = view.flags(&root, &event);
            if flags != 0 && view.pending.fetch_or(flags, Relaxed) == 0 {
                wake.notify_one();
            }
        }
    };
    let config = Config::default()
        .with_follow_symlinks(false)
        .with_event_kinds(EventKindMask::CORE | EventKindMask::ACCESS_CLOSE);
    let Ok(mut watcher) = RecommendedWatcher::new(handler, config) else {
        return current;
    };
    let mode = WatchPathConfig::new(RecursiveMode::NonRecursive).with_dereference_symlinks(false);
    if watcher
        .update_paths(
            paths
                .iter()
                .map(|p| PathOp::Watch(p.clone(), mode.clone()))
                .collect(),
        )
        .is_err()
    {
        return current;
    }
    Some(Listening {
        _watcher: watcher,
        paths,
    })
}

async fn follow(root: PathBuf, mut views: watch::Receiver<Views>, wake: Arc<Notify>) {
    let mut current: Option<Listening> = None;
    let mut rebind = false;
    loop {
        if rebind
            || tokio::select! {
                result = views.changed() => {
                    if result.is_err() { break; }
                    true
                }
                () = wake.notified() => false,
            }
        {
            let targets = views.borrow_and_update().clone();
            let (path, active, pulse) = (root.clone(), views.clone(), wake.clone());
            let wanted = targets.clone();
            current = tokio::task::spawn_blocking(move || {
                listen(&path, &wanted, current.filter(|_| !rebind), active, pulse)
            })
            .await
            .ok()
            .flatten();
            // The initial refresh comes after registration, covering
            // writes made between the first read and watch setup.
            for view in targets {
                view.ready(&root, current.as_ref());
            }
        }
        // A fixed window bounds bursts without waiting for a quiet checkout.
        tokio::time::sleep(SETTLE).await;
        rebind = false;
        for view in views.borrow().iter() {
            rebind |= view.flush(&wake);
        }
    }
    tokio::task::spawn_blocking(move || drop(current));
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::RenameMode;

    #[test]
    fn switching_between_siblings_preserves_pending_changes_without_a_tree_rescan() {
        let changes = Subscriptions::default();
        let (pane, mut replies) = mpsc::channel(1);
        changes.update(&pane, br#"{"path":"src/a.rs","directories":["src"]}"#);
        let root = Path::new("checkout");
        let edit = Ok(
            Event::new(EventKind::Create(notify::event::CreateKind::File))
                .add_path(root.join("src/third.rs")),
        );
        {
            let views = changes.views.borrow();
            let view = &views[0];
            view.pending.store(view.flags(root, &edit), Relaxed);
        }
        for path in ["src/b.rs", "src/a.rs"] {
            changes.update(
                &pane,
                serde_json::json!({"path":path,"directories":["src"]})
                    .to_string()
                    .as_bytes(),
            );
            changes.views.borrow()[0].flush(&changes.wake);
            let event: serde_json::Value =
                serde_json::from_slice(&replies.try_recv().unwrap()).unwrap();
            assert_eq!(event["file"], true);
            assert_eq!(event["git"], path == "src/b.rs");
            let folders = if path == "src/b.rs" {
                vec!["src"]
            } else {
                vec![]
            };
            assert_eq!(event["directories"], serde_json::json!(folders));
        }
    }

    #[test]
    fn a_replacement_wakes_both_views_without_sending_other_viewers_paths() {
        let changes = Subscriptions::default();
        let (file, mut reads) = mpsc::channel(1);
        let (git, mut status) = mpsc::channel(1);
        changes.update(
            &file,
            br#"{"op":"watch","path":"src/lib.rs","directories":["src"]}"#,
        );
        changes.update(
            &git,
            br#"{"op":"watch","git":true,"directories":["tests"]}"#,
        );
        let root = Path::new("checkout");
        let rename = Ok(
            Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Both)))
                .add_path(root.join("src/temporary"))
                .add_path(root.join("src/lib.rs")),
        );
        for view in changes.views.borrow().iter() {
            view.pending.store(view.flags(root, &rename), Relaxed);
            view.flush(&changes.wake);
        }
        let read: serde_json::Value = serde_json::from_slice(&reads.try_recv().unwrap()).unwrap();
        assert_eq!(read["file"], true);
        assert_eq!(read["directories"], serde_json::json!(["src"]));
        let other = status.try_recv().unwrap();
        assert!(!str::from_utf8(&other).unwrap().contains("src"));
        let other: serde_json::Value = serde_json::from_slice(&other).unwrap();
        assert_eq!(other["git"], true);
        assert_eq!(other["file"], false);
        assert_eq!(other["directories"], serde_json::json!([]));
        changes.update(&file, br#"{"op":"watch","paused":true}"#);
        changes.remove(&git);
        assert!(changes.views.borrow().is_empty());
    }
}
