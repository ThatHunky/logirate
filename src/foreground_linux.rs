//! What the user is doing, on Linux: the running processes. The focused window isn't read yet
//! (Wayland doesn't offer it to ordinary programs), so rules for focused apps never match.

use std::collections::HashSet;

#[derive(Debug, Default, Clone)]
pub struct Foreground {
    /// Lower-case full path.
    pub path: String,
    /// Lower-case file name.
    pub exe: String,
    /// Lower-case window title.
    pub title: String,
}

pub fn foreground() -> Option<Foreground> {
    None
}

/// Lower-case file names of all running processes. Native programs are listed with `.exe` added
/// too, so `cs2.exe` in a config from Windows also matches the Linux build, `cs2`.
pub fn running_exes() -> HashSet<String> {
    let mut out = HashSet::new();
    for p in processes() {
        p.names().for_each(|name| add(&mut out, name));
    }
    out
}

/// The running programs to offer for new rules, sorted: the user's own, without system helpers.
pub fn running_apps() -> Vec<String> {
    let mut apps: Vec<String> = processes()
        .filter_map(|p| {
            // Programs of other users don't show their file.
            let exe = p.exe?;
            let arg0 = file_name(&p.arg0);
            if arg0.ends_with(".exe") {
                return Some(arg0);
            }
            (!is_helper(&exe)).then(|| file_name(&exe))
        })
        .filter(|name| !name.is_empty())
        .collect();
    apps.sort();
    apps.dedup();
    apps
}

/// True for programs the system runs in the background. Apps like Firefox live in /usr/lib64.
fn is_helper(exe: &str) -> bool {
    ["/usr/lib/", "/usr/libexec/", "/usr/lib64/libexec/", "/usr/sbin/"].iter().any(|d| exe.starts_with(d))
}

struct Process {
    exe: Option<String>,
    arg0: String,
}

impl Process {
    /// The paths that say which program this is. Programs can write anything into their first
    /// argument, so it only counts if there is nothing better, or for Windows games: there the
    /// program file is Wine itself, and the first argument is the game's .exe.
    fn names(&self) -> impl Iterator<Item = &str> {
        let arg0 = (self.exe.is_none() || self.arg0.to_lowercase().ends_with(".exe")).then_some(self.arg0.as_str());
        self.exe.as_deref().into_iter().chain(arg0)
    }
}

fn processes() -> impl Iterator<Item = Process> {
    std::fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|entry| {
        if !entry.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let exe = std::fs::read_link(entry.path().join("exe")).ok().map(|exe| {
            let exe = exe.to_string_lossy();
            exe.strip_suffix(" (deleted)").unwrap_or(&exe).to_string()
        });
        let cmdline = std::fs::read(entry.path().join("cmdline")).unwrap_or_default();
        let arg0 = String::from_utf8_lossy(cmdline.split(|&b| b == 0).next().unwrap_or_default()).into_owned();
        Some(Process { exe, arg0 })
    })
}

/// Lower-case last part of a Linux or Windows path.
fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or_default().to_lowercase()
}

fn add(out: &mut HashSet<String>, path: &str) {
    let name = file_name(path);
    if name.is_empty() {
        return;
    }
    if !name.ends_with(".exe") {
        out.insert(format!("{name}.exe"));
    }
    out.insert(name);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_with_and_without_exe() {
        let mut out = HashSet::new();
        add(&mut out, "/games/linuxsteamrt64/cs2");
        add(&mut out, r"Z:\Games\Some Game\Game.EXE");
        add(&mut out, "");
        assert_eq!(out, HashSet::from(["cs2", "cs2.exe", "game.exe"].map(String::from)));
    }

    #[test]
    fn process_titles_are_not_names() {
        let names = |exe: Option<&str>, arg0: &str| {
            let p = Process { exe: exe.map(String::from), arg0: arg0.into() };
            p.names().map(file_name).collect::<Vec<_>>()
        };
        assert_eq!(names(Some("/usr/bin/worker"), "worker: indexing /games/cs2"), ["worker"]);
        assert_eq!(names(Some("/opt/wine/wine64-preloader"), r"Z:\Games\Game.EXE"), ["wine64-preloader", "game.exe"]);
        assert_eq!(names(None, "/usr/bin/cs2"), ["cs2"]);
    }

    #[test]
    fn helpers_are_not_offered() {
        assert!(!is_helper("/usr/lib64/firefox/firefox"));
        assert!(is_helper("/usr/lib/systemd/systemd"));
        assert!(is_helper("/usr/libexec/kf6/kscreen_backend_launcher"));
    }

    #[test]
    fn finds_this_process() {
        let me = std::env::current_exe().unwrap();
        assert!(running_exes().contains(&me.file_name().unwrap().to_string_lossy().to_lowercase()));
    }
}
