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
        // For Windows games the program file is Wine itself, and the first argument is the game's .exe.
        p.exe.iter().for_each(|exe| add(&mut out, exe));
        add(&mut out, &p.arg0);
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
            let helper = ["/usr/lib", "/usr/libexec", "/usr/sbin"].iter().any(|d| exe.starts_with(d));
            (!helper).then(|| file_name(&exe))
        })
        .filter(|name| !name.is_empty())
        .collect();
    apps.sort();
    apps.dedup();
    apps
}

struct Process {
    exe: Option<String>,
    arg0: String,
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
    fn finds_this_process() {
        let me = std::env::current_exe().unwrap();
        assert!(running_exes().contains(&me.file_name().unwrap().to_string_lossy().to_lowercase()));
    }
}
